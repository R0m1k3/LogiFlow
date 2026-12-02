// Paramètres > Mails fournisseurs (admin) : compte d'envoi, modèles « facture »
// et « BL », signature HTML avec images. Une seule ligne (id = 1) dans
// supplier_mail_settings ; le mot de passe est chiffré et jamais renvoyé.
//
// GET  /api/supplier-mail-settings          réglages, modèles par défaut, variables
// PUT  /api/supplier-mail-settings          enregistrement
// POST /api/supplier-mail-settings/preview  aperçu d'un mail (réglages en cours, non enregistrés)
// POST /api/supplier-mail-settings/test     mail d'exemple envoyé avec les réglages enregistrés
// PUT  /api/supplier-mail-settings/stores/{id}       compte d'envoi propre à un magasin (colonnes smtp_* de groups)
// POST /api/supplier-mail-settings/stores/{id}/test  mail d'exemple avec le compte que le magasin utilise vraiment

use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::FromRow;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::error::{ApiResult, AppError, OrInternal};
use crate::request::JsonBody;
use crate::schema::GroupsRow;
use crate::services::mail::{self, DocumentRequest, MailDelivery, SmtpAccount, StoreSignature};
use crate::services::mail_templates::{self, ComposeInput, MailContentSettings};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/supplier-mail-settings", get(read).put(save))
        .route("/api/supplier-mail-settings/preview", post(preview))
        .route("/api/supplier-mail-settings/test", post(send_test))
        .route("/api/supplier-mail-settings/stores/{id}", put(save_store))
        .route("/api/supplier-mail-settings/stores/{id}/test", post(send_store_test))
}

/// Signature : 5 Mo au plus (images comprises)
const SIGNATURE_MAX: usize = 5 * 1024 * 1024;

#[derive(Debug, Clone, Default, FromRow)]
pub struct MailSettingsRow {
    pub smtp_enabled: bool,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<i32>,
    pub smtp_secure: bool,
    pub smtp_user: Option<String>,
    pub smtp_password: Option<String>,
    pub smtp_sender_email: Option<String>,
    pub smtp_sender_name: Option<String>,
    pub invoice_subject: Option<String>,
    pub invoice_body: Option<String>,
    pub bl_subject: Option<String>,
    pub bl_body: Option<String>,
    pub signature_html: Option<String>,
    pub updated_by: Option<String>,
    pub updated_at: Option<NaiveDateTime>,
}

impl MailSettingsRow {
    pub fn account(&self) -> SmtpAccount {
        SmtpAccount {
            host: self.smtp_host.clone(),
            port: self.smtp_port,
            secure: self.smtp_secure,
            user: self.smtp_user.clone(),
            password: self.smtp_password.clone(),
            sender_email: self.smtp_sender_email.clone(),
            sender_name: self.smtp_sender_name.clone(),
        }
    }

    pub fn content(&self) -> MailContentSettings {
        MailContentSettings {
            invoice_subject: self.invoice_subject.clone(),
            invoice_body: self.invoice_body.clone(),
            bl_subject: self.bl_subject.clone(),
            bl_body: self.bl_body.clone(),
            signature_html: self.signature_html.clone(),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "smtpEnabled": self.smtp_enabled,
            "smtpHost": self.smtp_host,
            "smtpPort": self.smtp_port,
            "smtpSecure": self.smtp_secure,
            "smtpUser": self.smtp_user,
            "hasPassword": self.smtp_password.as_deref().is_some_and(|password| !password.is_empty()),
            "smtpSenderEmail": self.smtp_sender_email,
            "smtpSenderName": self.smtp_sender_name,
            "invoiceSubject": self.invoice_subject,
            "invoiceBody": self.invoice_body,
            "blSubject": self.bl_subject,
            "blBody": self.bl_body,
            "signatureHtml": self.signature_html,
            "updatedBy": self.updated_by,
            "updatedAt": self.updated_at.map(|date| crate::js::iso(&date.and_utc())),
        })
    }
}

pub async fn load(db: &sqlx::PgPool) -> Result<Option<MailSettingsRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT smtp_enabled, smtp_host, smtp_port, smtp_secure, smtp_user, smtp_password,
                smtp_sender_email, smtp_sender_name, invoice_subject, invoice_body, bl_subject,
                bl_body, signature_html, updated_by, updated_at
           FROM supplier_mail_settings WHERE id = 1",
    )
    .fetch_optional(db)
    .await
}

/// Compte d'envoi d'un magasin : celui de sa fiche s'il est activé, sinon celui des
/// paramètres (nom d'expéditeur par défaut : le nom du magasin)
pub fn account_for_group(group: &GroupsRow, settings: Option<&MailSettingsRow>) -> Result<SmtpAccount, String> {
    if group.smtp_enabled == Some(true) {
        let account = SmtpAccount::of_group(group);
        let missing = account.missing();
        if !missing.is_empty() {
            return Err(format!(
                "Configuration SMTP incomplète pour {} : {}",
                group.name,
                missing.join(", ")
            ));
        }
        return Ok(account);
    }
    match settings.filter(|settings| settings.smtp_enabled) {
        Some(settings) => {
            let mut account = settings.account();
            if account.sender_name.as_deref().is_none_or(|name| name.trim().is_empty()) {
                account.sender_name = Some(group.name.clone());
            }
            let missing = account.missing();
            if !missing.is_empty() {
                return Err(format!(
                    "Compte d'envoi incomplet (Paramètres > Mails fournisseurs) : {}",
                    missing.join(", ")
                ));
            }
            Ok(account)
        }
        None => Err(
            "L'envoi de mails n'est pas configuré : renseignez le compte d'envoi dans Paramètres > Mails fournisseurs."
                .to_string(),
        ),
    }
}

fn admin_only(user: &CurrentUser) -> Result<(), AppError> {
    if user.is_admin() {
        Ok(())
    } else {
        Err(AppError::forbidden("Réservé aux administrateurs"))
    }
}

fn placeholders() -> Value {
    Value::Array(
        mail_templates::PLACEHOLDERS
            .iter()
            .map(|(name, description)| json!({ "name": name, "description": description }))
            .collect(),
    )
}

async fn read(State(state): State<AppState>, user: CurrentUser) -> ApiResult {
    admin_only(&user)?;
    let settings = load(&state.db)
        .await
        .or_500("Lecture des paramètres de mail impossible")?
        .unwrap_or_default();
    let stores = all_stores(&state.db).await?;
    Ok(Json(json!({
        "settings": settings.to_json(),
        "stores": stores.iter().map(store_json).collect::<Vec<_>>(),
        "defaults": {
            "invoice": mail_templates::default_template(DocumentRequest::Invoice),
            "bl": mail_templates::default_template(DocumentRequest::Bl),
        },
        "placeholders": placeholders(),
    }))
    .into_response())
}

/// Texte facultatif du corps : absent ou vide → NULL (modèle par défaut)
fn optional_text(body: &Value, key: &str) -> Result<Option<String>, AppError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(AppError::bad_request(&format!("{key} doit être un texte"))),
    }
}

fn content_from(body: &Value) -> Result<MailContentSettings, AppError> {
    let signature = optional_text(body, "signatureHtml")?;
    if signature.as_ref().is_some_and(|signature| signature.len() > SIGNATURE_MAX) {
        return Err(AppError::bad_request(
            "Signature trop lourde (5 Mo au plus) : réduisez la taille des images",
        ));
    }
    Ok(MailContentSettings {
        invoice_subject: optional_text(body, "invoiceSubject")?,
        invoice_body: optional_text(body, "invoiceBody")?,
        bl_subject: optional_text(body, "blSubject")?,
        bl_body: optional_text(body, "blBody")?,
        signature_html: signature
            .map(|signature| mail_templates::sanitize_signature(&signature))
            .filter(|signature| !signature.trim().is_empty()),
    })
}

async fn save(State(state): State<AppState>, user: CurrentUser, JsonBody(body): JsonBody) -> ApiResult {
    admin_only(&user)?;
    let content = content_from(&body)?;
    let port = match body.get("smtpPort") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.trim().is_empty() => None,
        Some(value) => {
            let port = value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
                .filter(|port| (1..=65535).contains(port))
                .ok_or_else(|| AppError::bad_request("Port SMTP invalide (1 à 65535)"))?;
            Some(port as i32)
        }
    };
    let flag = |key: &str| body.get(key).and_then(Value::as_bool).unwrap_or(false);
    let text = |key: &str| optional_text(&body, key).map(|value| value.map(|text| text.trim().to_string()));

    // Mot de passe : remplacé s'il est saisi, effacé sur demande, gardé sinon
    let current = load(&state.db).await.or_500("Lecture des paramètres de mail impossible")?;
    let password = match optional_text(&body, "smtpPassword")? {
        Some(password) => Some(crate::crypto::encrypt(&password, &state.config.encryption_key)),
        None if flag("clearPassword") => None,
        None => current.and_then(|current| current.smtp_password),
    };

    sqlx::query(
        "INSERT INTO supplier_mail_settings
           (id, smtp_enabled, smtp_host, smtp_port, smtp_secure, smtp_user, smtp_password,
            smtp_sender_email, smtp_sender_name, invoice_subject, invoice_body, bl_subject,
            bl_body, signature_html, updated_by, updated_at)
         VALUES (1, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, CURRENT_TIMESTAMP)
         ON CONFLICT (id) DO UPDATE SET
           smtp_enabled = EXCLUDED.smtp_enabled, smtp_host = EXCLUDED.smtp_host,
           smtp_port = EXCLUDED.smtp_port, smtp_secure = EXCLUDED.smtp_secure,
           smtp_user = EXCLUDED.smtp_user, smtp_password = EXCLUDED.smtp_password,
           smtp_sender_email = EXCLUDED.smtp_sender_email, smtp_sender_name = EXCLUDED.smtp_sender_name,
           invoice_subject = EXCLUDED.invoice_subject, invoice_body = EXCLUDED.invoice_body,
           bl_subject = EXCLUDED.bl_subject, bl_body = EXCLUDED.bl_body,
           signature_html = EXCLUDED.signature_html, updated_by = EXCLUDED.updated_by,
           updated_at = EXCLUDED.updated_at",
    )
    .bind(flag("smtpEnabled"))
    .bind(text("smtpHost")?)
    .bind(port)
    .bind(flag("smtpSecure"))
    .bind(text("smtpUser")?)
    .bind(password)
    .bind(text("smtpSenderEmail")?)
    .bind(text("smtpSenderName")?)
    .bind(&content.invoice_subject)
    .bind(&content.invoice_body)
    .bind(&content.bl_subject)
    .bind(&content.bl_body)
    .bind(&content.signature_html)
    .bind(user.id())
    .execute(&state.db)
    .await
    .or_500("Enregistrement des paramètres de mail impossible")?;

    let saved = load(&state.db)
        .await
        .or_500("Lecture des paramètres de mail impossible")?
        .unwrap_or_default();
    Ok(Json(json!({ "success": true, "settings": saved.to_json() })).into_response())
}

/// Livraison d'exemple pour l'aperçu et le mail de test
fn sample_delivery(document: DocumentRequest, store_name: Option<String>) -> MailDelivery {
    MailDelivery {
        bl_number: Some("BL-12345".into()),
        bl_amount: Some(Decimal::new(125040, 2)),
        invoice_reference: None,
        scheduled_date: Some(Utc::now().date_naive()),
        delivered_date: None,
        supplier_name: Some("Fournisseur exemple".into()),
        group_name: store_name,
        document,
    }
}

/// Magasin d'exemple : le premier magasin (signature par défaut, nom)
async fn sample_store(db: &sqlx::PgPool) -> Option<GroupsRow> {
    sqlx::query_as::<_, GroupsRow>(&<GroupsRow as crate::db::Table>::select("ORDER BY id LIMIT 1"))
        .fetch_optional(db)
        .await
        .unwrap_or_else(|error| {
            tracing::error!(%error, "lecture du magasin d'exemple");
            None
        })
}

fn document_of(body: &Value) -> DocumentRequest {
    match DocumentRequest::parse(body.get("documentType").and_then(Value::as_str)) {
        DocumentRequest::Either => DocumentRequest::Invoice,
        document => document,
    }
}

async fn preview(State(state): State<AppState>, user: CurrentUser, JsonBody(body): JsonBody) -> ApiResult {
    admin_only(&user)?;
    let content = content_from(&body)?;
    let group = sample_store(&state.db).await;
    let mut store = group.as_ref().map(StoreSignature::of_group).unwrap_or_default();
    if let Some(email) = optional_text(&body, "smtpSenderEmail")? {
        store.email = Some(email);
    }
    let delivery = sample_delivery(document_of(&body), group.as_ref().map(|group| group.name.clone()));
    let user_name = super::reconciliation::display_name(&user);
    let mail = mail_templates::compose(&ComposeInput {
        delivery: &delivery,
        settings: Some(&content),
        store: &store,
        store_logo: group.as_ref().and_then(|group| group.logo.as_deref()),
        user_name: &user_name,
        inline_images: false,
    });
    Ok(Json(json!({ "subject": mail.subject, "html": mail.html, "text": mail.text })).into_response())
}

async fn send_test(State(state): State<AppState>, user: CurrentUser, JsonBody(body): JsonBody) -> ApiResult {
    admin_only(&user)?;
    let to = body
        .get("to")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|to| to.contains('@'))
        .ok_or_else(|| AppError::bad_request("Adresse de destination invalide"))?
        .to_string();
    let settings = load(&state.db)
        .await
        .or_500("Lecture des paramètres de mail impossible")?
        .filter(|settings| settings.smtp_enabled)
        .ok_or_else(|| {
            AppError::bad_request("Activez et enregistrez d'abord le compte d'envoi")
        })?;
    let group = sample_store(&state.db).await;
    let mut account = settings.account();
    if account.sender_name.as_deref().is_none_or(|name| name.trim().is_empty()) {
        account.sender_name = group.as_ref().map(|group| group.name.clone());
    }
    let missing = account.missing();
    if !missing.is_empty() {
        return Err(AppError::bad_request(&format!(
            "Compte d'envoi incomplet : {}",
            missing.join(", ")
        )));
    }
    let mut store = group.as_ref().map(StoreSignature::of_group).unwrap_or_default();
    store.email = account.sender_email.clone();
    let delivery = sample_delivery(document_of(&body), group.as_ref().map(|group| group.name.clone()));
    let user_name = super::reconciliation::display_name(&user);
    let content = settings.content();
    let mut composed = mail_templates::compose(&ComposeInput {
        delivery: &delivery,
        settings: Some(&content),
        store: &store,
        store_logo: group.as_ref().and_then(|group| group.logo.as_deref()),
        user_name: &user_name,
        inline_images: true,
    });
    composed.subject = format!("[Test] {}", composed.subject);
    mail::send_composed(&account, &composed, &to, &state.config.encryption_key)
        .await
        .map_err(|message| AppError::bad_request(&format!("Envoi impossible : {message}")))?;
    Ok(Json(json!({ "success": true, "message": format!("Mail de test envoyé à {to}") })).into_response())
}

// ---------- Compte d'envoi par magasin ----------

async fn all_stores(db: &sqlx::PgPool) -> Result<Vec<GroupsRow>, AppError> {
    sqlx::query_as::<_, GroupsRow>(&<GroupsRow as crate::db::Table>::select("ORDER BY name"))
        .fetch_all(db)
        .await
        .or_500("Lecture des magasins impossible")
}

async fn store_by_id(db: &sqlx::PgPool, id: &str) -> Result<GroupsRow, AppError> {
    let id = crate::request::int_id(id, "Magasin introuvable")?;
    crate::db::find_by_id::<GroupsRow>(db, id)
        .await
        .or_500("Lecture du magasin impossible")?
        .ok_or_else(|| AppError::not_found("Magasin introuvable"))
}

/// Compte d'un magasin, sans le mot de passe
fn store_json(group: &GroupsRow) -> Value {
    json!({
        "groupId": group.id,
        "name": group.name,
        "smtpEnabled": group.smtp_enabled == Some(true),
        "smtpHost": group.smtp_host,
        "smtpPort": group.smtp_port,
        "smtpSecure": group.smtp_secure == Some(true),
        "smtpUser": group.smtp_user,
        "hasPassword": group.smtp_password.as_deref().is_some_and(|password| !password.is_empty()),
        "smtpSenderEmail": group.smtp_sender_email,
        "smtpSenderName": group.smtp_sender_name,
    })
}

fn is_email(value: &str) -> bool {
    match value.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !value.contains(char::is_whitespace)
        }
        None => false,
    }
}

/// Port facultatif : nombre ou texte, 1 à 65535
fn port_of(body: &Value) -> Result<Option<i32>, AppError> {
    match body.get("smtpPort") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(value) => value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
            .filter(|port| (1..=65535).contains(port))
            .map(|port| Some(port as i32))
            .ok_or_else(|| AppError::bad_request("Port SMTP invalide (1 à 65535)")),
    }
}

/// Enregistre le compte propre d'un magasin. Désactivé : le magasin passe par le
/// compte général (les champs saisis sont gardés pour une réactivation)
async fn save_store(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody,
) -> ApiResult {
    admin_only(&user)?;
    let group = store_by_id(&state.db, &id).await?;
    let flag = |key: &str| body.get(key).and_then(Value::as_bool).unwrap_or(false);
    let text = |key: &str| optional_text(&body, key).map(|value| value.map(|text| text.trim().to_string()));
    let enabled = flag("smtpEnabled");
    let host = text("smtpHost")?;
    let port = port_of(&body)?;
    let sender_email = text("smtpSenderEmail")?;
    let password = match optional_text(&body, "smtpPassword")? {
        Some(password) => Some(crate::crypto::encrypt(&password, &state.config.encryption_key)),
        None if flag("clearPassword") => None,
        None => group.smtp_password.clone(),
    };
    if let Some(email) = sender_email.as_deref().filter(|email| !is_email(email)) {
        return Err(AppError::bad_request(&format!("Adresse d'expédition invalide : {email}")));
    }
    if enabled {
        let mut missing = Vec::new();
        if host.is_none() {
            missing.push("serveur SMTP");
        }
        if port.is_none() {
            missing.push("port");
        }
        if sender_email.is_none() {
            missing.push("adresse d'expédition");
        }
        if !missing.is_empty() {
            return Err(AppError::bad_request(&format!(
                "Compte de {} incomplet : {}",
                group.name,
                missing.join(", ")
            )));
        }
    }
    sqlx::query(
        "UPDATE groups SET smtp_enabled = $2, smtp_host = $3, smtp_port = $4, smtp_secure = $5,
                smtp_user = $6, smtp_password = $7, smtp_sender_email = $8, smtp_sender_name = $9,
                updated_at = CURRENT_TIMESTAMP
          WHERE id = $1",
    )
    .bind(group.id)
    .bind(enabled)
    .bind(host)
    .bind(port)
    .bind(flag("smtpSecure"))
    .bind(text("smtpUser")?)
    .bind(password)
    .bind(sender_email)
    .bind(text("smtpSenderName")?)
    .execute(&state.db)
    .await
    .or_500("Enregistrement du compte du magasin impossible")?;
    let saved = store_by_id(&state.db, &group.id.to_string()).await?;
    Ok(Json(json!({ "success": true, "store": store_json(&saved) })).into_response())
}

/// Mail d'exemple envoyé avec le compte que le magasin utilise vraiment : le sien
/// s'il est activé, sinon le compte général
async fn send_store_test(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody,
) -> ApiResult {
    admin_only(&user)?;
    let to = body
        .get("to")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|to| is_email(to))
        .ok_or_else(|| AppError::bad_request("Adresse de destination invalide"))?
        .to_string();
    let group = store_by_id(&state.db, &id).await?;
    let settings = load(&state.db).await.or_500("Lecture des paramètres de mail impossible")?;
    let account = account_for_group(&group, settings.as_ref()).map_err(|message| AppError::bad_request(&message))?;
    let mut store = StoreSignature::of_group(&group);
    store.email = account.sender_email.clone();
    let delivery = sample_delivery(DocumentRequest::Invoice, Some(group.name.clone()));
    let user_name = super::reconciliation::display_name(&user);
    let content = settings.as_ref().map(MailSettingsRow::content);
    let mut composed = mail_templates::compose(&ComposeInput {
        delivery: &delivery,
        settings: content.as_ref(),
        store: &store,
        store_logo: group.logo.as_deref(),
        user_name: &user_name,
        inline_images: true,
    });
    composed.subject = format!("[Test {}] {}", group.name, composed.subject);
    mail::send_composed(&account, &composed, &to, &state.config.encryption_key)
        .await
        .map_err(|message| AppError::bad_request(&format!("Envoi impossible : {message}")))?;
    let which = if group.smtp_enabled == Some(true) {
        "compte du magasin"
    } else {
        "compte général"
    };
    Ok(Json(json!({
        "success": true,
        "message": format!(
            "Mail de test envoyé à {to} depuis {} ({which})",
            account.sender_email.as_deref().unwrap_or_default()
        ),
    }))
    .into_response())
}

#[cfg(test)]
mod store_account_tests {
    use super::*;

    #[test]
    fn adresse_d_expedition() {
        assert!(is_email("frouard@magasin.fr"));
        assert!(!is_email("frouard@magasin"));
        assert!(!is_email("@magasin.fr"));
        assert!(!is_email("frouard magasin@x.fr"));
    }

    #[test]
    fn port_facultatif() {
        assert_eq!(port_of(&json!({})).unwrap(), None);
        assert_eq!(port_of(&json!({ "smtpPort": "" })).unwrap(), None);
        assert_eq!(port_of(&json!({ "smtpPort": "465" })).unwrap(), Some(465));
        assert_eq!(port_of(&json!({ "smtpPort": 587 })).unwrap(), Some(587));
        assert!(port_of(&json!({ "smtpPort": 70000 })).is_err());
    }
}
