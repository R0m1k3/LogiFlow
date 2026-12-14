// Lecture des factures par LogiFlow (à la place des workflows N8N) : réglages.
//
// - Paramètres > Lecture des factures (admin) : clé OpenRouter (chiffrée, jamais
//   renvoyée), modèle, moteur d'OCR, texte du mail envoyé à la compta ;
// - par magasin : lecture activée (sinon l'envoi part au webhook N8N comme avant),
//   adresse de dépôt des factures (Dext, Yooz...), webhook entrant Mattermost
//   (chiffré), contrôle des doublons dans NocoDB ;
// - journal des lectures (invoice_reading_logs).
//
// Le traitement d'une facture est dans modules/reconciliation/read_invoice.rs.

use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::NaiveDateTime;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiResult, AppError, OrInternal};
use crate::request::{JsQuery, JsonBody};
use crate::schema::GroupsRow;
use crate::services::invoice_extraction::{DEFAULT_MODEL, DEFAULT_OCR_ENGINE, ModelSettings};

pub const DEFAULT_MAIL_SUBJECT: &str = "{type} {fournisseur}";
pub const DEFAULT_MAIL_BODY: &str = "Bonjour,\n\nVous trouverez ci-joint {type} du fournisseur {fournisseur}\n\nCordialement,\n\n{utilisateur}";

/// Variables des textes du mail
pub const PLACEHOLDERS: [(&str, &str); 5] = [
    ("{type}", "Type du document (Facture, Avoir)"),
    ("{fournisseur}", "Nom du fournisseur"),
    ("{magasin}", "Nom du magasin"),
    ("{reference}", "Numéro de facture"),
    ("{utilisateur}", "Nom de la personne qui envoie"),
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/invoice-reading/settings", get(read).put(save))
        .route("/api/invoice-reading/stores/{id}", put(save_store))
        .route(
            "/api/invoice-reading/stores/{id}/test-mattermost",
            post(test_mattermost),
        )
        .route("/api/invoice-reading/logs", get(logs))
        .route("/api/invoice-reading/enabled-stores", get(enabled_stores))
}

// ---------- Réglages généraux ----------

#[derive(Debug, Clone, Default, FromRow)]
pub struct ReadingSettings {
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub ocr_engine: Option<String>,
    pub mail_subject: Option<String>,
    pub mail_body: Option<String>,
    pub updated_by: Option<String>,
    pub updated_at: Option<NaiveDateTime>,
}

fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|text| !text.is_empty())
}

impl ReadingSettings {
    /// Réglages de l'appel au modèle, clé déchiffrée
    pub fn model_settings(&self, encryption_key: &str) -> ModelSettings {
        let api_key = filled(&self.api_key)
            .map(|key| {
                crate::crypto::decrypt(key, encryption_key).unwrap_or_else(|error| {
                    tracing::error!(error, "clé OpenRouter illisible");
                    String::new()
                })
            })
            .unwrap_or_default();
        ModelSettings {
            api_key,
            model: filled(&self.model).unwrap_or(DEFAULT_MODEL).to_string(),
            ocr_engine: filled(&self.ocr_engine).unwrap_or(DEFAULT_OCR_ENGINE).to_string(),
        }
    }

    pub fn subject_template(&self) -> &str {
        filled(&self.mail_subject).unwrap_or(DEFAULT_MAIL_SUBJECT)
    }

    pub fn body_template(&self) -> &str {
        self.mail_body
            .as_deref()
            .filter(|body| !body.trim().is_empty())
            .unwrap_or(DEFAULT_MAIL_BODY)
    }

    fn to_json(&self) -> Value {
        json!({
            "apiKeySet": filled(&self.api_key).is_some(),
            "model": filled(&self.model),
            "ocrEngine": filled(&self.ocr_engine),
            "mailSubject": filled(&self.mail_subject),
            "mailBody": self.mail_body.as_deref().filter(|body| !body.trim().is_empty()),
            "updatedBy": self.updated_by,
            "updatedAt": self.updated_at.map(|at| at.format("%Y-%m-%dT%H:%M:%S").to_string()),
        })
    }
}

pub async fn load_settings(db: &sqlx::PgPool) -> Result<ReadingSettings, sqlx::Error> {
    Ok(sqlx::query_as(
        "SELECT api_key, model, ocr_engine, mail_subject, mail_body, updated_by, updated_at
           FROM invoice_reading_settings WHERE id = 1",
    )
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

/// Remplace les variables {type}, {fournisseur}... d'un texte
pub fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut text = template.to_string();
    for (name, value) in vars {
        text = text.replace(name, value);
    }
    text
}

// ---------- Réglages par magasin ----------

#[derive(Debug, Clone, FromRow)]
pub struct StoreReading {
    pub group_id: i32,
    pub enabled: bool,
    pub accounting_email: Option<String>,
    pub mattermost_webhook_url: Option<String>,
    pub check_duplicates: bool,
}

impl StoreReading {
    fn empty(group_id: i32) -> Self {
        Self {
            group_id,
            enabled: false,
            accounting_email: None,
            mattermost_webhook_url: None,
            check_duplicates: true,
        }
    }

    pub fn accounting_email(&self) -> Option<&str> {
        filled(&self.accounting_email)
    }

    /// Adresse du webhook Mattermost, déchiffrée
    pub fn mattermost_url(&self, encryption_key: &str) -> Option<String> {
        filled(&self.mattermost_webhook_url).and_then(|url| crate::crypto::decrypt(url, encryption_key).ok())
    }
}

pub async fn load_store(db: &sqlx::PgPool, group_id: i32) -> Result<StoreReading, sqlx::Error> {
    Ok(sqlx::query_as(
        "SELECT group_id, enabled, accounting_email, mattermost_webhook_url, check_duplicates
           FROM invoice_reading_stores WHERE group_id = $1",
    )
    .bind(group_id)
    .fetch_optional(db)
    .await?
    .unwrap_or_else(|| StoreReading::empty(group_id)))
}

async fn all_store_settings(db: &sqlx::PgPool) -> Result<Vec<StoreReading>, sqlx::Error> {
    sqlx::query_as(
        "SELECT group_id, enabled, accounting_email, mattermost_webhook_url, check_duplicates
           FROM invoice_reading_stores",
    )
    .fetch_all(db)
    .await
}

fn store_json(group: &GroupsRow, reading: &StoreReading) -> Value {
    json!({
        "groupId": group.id,
        "name": group.name,
        "color": group.color,
        "enabled": reading.enabled,
        "accountingEmail": reading.accounting_email(),
        "mattermostSet": filled(&reading.mattermost_webhook_url).is_some(),
        "checkDuplicates": reading.check_duplicates,
        "nocodbTableId": group.nocodb_table_id.as_deref().filter(|id| !id.is_empty()),
        "webhookUrlSet": group.webhook_url.as_deref().is_some_and(|url| !url.is_empty()),
        "storeSmtpEnabled": group.smtp_enabled == Some(true),
    })
}

// ---------- Mattermost ----------

/// Message sur un webhook entrant Mattermost ({ "text": ... })
pub async fn post_mattermost(url: &str, text: &str) -> Result<(), String> {
    let response = reqwest::Client::new()
        .post(url)
        .timeout(std::time::Duration::from_secs(10))
        .json(&json!({ "text": text, "username": "LogiFlow" }))
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(%error, "message Mattermost");
            "Mattermost injoignable".to_string()
        })?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("Mattermost a répondu {}", response.status().as_u16()))
    }
}

// ---------- Routes ----------

fn admin_only(user: &CurrentUser) -> Result<(), AppError> {
    if user.is_admin() {
        Ok(())
    } else {
        Err(AppError::forbidden("Réservé aux administrateurs"))
    }
}

fn optional_text(body: &Value, key: &str) -> Result<Option<String>, AppError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(AppError::bad_request(&format!("{key} doit être un texte"))),
    }
}

async fn all_groups(db: &sqlx::PgPool) -> Result<Vec<GroupsRow>, AppError> {
    sqlx::query_as::<_, GroupsRow>(&<GroupsRow as crate::db::Table>::select("ORDER BY name"))
        .fetch_all(db)
        .await
        .or_500("Lecture des magasins impossible")
}

async fn group_by_id(db: &sqlx::PgPool, id: &str) -> Result<GroupsRow, AppError> {
    let id = crate::request::int_id(id, "Magasin introuvable")?;
    crate::db::find_by_id::<GroupsRow>(db, id)
        .await
        .or_500("Lecture du magasin impossible")?
        .ok_or_else(|| AppError::not_found("Magasin introuvable"))
}

async fn read(State(state): State<AppState>, user: CurrentUser) -> ApiResult {
    admin_only(&user)?;
    let settings = load_settings(&state.db)
        .await
        .or_500("Lecture des réglages impossible")?;
    let groups = all_groups(&state.db).await?;
    let readings = all_store_settings(&state.db)
        .await
        .or_500("Lecture des réglages des magasins impossible")?;
    let stores: Vec<Value> = groups
        .iter()
        .map(|group| {
            let reading = readings
                .iter()
                .find(|reading| reading.group_id == group.id)
                .cloned()
                .unwrap_or_else(|| StoreReading::empty(group.id));
            store_json(group, &reading)
        })
        .collect();
    Ok(Json(json!({
        "settings": settings.to_json(),
        "stores": stores,
        "defaults": {
            "model": DEFAULT_MODEL,
            "ocrEngine": DEFAULT_OCR_ENGINE,
            "mailSubject": DEFAULT_MAIL_SUBJECT,
            "mailBody": DEFAULT_MAIL_BODY,
        },
        "placeholders": PLACEHOLDERS
            .iter()
            .map(|(name, description)| json!({ "name": name, "description": description }))
            .collect::<Vec<_>>(),
    }))
    .into_response())
}

async fn save(State(state): State<AppState>, user: CurrentUser, JsonBody(body): JsonBody) -> ApiResult {
    admin_only(&user)?;
    let current = load_settings(&state.db)
        .await
        .or_500("Lecture des réglages impossible")?;
    let api_key = match optional_text(&body, "apiKey")? {
        Some(key) => Some(crate::crypto::encrypt(key.trim(), &state.config.encryption_key)),
        None if body.get("clearApiKey").and_then(Value::as_bool) == Some(true) => None,
        None => current.api_key.clone(),
    };
    let trimmed =
        |key: &str| optional_text(&body, key).map(|value| value.map(|text| text.trim().to_string()));
    sqlx::query(
        "INSERT INTO invoice_reading_settings (id, api_key, model, ocr_engine, mail_subject, mail_body, updated_by, updated_at)
         VALUES (1, $1, $2, $3, $4, $5, $6, CURRENT_TIMESTAMP)
         ON CONFLICT (id) DO UPDATE SET
           api_key = EXCLUDED.api_key, model = EXCLUDED.model, ocr_engine = EXCLUDED.ocr_engine,
           mail_subject = EXCLUDED.mail_subject, mail_body = EXCLUDED.mail_body,
           updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at",
    )
    .bind(api_key)
    .bind(trimmed("model")?)
    .bind(trimmed("ocrEngine")?)
    .bind(trimmed("mailSubject")?)
    .bind(optional_text(&body, "mailBody")?)
    .bind(user.id())
    .execute(&state.db)
    .await
    .or_500("Enregistrement des réglages impossible")?;
    let saved = load_settings(&state.db)
        .await
        .or_500("Lecture des réglages impossible")?;
    Ok(Json(json!({ "success": true, "settings": saved.to_json() })).into_response())
}

fn is_email(value: &str) -> bool {
    match value.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !value.contains(char::is_whitespace)
        }
        None => false,
    }
}

async fn save_store(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody,
) -> ApiResult {
    admin_only(&user)?;
    let group = group_by_id(&state.db, &id).await?;
    let current = load_store(&state.db, group.id)
        .await
        .or_500("Lecture du réglage du magasin impossible")?;
    let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let check_duplicates = body
        .get("checkDuplicates")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let email = optional_text(&body, "accountingEmail")?.map(|email| email.trim().to_string());
    if let Some(email) = email.as_deref().filter(|email| !is_email(email)) {
        return Err(AppError::bad_request(&format!(
            "Adresse de dépôt invalide : {email}"
        )));
    }
    let mattermost = match optional_text(&body, "mattermostWebhookUrl")? {
        Some(url) => {
            let url = url.trim();
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(AppError::bad_request(
                    "Le webhook Mattermost doit être une adresse http(s)",
                ));
            }
            Some(crate::crypto::encrypt(url, &state.config.encryption_key))
        }
        None if body.get("clearMattermost").and_then(Value::as_bool) == Some(true) => None,
        None => current.mattermost_webhook_url.clone(),
    };
    if enabled && group.nocodb_table_id.as_deref().is_none_or(str::is_empty) {
        tracing::warn!(
            group = group.id,
            "lecture activée sans table NocoDB : table par défaut utilisée"
        );
    }
    sqlx::query(
        "INSERT INTO invoice_reading_stores
           (group_id, enabled, accounting_email, mattermost_webhook_url, check_duplicates, updated_by, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, CURRENT_TIMESTAMP)
         ON CONFLICT (group_id) DO UPDATE SET
           enabled = EXCLUDED.enabled, accounting_email = EXCLUDED.accounting_email,
           mattermost_webhook_url = EXCLUDED.mattermost_webhook_url, check_duplicates = EXCLUDED.check_duplicates,
           updated_by = EXCLUDED.updated_by, updated_at = EXCLUDED.updated_at",
    )
    .bind(group.id)
    .bind(enabled)
    .bind(email)
    .bind(mattermost)
    .bind(check_duplicates)
    .bind(user.id())
    .execute(&state.db)
    .await
    .or_500("Enregistrement du réglage du magasin impossible")?;
    let saved = load_store(&state.db, group.id)
        .await
        .or_500("Lecture du réglage du magasin impossible")?;
    Ok(Json(json!({ "success": true, "store": store_json(&group, &saved) })).into_response())
}

async fn test_mattermost(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> ApiResult {
    admin_only(&user)?;
    let group = group_by_id(&state.db, &id).await?;
    let reading = load_store(&state.db, group.id)
        .await
        .or_500("Lecture du réglage du magasin impossible")?;
    let Some(url) = reading.mattermost_url(&state.config.encryption_key) else {
        return Err(AppError::bad_request(
            "Aucun webhook Mattermost enregistré pour ce magasin",
        ));
    };
    post_mattermost(
        &url,
        &format!(
            "#### :white_check_mark: Test LogiFlow — {}\nLes factures lues par LogiFlow seront annoncées ici.",
            group.name
        ),
    )
    .await
    .map_err(|message| AppError::bad_request(&message))?;
    Ok(Json(json!({ "success": true })).into_response())
}

/// Magasins dont la lecture par LogiFlow est activée (pour l'écran de rapprochement)
async fn enabled_stores(State(state): State<AppState>, _user: CurrentUser) -> ApiResult {
    let ids: Vec<(i32,)> = sqlx::query_as("SELECT group_id FROM invoice_reading_stores WHERE enabled")
        .fetch_all(&state.db)
        .await
        .or_500("Lecture des réglages impossible")?;
    Ok(Json(json!(ids.into_iter().map(|(id,)| id).collect::<Vec<_>>())).into_response())
}

// ---------- Journal ----------

#[derive(Debug, Default)]
pub struct ReadingLog<'a> {
    pub group_id: i32,
    pub delivery_id: Option<i32>,
    pub supplier_name: Option<&'a str>,
    pub document_type: Option<&'a str>,
    pub file_name: Option<&'a str>,
    /// enregistree, doublon, erreur
    pub status: &'a str,
    pub fields: Option<Value>,
    pub nocodb_row_id: Option<String>,
    pub mail_to: Option<&'a str>,
    /// sent, failed, skipped
    pub mail_status: Option<&'a str>,
    pub mail_message_id: Option<String>,
    pub mail_error: Option<String>,
    /// sent, failed, skipped
    pub mattermost_status: Option<&'a str>,
    pub error_message: Option<String>,
    pub model: Option<&'a str>,
    pub created_by: &'a str,
    pub created_by_name: &'a str,
}

pub async fn record_log(db: &sqlx::PgPool, log: &ReadingLog<'_>) {
    let result = sqlx::query(
        "INSERT INTO invoice_reading_logs
           (group_id, delivery_id, supplier_name, document_type, file_name, status, fields, nocodb_row_id,
            mail_to, mail_status, mail_message_id, mail_error, mattermost_status, error_message, model,
            created_by, created_by_name)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(log.group_id)
    .bind(log.delivery_id)
    .bind(log.supplier_name)
    .bind(log.document_type)
    .bind(log.file_name)
    .bind(log.status)
    .bind(&log.fields)
    .bind(&log.nocodb_row_id)
    .bind(log.mail_to)
    .bind(log.mail_status)
    .bind(&log.mail_message_id)
    .bind(&log.mail_error)
    .bind(log.mattermost_status)
    .bind(&log.error_message)
    .bind(log.model)
    .bind(log.created_by)
    .bind(log.created_by_name)
    .execute(db)
    .await;
    if let Err(error) = result {
        tracing::error!(%error, "journal de lecture des factures");
    }
}

#[derive(Debug, FromRow)]
struct LogRow {
    id: i32,
    group_id: i32,
    group_name: Option<String>,
    delivery_id: Option<i32>,
    supplier_name: Option<String>,
    document_type: Option<String>,
    file_name: Option<String>,
    status: String,
    fields: Option<Value>,
    mail_to: Option<String>,
    mail_status: Option<String>,
    mail_error: Option<String>,
    mattermost_status: Option<String>,
    error_message: Option<String>,
    created_by_name: Option<String>,
    created_at: Option<NaiveDateTime>,
}

async fn logs(State(state): State<AppState>, user: CurrentUser, JsQuery(query): JsQuery) -> ApiResult {
    admin_only(&user)?;
    let group_id = query.get("groupId").and_then(|value| value.parse::<i32>().ok());
    let rows: Vec<LogRow> = sqlx::query_as(
        "SELECT l.id, l.group_id, g.name AS group_name, l.delivery_id, l.supplier_name, l.document_type,
                l.file_name, l.status, l.fields, l.mail_to, l.mail_status, l.mail_error,
                l.mattermost_status, l.error_message, l.created_by_name, l.created_at
           FROM invoice_reading_logs l
           LEFT JOIN groups g ON g.id = l.group_id
          WHERE ($1::int4 IS NULL OR l.group_id = $1)
          ORDER BY l.created_at DESC, l.id DESC
          LIMIT 100",
    )
    .bind(group_id)
    .fetch_all(&state.db)
    .await
    .or_500("Lecture du journal impossible")?;
    let list: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                "groupId": row.group_id,
                "groupName": row.group_name,
                "deliveryId": row.delivery_id,
                "supplierName": row.supplier_name,
                "documentType": row.document_type,
                "fileName": row.file_name,
                "status": row.status,
                "fields": row.fields,
                "mailTo": row.mail_to,
                "mailStatus": row.mail_status,
                "mailError": row.mail_error,
                "mattermostStatus": row.mattermost_status,
                "errorMessage": row.error_message,
                "createdByName": row.created_by_name,
                "createdAt": row.created_at.map(|at| at.format("%Y-%m-%dT%H:%M:%S").to_string()),
            })
        })
        .collect();
    Ok(Json(json!(list)).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_du_mail() {
        let text = render(
            DEFAULT_MAIL_BODY,
            &[
                ("{type}", "Facture"),
                ("{fournisseur}", "Lactalis"),
                ("{utilisateur}", "Michael"),
            ],
        );
        assert!(text.contains("ci-joint Facture du fournisseur Lactalis"));
        assert!(text.ends_with("Michael"));
        assert_eq!(
            render(
                DEFAULT_MAIL_SUBJECT,
                &[("{type}", "Avoir"), ("{fournisseur}", "X")]
            ),
            "Avoir X"
        );
    }

    #[test]
    fn adresse_de_depot() {
        assert!(is_email("frouard@dext.cc"));
        assert!(!is_email("pas une adresse"));
    }
}
