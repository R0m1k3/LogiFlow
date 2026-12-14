// Validation de facture gardée dans LogiFlow, hors NocoDB (table invoice_validations).
//
// - Un envoi réussi au webhook du magasin (send-invoice) valide la facture de la
//   livraison : la validation est enregistrée avec le fichier, le type et l'auteur.
// - Une facture trouvée dans NocoDB est aussi enregistrée (source « nocodb »), avec
//   les valeurs lues, sans remplacer une validation par webhook.
// - Tant qu'une validation existe, la vérification répond « trouvée » même si
//   NocoDB ne la trouve plus (ou ne répond pas).
// - Un admin peut la supprimer (DELETE /api/deliveries/{id}/invoice-validation) en
//   cas d'erreur : la vérification suivante repart de NocoDB.

use axum::Json;
use axum::extract::{Path, State};
use axum::response::IntoResponse;
use chrono::NaiveDateTime;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiResult, AppError};
use crate::request::{JsQuery, int_id};
use crate::services::invoice_verification::{JsField, Verification};

pub const SOURCE_WEBHOOK: &str = "webhook";
pub const SOURCE_NOCODB: &str = "nocodb";
/// Facture lue et enregistrée par LogiFlow (sans N8N)
pub const SOURCE_READING: &str = "lecture";
pub const MATCH_STORED: &str = "stored_validation";

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct InvoiceValidation {
    #[serde(rename = "deliveryId")]
    pub delivery_id: i32,
    #[serde(rename = "groupId")]
    pub group_id: i32,
    /// « webhook » ou « nocodb »
    pub source: String,
    /// Type envoyé au webhook (« Facture », « BL »)
    #[serde(rename = "documentType")]
    pub document_type: Option<String>,
    #[serde(rename = "fileName")]
    pub file_name: Option<String>,
    /// Valeurs lues dans NocoDB ou envoyées au webhook
    pub data: Option<Value>,
    #[serde(rename = "validatedBy")]
    pub validated_by: Option<String>,
    #[serde(rename = "validatedByName")]
    pub validated_by_name: Option<String>,
    #[serde(rename = "validatedAt", serialize_with = "crate::json::ts_opt")]
    pub validated_at: Option<NaiveDateTime>,
}

const COLUMNS: &str = "delivery_id, group_id, source, document_type, file_name, data, validated_by, validated_by_name, validated_at";

pub async fn find(db: &sqlx::PgPool, delivery_id: i32) -> Result<Option<InvoiceValidation>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM invoice_validations WHERE delivery_id = $1"
    ))
    .bind(delivery_id)
    .fetch_optional(db)
    .await
}

/// Ce qu'une validation par webhook enregistre
pub struct WebhookValidation<'a> {
    /// SOURCE_WEBHOOK ou SOURCE_READING
    pub source: &'a str,
    pub delivery_id: i32,
    pub group_id: i32,
    pub document_type: &'a str,
    pub file_name: &'a str,
    pub data: Value,
    pub user_id: &'a str,
    pub user_name: &'a str,
}

/// Validation par webhook : remplace la précédente (nouvel envoi = nouvelle validation)
pub async fn save_webhook(db: &sqlx::PgPool, entry: &WebhookValidation<'_>) -> Result<InvoiceValidation, sqlx::Error> {
    sqlx::query_as(&format!(
        "INSERT INTO invoice_validations
           (delivery_id, group_id, source, document_type, file_name, data, validated_by, validated_by_name, validated_at)
         VALUES ($1, $2, $8, $3, $4, $5, $6, $7, CURRENT_TIMESTAMP)
         ON CONFLICT (delivery_id) DO UPDATE SET
           group_id = EXCLUDED.group_id, source = EXCLUDED.source, document_type = EXCLUDED.document_type,
           file_name = EXCLUDED.file_name, data = EXCLUDED.data, validated_by = EXCLUDED.validated_by,
           validated_by_name = EXCLUDED.validated_by_name, validated_at = EXCLUDED.validated_at
         RETURNING {COLUMNS}"
    ))
    .bind(entry.delivery_id)
    .bind(entry.group_id)
    .bind(entry.document_type)
    .bind(entry.file_name)
    .bind(&entry.data)
    .bind(entry.user_id)
    .bind(entry.user_name)
    .bind(entry.source)
    .fetch_one(db)
    .await
}

/// Facture trouvée dans NocoDB : gardée telle que lue, sans écraser une validation existante
pub async fn save_nocodb(
    db: &sqlx::PgPool,
    delivery_id: i32,
    group_id: i32,
    result: &Verification,
    user_id: &str,
) -> Result<(), sqlx::Error> {
    let data = serde_json::to_value(result).unwrap_or(Value::Null);
    sqlx::query(&format!(
        "INSERT INTO invoice_validations (delivery_id, group_id, source, data, validated_by, validated_at)
         VALUES ($1, $2, '{SOURCE_NOCODB}', $3, $4, CURRENT_TIMESTAMP)
         ON CONFLICT (delivery_id) DO NOTHING"
    ))
    .bind(delivery_id)
    .bind(group_id)
    .bind(data)
    .bind(user_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Résultat de vérification rendu par une validation enregistrée, quand NocoDB
/// ne trouve pas (ou plus) la facture : les valeurs de NocoDB gardées sont reprises
pub fn stored_result(validation: &InvoiceValidation) -> Verification {
    let saved = validation.data.as_ref();
    let text = |key: &str| match saved.and_then(|data| data.get(key)) {
        Some(Value::Null) | None => JsField::Absent,
        Some(value) => JsField::Set(value.clone()),
    };
    let number = |key: &str| match saved.and_then(|data| data.get(key)).and_then(Value::as_f64) {
        Some(value) => JsField::Set(value),
        None => JsField::Absent,
    };
    Verification {
        exists: true,
        match_type: MATCH_STORED.to_string(),
        error_message: JsField::Absent,
        invoice_reference: text("invoiceReference"),
        invoice_amount: number("invoiceAmount"),
        invoice_amount_ttc: number("invoiceAmountTTC"),
        supplier_name: text("supplierName"),
        due_date: text("dueDate"),
        from_cache: None,
        permanent: Some(true),
    }
}

// ---------- Adresses ----------

/// GET /api/invoice-validations?storeId=&deliveryId= : validations visibles par l'utilisateur
pub async fn list(State(state): State<AppState>, user: CurrentUser, query: JsQuery) -> ApiResult {
    const FAILED: &str = "Failed to fetch invoice validations";
    let group_ids: Option<Vec<i32>> = if !user.is_admin() {
        let ids = user.group_ids();
        if ids.is_empty() {
            return Ok(Json(json!([])).into_response());
        }
        Some(ids)
    } else if let Some(store_id) = query.truthy("storeId") {
        Some(vec![int_id(store_id, FAILED)?])
    } else {
        None
    };
    let delivery_id = query
        .truthy("deliveryId")
        .map(|id| int_id(id, FAILED))
        .transpose()?;
    let rows: Vec<InvoiceValidation> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM invoice_validations
         WHERE ($1::int4[] IS NULL OR group_id = ANY($1)) AND ($2::int4 IS NULL OR delivery_id = $2)
         ORDER BY validated_at DESC"
    ))
    .bind(group_ids)
    .bind(delivery_id)
    .fetch_all(&state.db)
    .await
    .map_err(|error| {
        tracing::error!(%error, "lecture des validations de facture");
        AppError::internal(FAILED)
    })?;
    Ok(Json(rows).into_response())
}

/// DELETE /api/deliveries/{id}/invoice-validation : réinitialisation par un admin
pub async fn reset(State(state): State<AppState>, user: CurrentUser, Path(id): Path<String>) -> ApiResult {
    if !user.is_admin() {
        return Err(AppError::forbidden(
            "Seuls les admins peuvent réinitialiser une validation de facture",
        ));
    }
    let delivery_id = int_id(&id, "Identifiant de livraison invalide")?;
    let removed = sqlx::query("DELETE FROM invoice_validations WHERE delivery_id = $1")
        .bind(delivery_id)
        .execute(&state.db)
        .await
        .map_err(|error| {
            tracing::error!(%error, delivery_id, "réinitialisation de la validation de facture");
            AppError::internal("Réinitialisation impossible")
        })?
        .rows_affected();
    tracing::info!(delivery_id, user = user.id(), removed, "validation de facture réinitialisée");
    Ok(Json(json!({ "success": true, "removed": removed > 0 })).into_response())
}
