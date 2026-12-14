// Courriel de demande de documents aux fournisseurs (rapprochement BL / factures) :
// - contenu : services/mail_templates.rs (modèles facture / BL et signature réglés
//   dans Paramètres > Mails fournisseurs) ;
// - envoi : compte SMTP de la fiche du magasin s'il est activé, sinon celui des
//   paramètres (mot de passe chiffré en base, déchiffré au moment de l'envoi),
//   images de la signature jointes en pièces intégrées « cid: » ;
// - journal : table supplier_mail_logs (storage.createSupplierMailLog).

use std::time::Duration;

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use lettre::message::header::{ContentDisposition, ContentId, ContentType};
use lettre::message::{Body, Mailbox, Mailboxes, MultiPart, SinglePart, header};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use rand::RngCore;
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use crate::schema::{GroupsRow, SupplierMailLogsRow};
use crate::services::mail_templates::Composed;

/// Livraison telle que la lit le contenu du mail (SupplierMailDelivery)
#[derive(Debug, Clone, Default)]
pub struct MailDelivery {
    pub bl_number: Option<String>,
    pub bl_amount: Option<Decimal>,
    pub invoice_reference: Option<String>,
    pub scheduled_date: Option<NaiveDate>,
    pub delivered_date: Option<NaiveDateTime>,
    pub supplier_name: Option<String>,
    pub group_name: Option<String>,
    /// Document demandé au fournisseur
    pub document: DocumentRequest,
}

/// Document demandé dans le mail : la facture, le BL, ou l'un des deux (ancien mail)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DocumentRequest {
    Invoice,
    Bl,
    #[default]
    Either,
}

impl DocumentRequest {
    /// « invoice », « bl » ; toute autre valeur (ou rien) : l'un ou l'autre
    pub fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("invoice") => Self::Invoice,
            Some("bl") => Self::Bl,
            _ => Self::Either,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Invoice => "invoice",
            Self::Bl => "bl",
            Self::Either => "either",
        }
    }

}

/// Coordonnées du magasin reprises dans la signature (StoreSignature)
#[derive(Debug, Clone, Default)]
pub struct StoreSignature {
    pub name: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
}

impl StoreSignature {
    /// Signature d'un magasin : nom, adresse, téléphone, adresse d'expédition
    pub fn of_group(group: &GroupsRow) -> Self {
        Self {
            name: Some(group.name.clone()),
            address: group.address.clone(),
            phone: group.phone.clone(),
            email: group.smtp_sender_email.clone(),
        }
    }
}

/// Valeur « vraie » en JavaScript : présente et non vide
fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|text| !text.is_empty())
}

/// formatDate : jj/mm/aaaa de la date de livraison, sinon de la date prévue
pub(crate) fn formatted_date(delivery: &MailDelivery) -> Option<String> {
    let date = match (delivery.delivered_date, delivery.scheduled_date) {
        (Some(delivered), _) => delivered.date(),
        (None, Some(scheduled)) => scheduled,
        (None, None) => return None,
    };
    Some(format!("{:02}/{:02}/{}", date.day(), date.month(), date.year()))
}

/// buildDeliveryDetails : seules les informations renseignées sont listées
pub(crate) fn delivery_details(delivery: &MailDelivery) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(name) = filled(&delivery.supplier_name) {
        lines.push(format!("Fournisseur : {name}"));
    }
    if let Some(name) = filled(&delivery.group_name) {
        lines.push(format!("Magasin : {name}"));
    }
    if let Some(date) = formatted_date(delivery) {
        lines.push(format!("Date de livraison : {date}"));
    }
    if let Some(bl) = filled(&delivery.bl_number) {
        lines.push(format!("N° de BL : {bl}"));
    }
    if let Some(amount) = delivery.bl_amount {
        // parseFloat(montant).toFixed(2)
        lines.push(format!("Montant du BL : {} €", to_fixed_2(amount)));
    }
    if let Some(reference) = filled(&delivery.invoice_reference) {
        lines.push(format!("Référence facture : {reference}"));
    }
    if lines.is_empty() {
        lines.push("(informations de livraison à préciser)".to_string());
    }
    lines
}

/// parseFloat(montant).toFixed(2) d'un montant à deux décimales au plus
/// (« -0 » s'écrit « 0.00 »)
fn to_fixed_2(amount: Decimal) -> String {
    let amount = amount.round_dp(2);
    let amount = if amount.is_zero() { Decimal::ZERO } else { amount };
    format!("{amount:.2}")
}

// ---------- Envoi ----------

/// Compte d'envoi : celui de la fiche d'un magasin ou celui des paramètres
/// (Paramètres > Mails fournisseurs) ; mot de passe chiffré en base
#[derive(Debug, Clone, Default)]
pub struct SmtpAccount {
    pub host: Option<String>,
    pub port: Option<i32>,
    pub secure: bool,
    pub user: Option<String>,
    pub password: Option<String>,
    pub sender_email: Option<String>,
    pub sender_name: Option<String>,
}

impl SmtpAccount {
    /// Compte de la fiche du magasin ; nom d'expéditeur par défaut : le nom du magasin
    pub fn of_group(group: &GroupsRow) -> Self {
        Self {
            host: group.smtp_host.clone(),
            port: group.smtp_port,
            secure: group.smtp_secure == Some(true),
            user: group.smtp_user.clone(),
            password: group.smtp_password.clone(),
            sender_email: group.smtp_sender_email.clone(),
            sender_name: group
                .smtp_sender_name
                .clone()
                .filter(|name| !crate::js::trim(name).is_empty())
                .or_else(|| Some(group.name.clone())),
        }
    }

    /// Ce qu'il reste à renseigner pour envoyer
    pub fn missing(&self) -> Vec<&'static str> {
        let blank = |value: &Option<String>| crate::js::trim(value.as_deref().unwrap_or_default()).is_empty();
        let mut missing = Vec::new();
        if blank(&self.host) {
            missing.push("serveur SMTP");
        }
        if self.port.is_none_or(|port| port == 0) {
            missing.push("port SMTP");
        }
        if blank(&self.sender_email) {
            missing.push("adresse expéditeur");
        }
        missing
    }
}

/// getMissingSmtpFields : ce qu'il reste à renseigner sur la fiche du magasin
pub fn missing_smtp_fields(group: &GroupsRow) -> Vec<&'static str> {
    SmtpAccount::of_group(group).missing()
}

/// Erreur d'envoi : le message que nodemailer donnerait pour les cas courants
/// (serveur injoignable, nom inconnu), sinon celui de lettre
fn smtp_error_message(error: &lettre::transport::smtp::Error, host: &str, port: u16) -> String {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(io) = current.downcast_ref::<std::io::Error>() {
            if io.kind() == std::io::ErrorKind::ConnectionRefused {
                return format!("connect ECONNREFUSED {host}:{port}");
            }
            if io.to_string().contains("failed to lookup address") {
                return format!("getaddrinfo ENOTFOUND {host}");
            }
        }
        source = current.source();
    }
    error.to_string()
}

/// Transporteur SMTP (createTransporter) : authentification seulement si un
/// utilisateur et un mot de passe sont renseignés
fn transport(
    account: &SmtpAccount,
    encryption_key: &str,
) -> Result<(AsyncSmtpTransport<Tokio1Executor>, String, u16), String> {
    let missing = account.missing();
    if !missing.is_empty() {
        return Err(format!("Configuration SMTP incomplète : {}", missing.join(", ")));
    }
    let password = match account.password.as_deref() {
        Some(value) if !value.is_empty() => Some(crate::crypto::decrypt(value, encryption_key)?),
        _ => None,
    };
    let host = crate::js::trim(account.host.as_deref().unwrap_or_default()).to_string();
    let port = u16::try_from(account.port.unwrap_or_default())
        .map_err(|_| format!("Port SMTP invalide : {:?}", account.port))?;
    // secure : TLS dès la connexion ; sinon STARTTLS si le serveur le propose (un
    // nom d'hôte inutilisable en TLS laisse alors la connexion échouer d'elle-même)
    let tls = match (account.secure, TlsParameters::new(host.clone())) {
        (true, parameters) => Tls::Wrapper(parameters.map_err(|error| error.to_string())?),
        (false, Ok(parameters)) => Tls::Opportunistic(parameters),
        (false, Err(_)) => Tls::None,
    };
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host.clone())
        .port(port)
        .tls(tls)
        .timeout(Some(Duration::from_secs(60)));
    let user = account.user.as_deref().map(crate::js::trim).unwrap_or_default();
    if let Some(password) = password.filter(|password| !password.is_empty() && !user.is_empty()) {
        builder = builder.credentials(Credentials::new(user.to_string(), password));
    }
    Ok((builder.build(), host, port))
}

/// verifySmtpConfig : connexion, présentation et authentification, sans envoi
pub async fn verify_smtp_config(group: &GroupsRow, encryption_key: &str) -> Result<(), String> {
    verify_account(&SmtpAccount::of_group(group), encryption_key).await
}

pub async fn verify_account(account: &SmtpAccount, encryption_key: &str) -> Result<(), String> {
    let (transport, host, port) = transport(account, encryption_key)?;
    transport
        .test_connection()
        .await
        .map(|_| ())
        .map_err(|error| smtp_error_message(&error, &host, port))
}

/// Identifiant du message, au format de nodemailer : <xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx@domaine>
fn message_id(sender_email: &str) -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let domain = sender_email.rsplit('@').next().unwrap_or("localhost");
    format!(
        "<{}-{}-{}-{}-{}@{domain}>",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Envoie un mail composé (texte, HTML et images intégrées) et rend
/// l'identifiant du message, ou le message d'erreur à journaliser
pub async fn send_composed(
    account: &SmtpAccount,
    mail: &Composed,
    to: &str,
    encryption_key: &str,
) -> Result<String, String> {
    send_composed_with_cc(account, mail, to, None, encryption_key).await
}

/// send_composed avec une copie (Cc) facultative : une ou plusieurs adresses
/// séparées par des virgules
pub async fn send_composed_with_cc(
    account: &SmtpAccount,
    mail: &Composed,
    to: &str,
    cc: Option<&str>,
    encryption_key: &str,
) -> Result<String, String> {
    let (transport, host, port) = transport(account, encryption_key)?;
    let sender_email = crate::js::trim(account.sender_email.as_deref().unwrap_or_default()).to_string();
    let sender_name = account
        .sender_name
        .as_deref()
        .map(crate::js::trim)
        .filter(|name| !name.is_empty());
    let invalid = |error: lettre::address::AddressError| error.to_string();
    let from = Mailbox::new(
        sender_name.map(str::to_string),
        sender_email.parse().map_err(invalid)?,
    );
    let reply_to = Mailbox::new(None, sender_email.parse().map_err(invalid)?);
    let to: Mailboxes = crate::js::trim(to).parse().map_err(invalid)?;
    let cc: Option<Mailboxes> = match cc.map(crate::js::trim).filter(|cc| !cc.is_empty()) {
        Some(cc) => Some(cc.parse().map_err(invalid)?),
        None => None,
    };

    let html_part = SinglePart::html(mail.html.clone());
    let text_part = SinglePart::plain(mail.text.clone());
    let alternative = if mail.images.is_empty() {
        MultiPart::alternative().singlepart(text_part).singlepart(html_part)
    } else {
        let mut related = MultiPart::related().singlepart(html_part);
        for image in &mail.images {
            let content_type = ContentType::parse(&format!("{}; name={}", image.content_type, image.filename))
                .map_err(|error| error.to_string())?;
            related = related.singlepart(
                SinglePart::builder()
                    .header(content_type)
                    .header(ContentId::from(format!("<{}>", image.cid)))
                    .header(ContentDisposition::inline_with_name(&image.filename))
                    .body(Body::new(image.content.clone())),
            );
        }
        MultiPart::alternative().singlepart(text_part).multipart(related)
    };
    let body = if mail.attachments.is_empty() {
        alternative
    } else {
        let mut mixed = MultiPart::mixed().multipart(alternative);
        for attachment in &mail.attachments {
            let content_type = ContentType::parse(&attachment.content_type)
                .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("type par défaut"));
            mixed = mixed.singlepart(
                lettre::message::Attachment::new(attachment.filename.clone())
                    .body(attachment.content.clone(), content_type),
            );
        }
        mixed
    };
    let id = message_id(&sender_email);
    let mut builder = Message::builder().from(from).mailbox(header::To::from(to));
    if let Some(cc) = cc {
        builder = builder.mailbox(header::Cc::from(cc));
    }
    let message = builder
        .reply_to(reply_to)
        .subject(mail.subject.clone())
        .message_id(Some(id.clone()))
        .multipart(body)
        .map_err(|error| error.to_string())?;
    transport
        .send(message)
        .await
        .map_err(|error| smtp_error_message(&error, &host, port))?;
    Ok(id)
}

/// Ligne du journal des relances (insertSupplierMailLogSchema)
#[derive(Debug, Clone)]
pub struct MailLog {
    pub delivery_id: i32,
    pub group_id: i32,
    pub supplier_id: Option<i32>,
    pub supplier_name: Option<String>,
    pub sent_to: String,
    pub subject: String,
    /// « sent » ou « failed »
    pub status: &'static str,
    pub error_message: Option<String>,
    pub message_id: Option<String>,
    pub sent_by: String,
    pub sent_by_name: String,
    /// invoice, bl ou either
    pub document_type: &'static str,
}

/// storage.createSupplierMailLog
pub async fn record_mail_log(db: &PgPool, log: &MailLog) -> Result<SupplierMailLogsRow, sqlx::Error> {
    let mut data = Map::new();
    data.insert("deliveryId".into(), json!(log.delivery_id));
    data.insert("groupId".into(), json!(log.group_id));
    data.insert("supplierId".into(), json!(log.supplier_id));
    data.insert("supplierName".into(), json!(log.supplier_name));
    data.insert("sentTo".into(), json!(log.sent_to));
    data.insert("subject".into(), json!(log.subject));
    data.insert("status".into(), json!(log.status));
    data.insert("errorMessage".into(), json!(log.error_message));
    data.insert("messageId".into(), json!(log.message_id));
    data.insert("sentBy".into(), json!(log.sent_by));
    data.insert("sentByName".into(), Value::String(log.sent_by_name.clone()));
    data.insert("documentType".into(), json!(log.document_type));
    crate::db::insert::<SupplierMailLogsRow>(db, &data).await
}

