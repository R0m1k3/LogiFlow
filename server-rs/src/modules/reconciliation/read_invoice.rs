// Facture lue et enregistrée par LogiFlow, sans N8N (magasins dont la lecture est
// activée dans Paramètres > Lecture des factures). Deux temps :
//
// 1. POST /api/reconciliation/read-invoice (multipart : file, deliveryId) : le PDF
//    est lu par le modèle (services::invoice_extraction) ; rien n'est enregistré.
//    La réponse donne les champs lus, les alertes et un éventuel doublon dans NocoDB.
// 2. POST /api/reconciliation/submit-invoice (multipart : file, deliveryId, type,
//    fields = JSON des champs corrigés) : comme le faisaient les workflows N8N,
//    - doublon dans la table NocoDB du magasin (même référence) → rien n'est fait ;
//    - ligne ajoutée à la table NocoDB du magasin ;
//    - message Mattermost du magasin (s'il est réglé) ;
//    - PDF envoyé par mail à l'adresse de dépôt du magasin (Dext, Yooz...) ;
//    - facture validée dans LogiFlow (invoice_validations, source « lecture »).
//    Chaque traitement est noté dans invoice_reading_logs.
//
// POST /api/invoice-reading/test (admin, multipart : file) : lecture seule, pour
// essayer le réglage sur un PDF depuis les paramètres.

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use chrono::NaiveDate;
use serde_json::{Map, Value, json};

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiResult, AppError};
use crate::modules::invoice_reading::{self, ReadingLog, ReadingSettings, StoreReading};
use crate::schema::{GroupsRow, NocodbConfigRow};
use crate::services::invoice_extraction::{self, InvoiceFields};
use crate::services::invoice_verification::FALLBACK_TABLE_ID;
use crate::services::mail;
use crate::services::mail_templates::{Attachment, Composed};
use crate::services::nocodb::{self, Search};

use super::send_invoice::{Part, boundary, parse_multipart};
use super::validation::{self, WebhookValidation};

/// Taille maximale d'un PDF envoyé
const MAX_FILE: usize = 25 * 1024 * 1024;

fn error(status: StatusCode, message: &str) -> AppError {
    AppError::with_body(status, json!({ "error": message }))
}

/// Champs du formulaire multipart
struct Form {
    parts: std::collections::HashMap<String, Part>,
}

impl Form {
    async fn read(headers: &HeaderMap, body: Body) -> Result<Self, AppError> {
        let content_type = headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let Some(boundary) = boundary(content_type) else {
            return Err(error(StatusCode::BAD_REQUEST, "Format multipart invalide"));
        };
        let buffer = axum::body::to_bytes(body, MAX_FILE + 1024 * 1024)
            .await
            .map_err(|_| {
                error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Fichier trop volumineux (25 Mo au plus)",
                )
            })?;
        Ok(Self {
            parts: parse_multipart(&buffer, &boundary),
        })
    }

    fn text(&self, name: &str) -> Option<&str> {
        match self.parts.get(name) {
            Some(Part::Text(text)) if !text.trim().is_empty() => Some(text.trim()),
            _ => None,
        }
    }

    /// Le PDF : (nom, contenu)
    fn pdf(&self) -> Result<(String, &[u8]), AppError> {
        match self.parts.get("file") {
            Some(Part::File { filename, data, .. }) if !data.is_empty() => {
                if data.len() > MAX_FILE {
                    return Err(error(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "Fichier trop volumineux (25 Mo au plus)",
                    ));
                }
                if !data.starts_with(b"%PDF") {
                    return Err(error(StatusCode::BAD_REQUEST, "Le fichier n'est pas un PDF"));
                }
                Ok((filename.clone(), data.as_slice()))
            }
            _ => Err(error(StatusCode::BAD_REQUEST, "Fichier PDF manquant")),
        }
    }
}

fn allowed_role(user: &CurrentUser) -> Result<(), AppError> {
    if ["admin", "directeur"].contains(&user.role()) {
        Ok(())
    } else {
        Err(error(StatusCode::FORBIDDEN, "Accès refusé"))
    }
}

/// Ce qu'il faut pour traiter la facture d'une livraison
struct Context {
    delivery: super::DeliveryAccess,
    group: GroupsRow,
    store: StoreReading,
    settings: ReadingSettings,
}

async fn context(state: &AppState, user: &CurrentUser, form: &Form) -> Result<Context, AppError> {
    let server = |message: &str| error(StatusCode::INTERNAL_SERVER_ERROR, message);
    let raw_id = form
        .text("deliveryId")
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "Livraison manquante"))?;
    let delivery = super::load_delivery(&state.db, raw_id)
        .await
        .map_err(|_| server("Lecture de la livraison impossible"))?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "Livraison introuvable"))?;
    super::check_group(user, delivery.group_id)?;
    let group = crate::db::find_by_id::<GroupsRow>(&state.db, delivery.group_id)
        .await
        .map_err(|_| server("Lecture du magasin impossible"))?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "Magasin introuvable"))?;
    let store = invoice_reading::load_store(&state.db, group.id)
        .await
        .map_err(|_| server("Lecture du réglage du magasin impossible"))?;
    if !store.enabled {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "La lecture des factures par LogiFlow n'est pas activée pour ce magasin",
        ));
    }
    let settings = invoice_reading::load_settings(&state.db)
        .await
        .map_err(|_| server("Lecture des réglages impossible"))?;
    Ok(Context {
        delivery,
        group,
        store,
        settings,
    })
}

fn column(value: &Option<String>, default: &str) -> String {
    value
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(default)
        .to_string()
}

fn table_id(group: &GroupsRow) -> String {
    column(&group.nocodb_table_id, FALLBACK_TABLE_ID)
}

/// Ligne NocoDB déjà enregistrée avec cette référence
async fn find_duplicate(
    config: &NocodbConfigRow,
    group: &GroupsRow,
    reference: &str,
) -> Result<Option<Value>, String> {
    match nocodb::search(
        config,
        &table_id(group),
        &column(&group.invoice_column_name, "RefFacture"),
        reference,
    )
    .await
    {
        Search::Found(row) => Ok(Some(row)),
        Search::NotFound => Ok(None),
        Search::Error(message) => Err(format!(
            "Contrôle des doublons dans NocoDB impossible : {message}"
        )),
    }
}

/// Résumé d'une ligne en double, pour l'affichage
fn duplicate_json(group: &GroupsRow, row: &Value) -> Value {
    let cell = |name: String| row.get(&name).cloned().unwrap_or(Value::Null);
    json!({
        "reference": cell(column(&group.invoice_column_name, "RefFacture")),
        "supplier": cell(column(&group.nocodb_supplier_column_name, "Fournisseurs")),
        "amountTtc": cell(column(&group.nocodb_invoice_amount_ttc_column_name, "Montant TTC")),
        "date": cell("date".to_string()),
        "createdAt": row.get("CreatedAt").or_else(|| row.get("created_at")).cloned().unwrap_or(Value::Null),
    })
}

// ---------- 1. Lecture ----------

pub async fn read_invoice(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    body: Body,
) -> ApiResult {
    allowed_role(&user)?;
    let form = Form::read(&headers, body).await?;
    let ctx = context(&state, &user, &form).await?;
    let (filename, pdf) = form.pdf()?;
    let model = ctx.settings.model_settings(&state.config.encryption_key);
    let extraction =
        match invoice_extraction::extract(&model, &filename, pdf, ctx.delivery.bl_number.as_deref()).await {
            Ok(extraction) => extraction,
            Err(message) => {
                invoice_reading::record_log(
                    &state.db,
                    &ReadingLog {
                        group_id: ctx.group.id,
                        delivery_id: Some(ctx.delivery.id),
                        supplier_name: ctx.delivery.supplier_name.as_deref(),
                        file_name: Some(&filename),
                        status: "lecture_ko",
                        error_message: Some(message.clone()),
                        model: Some(&model.model),
                        created_by: user.id(),
                        created_by_name: &super::display_name(&user),
                        ..Default::default()
                    },
                )
                .await;
                return Err(error(StatusCode::BAD_GATEWAY, &message));
            }
        };
    tracing::info!(
        delivery = ctx.delivery.id,
        duration_ms = extraction.duration_ms,
        reference = extraction.fields.reference.as_deref().unwrap_or("-"),
        "facture lue"
    );

    // Doublon : seulement s'il est contrôlé pour ce magasin et la référence lue
    let mut duplicate = Value::Null;
    let mut warnings = extraction.warnings.clone();
    if let (true, Some(reference)) = (ctx.store.check_duplicates, extraction.fields.reference.as_deref()) {
        match nocodb::active_config(&state).await {
            Some(config) => match find_duplicate(&config, &ctx.group, reference).await {
                Ok(Some(row)) => duplicate = duplicate_json(&ctx.group, &row),
                Ok(None) => {}
                Err(message) => warnings.push(message),
            },
            None => {
                warnings.push("Aucune configuration NocoDB active : l'enregistrement échouera.".to_string())
            }
        }
    }

    Ok(Json(json!({
        "fields": extraction.fields,
        "blFromDelivery": extraction.bl_from_delivery,
        "referenceSuggestion": extraction.reference_suggestion,
        "warnings": warnings,
        "duplicate": duplicate,
        "model": extraction.model,
        "durationMs": extraction.duration_ms,
        "fileName": filename,
        "supplierName": ctx.delivery.supplier_name,
        "deliveryBlNumber": ctx.delivery.bl_number,
        "accountingEmail": ctx.store.accounting_email(),
    }))
    .into_response())
}

/// Lecture seule d'un PDF depuis les paramètres (admin)
pub async fn test_reading(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    body: Body,
) -> ApiResult {
    if !user.is_admin() {
        return Err(error(StatusCode::FORBIDDEN, "Réservé aux administrateurs"));
    }
    let form = Form::read(&headers, body).await?;
    let (filename, pdf) = form.pdf()?;
    let settings = invoice_reading::load_settings(&state.db).await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Lecture des réglages impossible",
        )
    })?;
    let model = settings.model_settings(&state.config.encryption_key);
    let extraction = invoice_extraction::extract(&model, &filename, pdf, None)
        .await
        .map_err(|message| error(StatusCode::BAD_GATEWAY, &message))?;
    Ok(Json(json!({
        "fields": extraction.fields,
        "referenceSuggestion": extraction.reference_suggestion,
        "warnings": extraction.warnings,
        "model": extraction.model,
        "durationMs": extraction.duration_ms,
        "raw": extraction.raw,
    }))
    .into_response())
}

// ---------- 2. Enregistrement ----------

/// Champs corrigés envoyés par l'écran (JSON du champ « fields »)
fn submitted_fields(raw: Option<&str>) -> Result<InvoiceFields, AppError> {
    let bad = |message: &str| error(StatusCode::BAD_REQUEST, message);
    let value: Value = serde_json::from_str(raw.ok_or_else(|| bad("Champs de la facture manquants"))?)
        .map_err(|_| bad("Champs de la facture illisibles"))?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let date = |key: &str, label: &str| -> Result<Option<String>, AppError> {
        match text(key) {
            None => Ok(None),
            Some(date) => NaiveDate::parse_from_str(&date, "%Y-%m-%d")
                .map(|_| Some(date))
                .map_err(|_| bad(&format!("{label} invalide (AAAA-MM-JJ attendu)"))),
        }
    };
    let amount = |key: &str, label: &str| -> Result<Option<f64>, AppError> {
        match value.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
            some => invoice_extraction::clean_amount(some)
                .map(|amount| Some((amount * 100.0).round() / 100.0))
                .ok_or_else(|| bad(&format!("{label} invalide"))),
        }
    };
    let reference = text("reference").ok_or_else(|| bad("Le numéro de facture est obligatoire"))?;
    Ok(InvoiceFields {
        reference: Some(reference),
        invoice_date: date("invoiceDate", "Date de facture")?,
        due_date: date("dueDate", "Échéance")?,
        amount_ht: amount("amountHt", "Montant HT")?,
        amount_tva: amount("amountTva", "TVA")?,
        amount_ttc: amount("amountTtc", "Montant TTC")?,
        bl_number: text("blNumber"),
    })
}

/// Ligne NocoDB, avec les colonnes réglées pour le magasin (celles des workflows sinon)
pub(crate) fn nocodb_row(
    group: &GroupsRow,
    fields: &InvoiceFields,
    supplier: &str,
    document_type: &str,
) -> Map<String, Value> {
    let mut row = Map::new();
    let mut put = |name: String, value: Value| {
        if !value.is_null() {
            row.insert(name, value);
        }
    };
    put(
        column(&group.invoice_column_name, "RefFacture"),
        json!(fields.reference),
    );
    put("date".to_string(), json!(fields.invoice_date));
    put(
        column(&group.nocodb_amount_column_name, "Montant HT"),
        json!(fields.amount_ht),
    );
    put("TVA".to_string(), json!(fields.amount_tva));
    put(
        column(&group.nocodb_invoice_amount_ttc_column_name, "Montant TTC"),
        json!(fields.amount_ttc),
    );
    put(
        column(&group.nocodb_due_date_column_name, "Echeance"),
        json!(fields.due_date),
    );
    put(
        column(&group.nocodb_supplier_column_name, "Fournisseurs"),
        json!(supplier),
    );
    put("Sort".to_string(), json!(document_type));
    put(
        column(&group.nocodb_bl_column_name, "Numero_BL"),
        json!(fields.bl_number),
    );
    row
}

fn euros(amount: Option<f64>) -> String {
    amount.map_or("—".to_string(), |amount| format!("{amount:.2}"))
}

/// Date AAAA-MM-JJ affichée JJ/MM/AAAA
fn french_date(date: &Option<String>) -> String {
    date.as_deref()
        .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
        .map_or("—".to_string(), |date| date.format("%d/%m/%Y").to_string())
}

/// Message Mattermost des workflows (« Nouvel(le) Facture ... »)
pub(crate) fn mattermost_message(
    fields: &InvoiceFields,
    supplier: &str,
    document_type: &str,
    store: &str,
) -> String {
    format!(
        "#### :inbox_tray: Nouvel(le) {document_type} {} {supplier}\n\
**Magasin :** {store}\n\
**Fournisseur :** {supplier}\n\
**Date facture :** {}\n\
**Échéance :** {}\n\
**N° Bon de livraison :** {}\n\
| Montant HT : **{} €**\n\
| TVA : **{} €**\n\
| Total TTC : **{} €**\n\
:warning: **Envoi manuel** :warning:",
        fields.reference.as_deref().unwrap_or("—"),
        french_date(&fields.invoice_date),
        french_date(&fields.due_date),
        fields.bl_number.as_deref().unwrap_or("—"),
        euros(fields.amount_ht),
        euros(fields.amount_tva),
        euros(fields.amount_ttc),
    )
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub async fn submit_invoice(
    State(state): State<AppState>,
    user: CurrentUser,
    headers: HeaderMap,
    body: Body,
) -> ApiResult {
    allowed_role(&user)?;
    let form = Form::read(&headers, body).await?;
    let ctx = context(&state, &user, &form).await?;
    let (filename, pdf) = form.pdf()?;
    let fields = submitted_fields(form.text("fields"))?;
    let reference = fields.reference.clone().unwrap_or_default();
    let document_type = match form.text("type") {
        Some("Avoir") => "Avoir",
        _ => "Facture",
    };
    let supplier = ctx.delivery.supplier_name.clone().unwrap_or_default();
    let user_name = super::display_name(&user);
    let model = ctx.settings.model_settings(&state.config.encryption_key).model;
    let fields_json = serde_json::to_value(&fields).unwrap_or(Value::Null);
    let base_log = ReadingLog {
        group_id: ctx.group.id,
        delivery_id: Some(ctx.delivery.id),
        supplier_name: Some(&supplier),
        document_type: Some(document_type),
        file_name: Some(&filename),
        fields: Some(fields_json.clone()),
        model: Some(&model),
        created_by: user.id(),
        created_by_name: &user_name,
        ..Default::default()
    };
    // NocoDB : configuration, doublon, puis ligne
    let Some(config) = nocodb::active_config(&state).await else {
        return Err(fail(
            &state,
            &base_log,
            StatusCode::BAD_REQUEST,
            "Aucune configuration NocoDB active".to_string(),
        )
        .await);
    };
    if ctx.store.check_duplicates {
        match find_duplicate(&config, &ctx.group, &reference).await {
            Ok(Some(row)) => {
                invoice_reading::record_log(
                    &state.db,
                    &ReadingLog {
                        status: "doublon",
                        error_message: Some(format!("Référence {reference} déjà dans NocoDB")),
                        ..base_log_clone(&base_log)
                    },
                )
                .await;
                return Err(AppError::with_body(
                    StatusCode::CONFLICT,
                    json!({
                        "error": format!("La facture {reference} est déjà enregistrée dans NocoDB : rien n'a été envoyé."),
                        "duplicate": duplicate_json(&ctx.group, &row),
                    }),
                ));
            }
            Ok(None) => {}
            Err(message) => return Err(fail(&state, &base_log, StatusCode::BAD_GATEWAY, message).await),
        }
    }
    let row = nocodb_row(&ctx.group, &fields, &supplier, document_type);
    let created = match nocodb::create_row(&config, &table_id(&ctx.group), &row).await {
        Ok(created) => created,
        Err(message) => return Err(fail(&state, &base_log, StatusCode::BAD_GATEWAY, message).await),
    };
    let row_id = created
        .get("Id")
        .or_else(|| created.get("id"))
        .map(|id| id.as_str().map_or_else(|| id.to_string(), str::to_string));
    tracing::info!(
        delivery = ctx.delivery.id,
        reference,
        "facture enregistrée dans NocoDB"
    );

    // Mattermost
    let mattermost_status = match ctx.store.mattermost_url(&state.config.encryption_key) {
        Some(url) => {
            let text = mattermost_message(&fields, &supplier, document_type, &ctx.group.name);
            match invoice_reading::post_mattermost(&url, &text).await {
                Ok(()) => "sent",
                Err(message) => {
                    tracing::warn!(message, "message Mattermost de facture");
                    "failed"
                }
            }
        }
        None => "skipped",
    };

    // Mail du PDF à la compta
    let (mail_status, mail_message_id, mail_error) = match ctx.store.accounting_email() {
        None => ("skipped", None, None),
        Some(to) => {
            let mail_settings = crate::modules::mail_settings::load(&state.db)
                .await
                .ok()
                .flatten();
            match crate::modules::mail_settings::account_for_group(&ctx.group, mail_settings.as_ref()) {
                Err(message) => ("failed", None, Some(message)),
                Ok(account) => {
                    let vars = [
                        ("{type}", document_type),
                        ("{fournisseur}", supplier.as_str()),
                        ("{magasin}", ctx.group.name.as_str()),
                        ("{reference}", reference.as_str()),
                        ("{utilisateur}", user_name.as_str()),
                    ];
                    let text = invoice_reading::render(ctx.settings.body_template(), &vars);
                    let composed = Composed {
                        subject: invoice_reading::render(ctx.settings.subject_template(), &vars),
                        html: format!(
                            "<div style=\"font-family:Arial,Helvetica,sans-serif;font-size:14px;\">{}</div>",
                            html_escape(&text).replace('\n', "<br>")
                        ),
                        text,
                        images: Vec::new(),
                        attachments: vec![Attachment {
                            filename: if filename.trim().is_empty() {
                                format!("{reference}.pdf")
                            } else {
                                filename.clone()
                            },
                            content_type: "application/pdf".to_string(),
                            content: pdf.to_vec(),
                        }],
                    };
                    match mail::send_composed(&account, &composed, to, &state.config.encryption_key).await {
                        Ok(id) => ("sent", Some(id), None),
                        Err(message) => ("failed", None, Some(message)),
                    }
                }
            }
        }
    };

    // Validation dans LogiFlow
    let validation = validation::save_webhook(
        &state.db,
        &WebhookValidation {
            source: validation::SOURCE_READING,
            delivery_id: ctx.delivery.id,
            group_id: ctx.group.id,
            document_type,
            file_name: &filename,
            data: json!({
                "supplierName": supplier,
                "blNumber": fields.bl_number,
                "invoiceReference": reference,
                "fields": fields_json,
                "nocodbRowId": row_id,
                "mailTo": ctx.store.accounting_email(),
                "mailStatus": mail_status,
            }),
            user_id: user.id(),
            user_name: &user_name,
        },
    )
    .await
    .map_err(|error| tracing::error!(%error, "validation de la facture lue"))
    .ok();

    invoice_reading::record_log(
        &state.db,
        &ReadingLog {
            status: "enregistree",
            nocodb_row_id: row_id.clone(),
            mail_to: ctx.store.accounting_email(),
            mail_status: Some(mail_status),
            mail_message_id,
            mail_error: mail_error.clone(),
            mattermost_status: Some(mattermost_status),
            ..base_log_clone(&base_log)
        },
    )
    .await;

    Ok(Json(json!({
        "success": true,
        "reference": reference,
        "nocodbRowId": row_id,
        "mail": { "status": mail_status, "to": ctx.store.accounting_email(), "error": mail_error },
        "mattermost": { "status": mattermost_status },
        "validation": validation,
    }))
    .into_response())
}

/// Échec noté au journal, puis rendu à l'écran
async fn fail(state: &AppState, base: &ReadingLog<'_>, status: StatusCode, message: String) -> AppError {
    invoice_reading::record_log(
        &state.db,
        &ReadingLog {
            status: "erreur",
            error_message: Some(message.clone()),
            ..base_log_clone(base)
        },
    )
    .await;
    error(status, &message)
}

/// Copie des champs communs du journal
fn base_log_clone<'a>(log: &ReadingLog<'a>) -> ReadingLog<'a> {
    ReadingLog {
        group_id: log.group_id,
        delivery_id: log.delivery_id,
        supplier_name: log.supplier_name,
        document_type: log.document_type,
        file_name: log.file_name,
        fields: log.fields.clone(),
        model: log.model,
        created_by: log.created_by,
        created_by_name: log.created_by_name,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group() -> GroupsRow {
        GroupsRow {
            id: 1,
            name: "Magasin".into(),
            color: None,
            nocodb_config_id: None,
            nocodb_table_name: None,
            nocodb_table_id: None,
            invoice_column_name: None,
            nocodb_bl_column_name: None,
            nocodb_amount_column_name: None,
            nocodb_invoice_amount_ttc_column_name: None,
            nocodb_supplier_column_name: None,
            nocodb_due_date_column_name: None,
            webhook_url: None,
            address: None,
            phone: None,
            logo: None,
            smtp_enabled: None,
            smtp_host: None,
            smtp_port: None,
            smtp_secure: None,
            smtp_user: None,
            smtp_password: None,
            smtp_sender_email: None,
            smtp_sender_name: None,
            created_at: None,
            updated_at: None,
        }
    }

    #[test]
    fn ligne_nocodb_avec_les_colonnes_des_workflows() {
        let fields = InvoiceFields {
            reference: Some("F1".into()),
            invoice_date: Some("2026-12-01".into()),
            amount_ht: Some(100.0),
            amount_tva: Some(20.0),
            amount_ttc: Some(120.0),
            bl_number: Some("BL9".into()),
            due_date: None,
        };
        let row = nocodb_row(&group(), &fields, "Lactalis", "Facture");
        assert_eq!(row["RefFacture"], "F1");
        assert_eq!(row["Montant HT"], 100.0);
        assert_eq!(row["Montant TTC"], 120.0);
        assert_eq!(row["Fournisseurs"], "Lactalis");
        assert_eq!(row["Sort"], "Facture");
        assert_eq!(row["Numero_BL"], "BL9");
        assert!(!row.contains_key("Echeance"));
    }

    #[test]
    fn champs_corriges() {
        let fields = submitted_fields(Some(
            r#"{"reference":" F1 ","invoiceDate":"2026-12-01","amountTtc":"1 200,50","dueDate":""}"#,
        ))
        .unwrap();
        assert_eq!(fields.reference.as_deref(), Some("F1"));
        assert_eq!(fields.amount_ttc, Some(1200.5));
        assert_eq!(fields.due_date, None);
        assert!(submitted_fields(Some(r#"{"reference":""}"#)).is_err());
        assert!(submitted_fields(Some(r#"{"reference":"F1","invoiceDate":"01/12/2026"}"#)).is_err());
    }

    #[test]
    fn message_mattermost() {
        let fields = InvoiceFields {
            reference: Some("F1".into()),
            invoice_date: Some("2026-12-01".into()),
            amount_ttc: Some(120.0),
            ..Default::default()
        };
        let text = mattermost_message(&fields, "Lactalis", "Facture", "Frouard");
        assert!(text.contains("Nouvel(le) Facture F1 Lactalis"));
        assert!(text.contains("**Date facture :** 01/12/2026"));
        assert!(text.contains("Total TTC : **120.00 €**"));
    }
}
