// Lecture d'une facture (PDF) par un modèle de vision, à la place des workflows
// N8N « Webhook Frouard / Houdemont - V3 Vision AI » :
// - appel OpenRouter (API chat/completions), le PDF joint en base64 et lu par le
//   greffon file-parser (OCR Mistral), avec le prompt des workflows ;
// - réponse nettoyée comme le faisaient les nœuds « Parser Réponse JSON » et
//   « Format Dates & Montants » : référence sans chiffre refusée, n° de BL repris
//   de la livraison s'il n'est pas lu, dates en AAAA-MM-JJ, montants en nombres ;
// - en plus : contrôle HT + TVA = TTC (à 2 centimes près), signalé sans bloquer.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{Value, json};

pub const DEFAULT_MODEL: &str = "google/gemini-3.5-flash-lite";
pub const DEFAULT_OCR_ENGINE: &str = "mistral-ocr";
pub const OPENROUTER_URL: &str = "https://openrouter.ai/api/v1/chat/completions";

/// Adresse de l'API (OPENROUTER_URL dans l'environnement pour les tests)
fn api_url() -> String {
    std::env::var("OPENROUTER_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| OPENROUTER_URL.to_string())
}

/// Délai maximal d'une lecture (OCR + modèle)
const TIMEOUT: Duration = Duration::from_secs(120);

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .build()
        .expect("client HTTP OpenRouter")
});

/// Prompt des workflows N8N ; {filename} est remplacé par le nom du fichier
const PROMPT: &str = "Tu es un expert en extraction de données de factures et de bons de livraison français.

Analyse ce document et renvoie UNIQUEMENT un objet JSON strict, sans markdown, sans balises de code, sans aucun texte avant ou après :

{
  \"reference\": \"numéro du document, chiffres et/ou lettres\",
  \"date_facture\": \"YYYY-MM-DD\",
  \"montant_ht\": 0.00,
  \"montant_tva\": 0.00,
  \"montant_ttc\": 0.00,
  \"date_echeance\": \"YYYY-MM-DD ou null\",
  \"numero_bon_livraison\": \"chaîne ou null\"
}

=== RÉFÉRENCE DU DOCUMENT ===
- C'est l'identifiant unique du document, généralement en haut de page, près du mot Facture, ou dans le tableau d'en-tête.
- Libellés possibles : Facture n°, N° facture, Fact., No pièce, Référence, Document n°, Invoice #, Inv., Numéro.
- Le format varie selon le fournisseur : purement numérique (26474315), alphanumérique (JJASA26FAC0053482), ou avec préfixe et tirets (FA-2026-0412). Accepte TOUS ces formats.
- Renvoie le numéro seul, jamais le libellé qui le précède.
- Ne le confonds pas avec le numéro de client, de commande, de TVA, de compte, ni avec une date.
- Le nom du fichier peut aussi contenir la référence : {filename}

=== BON DE LIVRAISON ===
- Cherche Bon de livraison n°, BL n°, N° BL, Livraison n°, Delivery note, DN, Ref. livraison, dans l'en-tête ou dans le tableau des articles.
- Le numéro est souvent suivi d'une date : ne garde que le numéro.

=== RÈGLES GÉNÉRALES ===
- Convertis les dates DD/MM/YYYY en YYYY-MM-DD.
- Convertis les montants français (1 234,56) en décimal à point (1234.56).
- Pour l'échéance, tiens compte des mentions du type VIREMENT A 60 JOURS ou Échéance le.
- S'il s'agit d'un avoir, garde les montants positifs.
- Une valeur introuvable vaut null. Ne devine jamais et n'invente aucun numéro.

Réponds uniquement avec le JSON.";

/// Réglages de l'appel
#[derive(Debug, Clone)]
pub struct ModelSettings {
    pub api_key: String,
    pub model: String,
    pub ocr_engine: String,
}

/// Données lues sur la facture, nettoyées
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvoiceFields {
    pub reference: Option<String>,
    /// AAAA-MM-JJ
    pub invoice_date: Option<String>,
    /// AAAA-MM-JJ
    pub due_date: Option<String>,
    pub amount_ht: Option<f64>,
    pub amount_tva: Option<f64>,
    pub amount_ttc: Option<f64>,
    pub bl_number: Option<String>,
}

/// Résultat d'une lecture
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Extraction {
    pub fields: InvoiceFields,
    /// Le n° de BL vient de la livraison (pas lu sur la facture)
    pub bl_from_delivery: bool,
    /// Référence suggérée d'après le nom du fichier (pour aider à corriger)
    pub reference_suggestion: Option<String>,
    pub warnings: Vec<String>,
    pub model: String,
    pub duration_ms: u64,
    /// Réponse brute du modèle (journal, débogage)
    #[serde(skip)]
    pub raw: String,
}

// ---------- Nettoyage (nœuds « Parser Réponse JSON » et « Format Dates & Montants ») ----------

/// Retire les balises ```json du texte
fn strip_fences(content: &str) -> String {
    content
        .replace("```json\n", "")
        .replace("```json", "")
        .replace("```\n", "")
        .replace("```", "")
        .trim()
        .to_string()
}

/// Texte d'une valeur : null, vide ou « null » → None
fn text_of(value: Option<&Value>) -> Option<String> {
    let text = match value? {
        Value::Null => return None,
        Value::String(text) => text.trim().to_string(),
        other => other.to_string(),
    };
    if text.is_empty() || text.eq_ignore_ascii_case("null") {
        None
    } else {
        Some(text)
    }
}

/// Référence refusée si c'est un mot (« Facture », « N° »...) ou si elle n'a aucun chiffre
pub fn clean_reference(value: Option<&Value>) -> Option<String> {
    const INVALID: [&str; 11] = [
        "facture",
        "invoice",
        "ref",
        "reference",
        "référence",
        "numero",
        "numéro",
        "n°",
        "no",
        "null",
        "none",
    ];
    let reference = text_of(value)?;
    let lower = reference.to_lowercase();
    if INVALID.contains(&lower.as_str()) || !reference.chars().any(|c| c.is_ascii_digit()) {
        None
    } else {
        Some(reference)
    }
}

/// Date en AAAA-MM-JJ : JJ/MM/AAAA, AAAA-MM-JJ ou AAAA-MM-JJTHH:MM...
pub fn clean_date(value: Option<&Value>) -> Option<String> {
    let text = text_of(value)?;
    if let Ok(date) = NaiveDate::parse_from_str(&text, "%d/%m/%Y") {
        return Some(date.format("%Y-%m-%d").to_string());
    }
    let head: String = text.chars().take(10).collect();
    NaiveDate::parse_from_str(&head, "%Y-%m-%d")
        .ok()
        .map(|date| date.format("%Y-%m-%d").to_string())
}

/// Montant en nombre : 1234.56, "1 234,56", "1234,56 €"
pub fn clean_amount(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let cleaned: String = text
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '€' && *c != '\u{a0}' && *c != '\u{202f}')
                .collect::<String>()
                .replace(',', ".");
            if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("null") {
                return None;
            }
            cleaned.parse::<f64>().ok().filter(|amount| amount.is_finite())
        }
        _ => None,
    }
}

/// Référence suggérée d'après le nom du fichier : 5 à 40 caractères simples,
/// dont au moins 4 chiffres à la suite
pub fn reference_from_filename(filename: &str) -> Option<String> {
    let stem = match filename.rfind('.') {
        Some(dot) if dot > 0 => &filename[..dot],
        _ => filename,
    };
    let simple = stem
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    let length = stem.chars().count();
    let mut run = 0;
    let mut has_digits = false;
    for c in stem.chars() {
        run = if c.is_ascii_digit() { run + 1 } else { 0 };
        has_digits |= run >= 4;
    }
    (simple && (5..=40).contains(&length) && has_digits).then(|| stem.to_string())
}

/// Écarts à signaler (sans bloquer)
pub fn warnings_for(fields: &InvoiceFields) -> Vec<String> {
    let mut warnings = Vec::new();
    if fields.reference.is_none() {
        warnings.push("Le numéro de facture n'a pas pu être lu : saisissez-le.".to_string());
    }
    match (fields.amount_ht, fields.amount_tva, fields.amount_ttc) {
        (Some(ht), Some(tva), Some(ttc)) if ((ht + tva) - ttc).abs() > 0.02 => warnings.push(format!(
            "Les montants ne sont pas cohérents : HT {ht:.2} + TVA {tva:.2} = {:.2}, TTC lu {ttc:.2}.",
            ht + tva
        )),
        (_, _, None) => warnings.push("Le montant TTC n'a pas pu être lu.".to_string()),
        _ => {}
    }
    if fields.invoice_date.is_none() {
        warnings.push("La date de facture n'a pas pu être lue.".to_string());
    }
    warnings
}

/// Contenu renvoyé par le modèle → champs nettoyés ; Err si ce n'est pas du JSON
pub fn parse_content(content: &str, delivery_bl: Option<&str>) -> Result<(InvoiceFields, bool), String> {
    let cleaned = strip_fences(content);
    let parsed: Value = serde_json::from_str(&cleaned)
        .map_err(|_| "Réponse du modèle illisible (pas un JSON)".to_string())?;
    if !parsed.is_object() {
        return Err("Réponse du modèle illisible (pas un objet JSON)".to_string());
    }
    let read_bl = text_of(parsed.get("numero_bon_livraison"));
    let fallback_bl = delivery_bl
        .map(str::trim)
        .filter(|bl| !bl.is_empty())
        .map(str::to_string);
    let bl_from_delivery = read_bl.is_none() && fallback_bl.is_some();
    let fields = InvoiceFields {
        reference: clean_reference(parsed.get("reference")),
        invoice_date: clean_date(parsed.get("date_facture")),
        due_date: clean_date(parsed.get("date_echeance")),
        amount_ht: clean_amount(parsed.get("montant_ht")),
        amount_tva: clean_amount(parsed.get("montant_tva")),
        amount_ttc: clean_amount(parsed.get("montant_ttc")),
        bl_number: read_bl.or(fallback_bl),
    };
    Ok((fields, bl_from_delivery))
}

// ---------- Appel du modèle ----------

/// Corps de la requête OpenRouter (celui des workflows N8N)
pub fn request_body(settings: &ModelSettings, filename: &str, pdf: &[u8]) -> Value {
    let encoded = base64::engine::general_purpose::STANDARD.encode(pdf);
    let name = if filename.trim().is_empty() {
        "facture.pdf"
    } else {
        filename
    };
    json!({
        "model": settings.model,
        "plugins": [{ "id": "file-parser", "pdf": { "engine": settings.ocr_engine } }],
        "messages": [{
            "role": "user",
            "content": [
                { "type": "file", "file": { "filename": name, "file_data": format!("data:application/pdf;base64,{encoded}") } },
                { "type": "text", "text": PROMPT.replace("{filename}", name) },
            ],
        }],
        "max_tokens": 1200,
        "temperature": 0,
    })
}

/// Message d'erreur d'une réponse OpenRouter : { error: { message } }
fn api_error(status: reqwest::StatusCode, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(200).collect());
    match status.as_u16() {
        401 => "Clé OpenRouter refusée : vérifiez-la dans Paramètres > Lecture des factures.".to_string(),
        402 => "Crédit OpenRouter épuisé.".to_string(),
        _ => format!("OpenRouter a répondu {} : {detail}", status.as_u16()),
    }
}

/// Lit une facture PDF. `delivery_bl` : n° de BL de la livraison, repris s'il n'est pas lu.
pub async fn extract(
    settings: &ModelSettings,
    filename: &str,
    pdf: &[u8],
    delivery_bl: Option<&str>,
) -> Result<Extraction, String> {
    if settings.api_key.trim().is_empty() {
        return Err(
            "Clé OpenRouter manquante : renseignez-la dans Paramètres > Lecture des factures.".to_string(),
        );
    }
    if !pdf.starts_with(b"%PDF") {
        return Err("Le fichier n'est pas un PDF.".to_string());
    }
    let started = Instant::now();
    let response = CLIENT
        .post(api_url())
        .bearer_auth(settings.api_key.trim())
        .header("X-Title", "LogiFlow")
        .json(&request_body(settings, filename, pdf))
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                "La lecture de la facture a pris trop de temps (plus de 2 minutes).".to_string()
            } else {
                tracing::warn!(%error, "appel OpenRouter");
                "OpenRouter injoignable.".to_string()
            }
        })?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|_| "Réponse d'OpenRouter illisible.".to_string())?;
    if !status.is_success() {
        return Err(api_error(status, &body));
    }
    let payload: Value =
        serde_json::from_str(&body).map_err(|_| "Réponse d'OpenRouter illisible.".to_string())?;
    if let Some(message) = payload.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("OpenRouter : {message}"));
    }
    let content = payload
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let (fields, bl_from_delivery) = parse_content(&content, delivery_bl)?;
    let warnings = warnings_for(&fields);
    Ok(Extraction {
        reference_suggestion: if fields.reference.is_none() {
            reference_from_filename(filename)
        } else {
            None
        },
        fields,
        bl_from_delivery,
        warnings,
        model: payload
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(&settings.model)
            .to_string(),
        duration_ms: started.elapsed().as_millis() as u64,
        raw: content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_comme_le_workflow() {
        assert_eq!(
            clean_reference(Some(&json!("FA-2026-0412"))),
            Some("FA-2026-0412".into())
        );
        assert_eq!(clean_reference(Some(&json!(26474315))), Some("26474315".into()));
        assert_eq!(clean_reference(Some(&json!("Facture"))), None);
        assert_eq!(clean_reference(Some(&json!("ABC"))), None);
        assert_eq!(clean_reference(Some(&json!("null"))), None);
        assert_eq!(clean_reference(Some(&Value::Null)), None);
        assert_eq!(clean_reference(None), None);
    }

    #[test]
    fn dates_et_montants() {
        assert_eq!(clean_date(Some(&json!("31/12/2026"))), Some("2026-12-31".into()));
        assert_eq!(clean_date(Some(&json!("2026-01-05"))), Some("2026-01-05".into()));
        assert_eq!(
            clean_date(Some(&json!("2026-01-05T00:00:00Z"))),
            Some("2026-01-05".into())
        );
        assert_eq!(clean_date(Some(&json!("bientôt"))), None);
        assert_eq!(clean_amount(Some(&json!(12.5))), Some(12.5));
        assert_eq!(clean_amount(Some(&json!("1 234,56"))), Some(1234.56));
        assert_eq!(clean_amount(Some(&json!("99,90 €"))), Some(99.9));
        assert_eq!(clean_amount(Some(&json!("null"))), None);
    }

    #[test]
    fn reponse_avec_balises_et_bl_de_repli() {
        let content = "```json\n{\"reference\":\"F123\",\"date_facture\":\"02/12/2026\",\"montant_ht\":\"100,00\",\"montant_tva\":20,\"montant_ttc\":120,\"date_echeance\":null,\"numero_bon_livraison\":null}\n```";
        let (fields, from_delivery) = parse_content(content, Some("BL77")).unwrap();
        assert_eq!(fields.reference.as_deref(), Some("F123"));
        assert_eq!(fields.invoice_date.as_deref(), Some("2026-12-02"));
        assert_eq!(fields.amount_ht, Some(100.0));
        assert_eq!(fields.bl_number.as_deref(), Some("BL77"));
        assert!(from_delivery);
        assert!(warnings_for(&fields).is_empty());
        assert!(parse_content("pas du json", None).is_err());
    }

    #[test]
    fn montants_incoherents_signales() {
        let fields = InvoiceFields {
            reference: Some("1234".into()),
            invoice_date: Some("2026-12-01".into()),
            amount_ht: Some(100.0),
            amount_tva: Some(20.0),
            amount_ttc: Some(130.0),
            ..Default::default()
        };
        assert_eq!(warnings_for(&fields).len(), 1);
    }

    #[test]
    fn reference_depuis_le_nom_de_fichier() {
        assert_eq!(
            reference_from_filename("FA2026-0412.pdf"),
            Some("FA2026-0412".into())
        );
        assert_eq!(reference_from_filename("scan facture.pdf"), None);
        assert_eq!(reference_from_filename("abc12.pdf"), None);
    }

    #[test]
    fn corps_de_la_requete() {
        let settings = ModelSettings {
            api_key: "k".into(),
            model: DEFAULT_MODEL.into(),
            ocr_engine: DEFAULT_OCR_ENGINE.into(),
        };
        let body = request_body(&settings, "f.pdf", b"%PDF");
        assert_eq!(body["plugins"][0]["pdf"]["engine"], "mistral-ocr");
        assert_eq!(
            body["messages"][0]["content"][0]["file"]["file_data"],
            "data:application/pdf;base64,JVBERg=="
        );
        assert!(
            body["messages"][0]["content"][1]["text"]
                .as_str()
                .unwrap()
                .contains("f.pdf")
        );
    }
}
