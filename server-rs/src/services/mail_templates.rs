// Contenu des mails de demande de documents aux fournisseurs, réglable dans
// Paramètres > Mails fournisseurs :
// - deux modèles (facture PDF, BL Excel) : objet et texte, avec des variables
//   {fournisseur}, {magasin}, {livraison}… ; un modèle vide reprend le texte par défaut ;
// - une signature HTML (texte mis en forme, images) ; vide : signature du magasin
//   (nom, adresse, téléphone, adresse d'envoi et logo de sa fiche).
// Les images de la signature (data URI) sont jointes au mail en pièces intégrées
// (cid:), qu'Outlook affiche sans bloquer d'images distantes.

use std::collections::HashSet;

use serde::Serialize;

use crate::services::mail::{DocumentRequest, MailDelivery, StoreSignature, delivery_details, formatted_date};

/// Modèles et signature enregistrés (colonnes de supplier_mail_settings)
#[derive(Debug, Clone, Default)]
pub struct MailContentSettings {
    pub invoice_subject: Option<String>,
    pub invoice_body: Option<String>,
    pub bl_subject: Option<String>,
    pub bl_body: Option<String>,
    pub signature_html: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Template {
    pub subject: String,
    pub body: String,
}

const DEFAULT_INVOICE_BODY: &str = "Bonjour,

Dans le cadre du rapprochement de nos bons de livraison et de vos factures, nous vous remercions de bien vouloir nous transmettre la facture au format PDF de la livraison suivante :

{details}

Vous en remerciant par avance.

Cordialement,";

const DEFAULT_BL_BODY: &str = "Bonjour,

Dans le cadre du rapprochement de nos bons de livraison et de vos factures, nous vous remercions de bien vouloir nous transmettre le bon de livraison au format Excel de la livraison suivante :

{details}

Vous en remerciant par avance.

Cordialement,";

const DEFAULT_EITHER_BODY: &str = "Bonjour,

Dans le cadre du rapprochement de nos bons de livraison et de vos factures, nous vous remercions de bien vouloir nous transmettre la facture au format PDF ou le bon de livraison au format Excel de la livraison suivante :

{details}

Vous en remerciant par avance.

Cordialement,";

/// Modèle par défaut de chaque demande
pub fn default_template(document: DocumentRequest) -> Template {
    let (subject, body) = match document {
        DocumentRequest::Invoice => ("Demande de facture (PDF) - {livraison} - {magasin}", DEFAULT_INVOICE_BODY),
        DocumentRequest::Bl => ("Demande de BL (Excel) - {livraison} - {magasin}", DEFAULT_BL_BODY),
        DocumentRequest::Either => (
            "Demande de facture (PDF) ou BL (Excel) - {livraison} - {magasin}",
            DEFAULT_EITHER_BODY,
        ),
    };
    Template {
        subject: subject.to_string(),
        body: body.to_string(),
    }
}

fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|text| !text.trim().is_empty())
}

/// Modèle utilisé : celui des paramètres, champ par champ, sinon celui par défaut
pub fn template_for(document: DocumentRequest, settings: Option<&MailContentSettings>) -> Template {
    let default = default_template(document);
    let (subject, body) = match (settings, document) {
        (Some(settings), DocumentRequest::Invoice) => (filled(&settings.invoice_subject), filled(&settings.invoice_body)),
        (Some(settings), DocumentRequest::Bl) => (filled(&settings.bl_subject), filled(&settings.bl_body)),
        _ => (None, None),
    };
    Template {
        subject: subject.map_or(default.subject, str::to_string),
        body: body.map_or(default.body, str::to_string),
    }
}

/// Variables proposées dans l'écran des paramètres : (nom, description)
pub const PLACEHOLDERS: &[(&str, &str)] = &[
    ("fournisseur", "Nom du fournisseur"),
    ("magasin", "Nom du magasin"),
    ("livraison", "« BL n° 123 du 10/10/2026 » ou « Livraison du 10/10/2026 »"),
    ("date_livraison", "Date de livraison (jj/mm/aaaa)"),
    ("numero_bl", "Numéro de BL"),
    ("montant_bl", "Montant du BL"),
    ("reference_facture", "Référence de facture"),
    ("details", "Récapitulatif de la livraison (liste), seul sur sa ligne"),
    ("utilisateur", "Nom de la personne qui envoie le mail"),
    ("adresse", "Adresse du magasin (signature)"),
    ("telephone", "Téléphone du magasin (signature)"),
    ("email", "Adresse d'envoi (signature)"),
];

/// Valeurs des variables pour une livraison
fn variables(delivery: &MailDelivery, store: &StoreSignature, user_name: &str) -> Vec<(&'static str, String)> {
    let date = formatted_date(delivery);
    let bl = delivery.bl_number.clone().filter(|bl| !bl.is_empty());
    let livraison = match (&bl, &date) {
        (Some(bl), Some(date)) => format!("BL n° {bl} du {date}"),
        (Some(bl), None) => format!("BL n° {bl}"),
        (None, Some(date)) => format!("Livraison du {date}"),
        (None, None) => "Livraison".to_string(),
    };
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    vec![
        ("fournisseur", text(&delivery.supplier_name)),
        ("magasin", text(&delivery.group_name).trim().to_string()),
        ("livraison", livraison),
        ("date_livraison", date.unwrap_or_default()),
        ("numero_bl", bl.unwrap_or_default()),
        (
            "montant_bl",
            delivery
                .bl_amount
                .map(|amount| format!("{} €", amount.round_dp(2)))
                .unwrap_or_default(),
        ),
        ("reference_facture", text(&delivery.invoice_reference)),
        ("utilisateur", user_name.to_string()),
        ("adresse", text(&store.address)),
        ("telephone", text(&store.phone)),
        ("email", text(&store.email)),
    ]
}

/// Remplace {nom} par sa valeur (les variables inconnues restent telles quelles)
fn fill(template: &str, vars: &[(&str, String)], escape: bool) -> String {
    let mut out = template.to_string();
    for (name, value) in vars {
        let value = if escape {
            escape_html(value).replace('\n', "<br>")
        } else {
            value.clone()
        };
        out = out.replace(&format!("{{{name}}}"), &value);
    }
    out
}

pub fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Objet sur une ligne, sans les segments « - » restés vides (variable sans valeur)
fn render_subject(template: &str, vars: &[(&str, String)]) -> String {
    let filled = fill(template, vars, false).replace(['\r', '\n'], " ");
    filled
        .split(" - ")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" - ")
}

fn render_text(body: &str, vars: &[(&str, String)], details: &[String]) -> String {
    let list = details.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n");
    fill(&body.replace("\r\n", "\n").replace("{details}", &list), vars, false)
}

/// Texte du modèle en HTML : paragraphes (ligne vide), retours à la ligne, liste {details}
fn render_html(body: &str, vars: &[(&str, String)], details: &[String]) -> String {
    let list = format!(
        "<ul style=\"margin:0 0 12px 0;\">{}</ul>",
        details
            .iter()
            .map(|line| format!("<li>{}</li>", escape_html(line)))
            .collect::<String>()
    );
    body.replace("\r\n", "\n")
        .split("\n\n")
        .filter(|paragraph| !paragraph.trim().is_empty())
        .map(|paragraph| {
            if paragraph.trim() == "{details}" {
                return list.clone();
            }
            let inline = details.iter().map(|line| escape_html(line)).collect::<Vec<_>>().join("<br>");
            let html = fill(&escape_html(paragraph.trim_matches('\n')), vars, true)
                .replace("{details}", &inline)
                .replace('\n', "<br>");
            format!("<p style=\"margin:0 0 12px 0;\">{html}</p>")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------- Signature ----------

/// Image jointe au mail et référencée par cid:
#[derive(Debug, Clone, PartialEq)]
pub struct InlineImage {
    pub cid: String,
    pub content_type: String,
    pub filename: String,
    pub content: Vec<u8>,
}

/// data:image/xxx;base64,… → (type, extension, contenu)
pub fn parse_image_data_uri(value: &str) -> Option<(String, String, Vec<u8>)> {
    let rest = value.trim().strip_prefix("data:image/")?;
    let (subtype, data) = rest.split_once(";base64,")?;
    let subtype_ok = !subtype.is_empty() && subtype.chars().all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c));
    if !subtype_ok || data.is_empty() || data.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    let extension = subtype.split('+').next().filter(|ext| !ext.is_empty()).unwrap_or("png");
    Some((
        format!("image/{subtype}"),
        extension.to_string(),
        crate::js::buffer_from_base64(data),
    ))
}

/// Nettoyage de la signature : mise en forme, liens et images ; ni script, ni
/// évènement, ni data URI ailleurs que dans une image
pub fn sanitize_signature(html: &str) -> String {
    let tags: HashSet<&str> = ["font"].into_iter().collect();
    ammonia::Builder::default()
        .add_tags(tags)
        .add_tag_attributes("font", &["color", "size", "face"])
        .add_tag_attributes("img", &["width", "height", "alt", "style"])
        .add_generic_attributes(&["style", "align"])
        .add_url_schemes(&["data"])
        .attribute_filter(|element, attribute, value| {
            if value.trim_start().to_ascii_lowercase().starts_with("data:")
                && !(element == "img" && attribute == "src" && value.trim_start().starts_with("data:image/"))
            {
                return None;
            }
            Some(value.into())
        })
        .clean(html)
        .to_string()
}

/// Images en data URI remplacées par cid:signature-N (src="…", forme rendue par ammonia)
fn extract_images(html: &str) -> (String, Vec<InlineImage>) {
    let mut out = String::with_capacity(html.len());
    let mut images = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("src=\"data:image/") {
        let value_start = start + "src=\"".len();
        let Some(length) = rest[value_start..].find('"') else {
            break;
        };
        let value = &rest[value_start..value_start + length];
        out.push_str(&rest[..value_start]);
        match parse_image_data_uri(value) {
            Some((content_type, extension, content)) => {
                let index = images.len() + 1;
                let cid = format!("signature-{index}@logiflow");
                out.push_str(&format!("cid:{cid}"));
                images.push(InlineImage {
                    cid,
                    content_type,
                    filename: format!("signature-{index}.{extension}"),
                    content,
                });
            }
            None => out.push_str(value),
        }
        rest = &rest[value_start + length..];
    }
    out.push_str(rest);
    (out, images)
}

/// Version texte d'un HTML de signature : retours à la ligne, sans balises
fn html_to_text(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end].trim().to_ascii_lowercase();
        let name = tag.trim_start_matches('/').split([' ', '/']).next().unwrap_or_default();
        if matches!(name, "br" | "p" | "div" | "tr" | "li") && (name == "br" || tag.starts_with('/')) {
            text.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    let text = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Signature du magasin quand aucune n'est réglée (nom, adresse, téléphone, adresse d'envoi, logo)
fn store_signature(store: &StoreSignature, logo: Option<&str>) -> (String, String, Vec<InlineImage>) {
    let name = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    let text = [
        name(&store.name),
        name(&store.address),
        name(&store.phone).map(|phone| format!("Tél. {phone}")),
        name(&store.email),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n");
    let lines: Vec<String> = [
        name(&store.name).map(|value| format!("<strong>{}</strong>", escape_html(&value))),
        name(&store.address).map(|value| escape_html(&value).replace('\n', "<br>")),
        name(&store.phone).map(|value| format!("Tél. {}", escape_html(&value))),
        name(&store.email).map(|value| {
            let value = escape_html(&value);
            format!("<a href=\"mailto:{value}\">{value}</a>")
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    let logo = logo.and_then(parse_image_data_uri).map(|(content_type, extension, content)| InlineImage {
        cid: "logo".to_string(),
        content_type,
        filename: format!("logo.{extension}"),
        content,
    });
    let logo_block = if logo.is_some() {
        "<p style=\"margin:0 0 8px 0;\"><img src=\"cid:logo\" alt=\"\" style=\"max-width:200px;height:auto;border:0;\"></p>"
    } else {
        ""
    };
    let html = if lines.is_empty() && logo.is_none() {
        String::new()
    } else {
        format!(
            "{logo_block}<p style=\"margin:0;color:#444;font-size:13px;line-height:1.5;\">{}</p>",
            lines.join("<br>")
        )
    };
    (html, text, logo.into_iter().collect())
}

// ---------- Mail complet ----------

#[derive(Debug, Clone)]
pub struct Composed {
    pub subject: String,
    pub html: String,
    pub text: String,
    pub images: Vec<InlineImage>,
    /// Pièces jointes (PDF d'une facture...)
    pub attachments: Vec<Attachment>,
}

/// Pièce jointe d'un mail
#[derive(Debug, Clone)]
pub struct Attachment {
    pub filename: String,
    pub content_type: String,
    pub content: Vec<u8>,
}

/// Ce qui sert à composer le mail
pub struct ComposeInput<'a> {
    pub delivery: &'a MailDelivery,
    pub settings: Option<&'a MailContentSettings>,
    pub store: &'a StoreSignature,
    /// Logo du magasin (data URI), pour la signature par défaut
    pub store_logo: Option<&'a str>,
    pub user_name: &'a str,
    /// false (aperçu) : images laissées en data URI, affichables dans le navigateur
    pub inline_images: bool,
}

pub fn compose(input: &ComposeInput) -> Composed {
    let ComposeInput {
        delivery,
        settings,
        store,
        store_logo,
        user_name,
        inline_images,
    } = *input;
    let template = template_for(delivery.document, settings);
    let vars = variables(delivery, store, user_name);
    let details = delivery_details(delivery);

    let (signature_html, signature_text, images) = signature(settings, store, store_logo, &vars, inline_images);

    let body_html = render_html(&template.body, &vars, &details);
    let html = format!(
        "<div style=\"font-family:Arial,Helvetica,sans-serif;font-size:14px;color:#222;line-height:1.5;\">\n{body_html}\n<div>{signature_html}</div>\n</div>"
    );
    let mut text = render_text(&template.body, &vars, &details);
    if !signature_text.is_empty() {
        text.push('\n');
        text.push_str(&signature_text);
    }
    Composed {
        subject: render_subject(&template.subject, &vars),
        html,
        text,
        images,
        attachments: Vec::new(),
    }
}

/// Variables de la signature hors livraison (autres mails que ceux des fournisseurs)
pub fn store_variables(store: &StoreSignature, user_name: &str) -> Vec<(&'static str, String)> {
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    vec![
        ("magasin", text(&store.name).trim().to_string()),
        ("utilisateur", user_name.to_string()),
        ("adresse", text(&store.address)),
        ("telephone", text(&store.phone)),
        ("email", text(&store.email)),
    ]
}

/// Signature du mail : celle des paramètres si elle est réglée, sinon celle du
/// magasin. Rend (HTML, texte, images jointes) ; inline_images = false (aperçu) :
/// images laissées en data URI
pub fn signature(
    settings: Option<&MailContentSettings>,
    store: &StoreSignature,
    store_logo: Option<&str>,
    vars: &[(&str, String)],
    inline_images: bool,
) -> (String, String, Vec<InlineImage>) {
    let custom_signature = settings.and_then(|settings| filled(&settings.signature_html));
    match custom_signature {
        Some(signature) => {
            let html = fill(&sanitize_signature(signature), vars, true);
            let text = html_to_text(&html);
            if inline_images {
                let (html, images) = extract_images(&html);
                (html, text, images)
            } else {
                (html, text, Vec::new())
            }
        }
        None => {
            let (html, text, logo) = store_signature(store, store_logo);
            match (inline_images, logo.first()) {
                (false, Some(_)) => (
                    html.replace("cid:logo", store_logo.unwrap_or_default().trim()),
                    text,
                    Vec::new(),
                ),
                _ => (html, text, logo),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn delivery(document: DocumentRequest) -> MailDelivery {
        MailDelivery {
            bl_number: Some("BL-1002".into()),
            bl_amount: Some(Decimal::from_str("310.00").unwrap()),
            invoice_reference: None,
            scheduled_date: NaiveDate::from_ymd_opt(2026, 10, 10),
            delivered_date: None,
            supplier_name: Some("Bonduelle".into()),
            group_name: Some("Magasin Nancy".into()),
            document,
        }
    }

    fn store() -> StoreSignature {
        StoreSignature {
            name: Some("Magasin Nancy".into()),
            address: Some("12 rue des Dominicains".into()),
            phone: Some("03 83 00 00 01".into()),
            email: Some("nancy@banc.test".into()),
        }
    }

    fn input<'a>(delivery: &'a MailDelivery, settings: Option<&'a MailContentSettings>, store: &'a StoreSignature) -> ComposeInput<'a> {
        ComposeInput {
            delivery,
            settings,
            store,
            store_logo: None,
            user_name: "Michael",
            inline_images: true,
        }
    }

    #[test]
    fn modeles_par_defaut() {
        let store = store();
        let invoice = delivery(DocumentRequest::Invoice);
        let mail = compose(&input(&invoice, None, &store));
        assert_eq!(mail.subject, "Demande de facture (PDF) - BL n° BL-1002 du 10/10/2026 - Magasin Nancy");
        assert!(mail.text.contains("la facture au format PDF de la livraison suivante :\n\n- Fournisseur : Bonduelle"));
        assert!(mail.text.ends_with("Cordialement,\nMagasin Nancy\n12 rue des Dominicains\nTél. 03 83 00 00 01\nnancy@banc.test"));
        assert!(mail.html.contains("<ul style=\"margin:0 0 12px 0;\"><li>Fournisseur : Bonduelle</li>"));
        assert!(!mail.text.contains("Excel"));

        let bl = delivery(DocumentRequest::Bl);
        let mail = compose(&input(&bl, None, &store));
        assert!(mail.subject.starts_with("Demande de BL (Excel) - BL n° BL-1002"));
        assert!(mail.text.contains("le bon de livraison au format Excel"));
        assert!(!mail.text.contains("PDF"));
    }

    #[test]
    fn modele_personnalise_et_variables() {
        let store = store();
        let settings = MailContentSettings {
            invoice_subject: Some("Facture {numero_bl} - {reference_facture} - {fournisseur}".into()),
            invoice_body: Some("Bonjour {fournisseur} <3,\nMerci.\n\n{details}".into()),
            ..Default::default()
        };
        let invoice = delivery(DocumentRequest::Invoice);
        let mail = compose(&input(&invoice, Some(&settings), &store));
        // segment vide (pas de référence de facture) retiré
        assert_eq!(mail.subject, "Facture BL-1002 - Bonduelle");
        assert!(mail.html.contains("<p style=\"margin:0 0 12px 0;\">Bonjour Bonduelle &lt;3,<br>Merci.</p>"));
        // le modèle BL non réglé garde le texte par défaut
        let bl = delivery(DocumentRequest::Bl);
        assert!(compose(&input(&bl, Some(&settings), &store)).subject.starts_with("Demande de BL (Excel)"));
    }

    #[test]
    fn signature_avec_image_et_nettoyage() {
        let store = store();
        let settings = MailContentSettings {
            signature_html: Some(
                "<p onclick=\"x()\"><b>{utilisateur}</b> - {magasin}<script>alert(1)</script></p><img src=\"data:image/png;base64,iVBORw0K\" width=\"120\"><a href=\"data:text/html;base64,AAA\">x</a>"
                    .into(),
            ),
            ..Default::default()
        };
        let invoice = delivery(DocumentRequest::Invoice);
        let mail = compose(&input(&invoice, Some(&settings), &store));
        assert!(!mail.html.contains("script") && !mail.html.contains("onclick") && !mail.html.contains("data:text"));
        assert!(mail.html.contains("<b>Michael</b> - Magasin Nancy"));
        assert!(mail.html.contains("src=\"cid:signature-1@logiflow\""));
        assert_eq!(mail.images.len(), 1);
        assert_eq!(mail.images[0].content_type, "image/png");
        assert!(mail.text.ends_with("Cordialement,\nMichael - Magasin Nancy\nx"));

        // aperçu : l'image reste en data URI
        let preview = compose(&ComposeInput { inline_images: false, ..input(&invoice, Some(&settings), &store) });
        assert!(preview.html.contains("src=\"data:image/png;base64,iVBORw0K\""));
        assert!(preview.images.is_empty());
    }

    #[test]
    fn logo_du_magasin_sans_signature_reglee() {
        let store = store();
        let invoice = delivery(DocumentRequest::Invoice);
        let mail = compose(&ComposeInput {
            store_logo: Some("data:image/svg+xml;base64,PHN2Zz4="),
            ..input(&invoice, None, &store)
        });
        assert_eq!(mail.images.len(), 1);
        assert_eq!(mail.images[0].cid, "logo");
        assert_eq!(mail.images[0].filename, "logo.svg");
        assert_eq!(mail.images[0].content, b"<svg>");
        assert!(mail.html.contains("src=\"cid:logo\""));
    }
}
