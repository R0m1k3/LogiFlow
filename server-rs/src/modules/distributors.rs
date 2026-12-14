// Distributeur (Pokémon, KS Distribution) : un par magasin. Après chaque réassort,
// on saisit le nombre d'unités de chaque casier et la réserve restante par étage,
// puis LogiFlow envoie l'inventaire au gestionnaire de la machine avec le compte
// d'envoi déjà configuré (fiche magasin, sinon Paramètres > Mails fournisseurs).
//
// GET    /api/distributors                         machines des magasins de l'utilisateur
// GET    /api/distributors/ks-template             casiers du guide KS Distribution
// POST   /api/distributors                         création (admin)
// PUT    /api/distributors/{id}                    modification (admin)
// DELETE /api/distributors/{id}                    suppression, historique compris (admin)
// GET    /api/distributors/{id}/inventories        historique (30 derniers)
// POST   /api/distributors/{id}/inventories/preview aperçu du mail
// POST   /api/distributors/{id}/inventories        enregistrement puis envoi
// POST   /api/distributor-inventories/{id}/resend  nouvel essai d'un envoi en échec

use std::collections::{BTreeMap, HashSet};

use axum::extract::{Path, State};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use sqlx::types::Json as SqlJson;

use crate::AppState;
use crate::auth::CurrentUser;
use crate::db;
use crate::error::{ApiResult, AppError, OrInternal};
use crate::request::{JsonBody, int_id};
use crate::schema::GroupsRow;
use crate::services::mail::{self, StoreSignature};
use crate::services::mail_templates::{self, Composed, escape_html};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/distributors", get(list).post(create))
        .route("/api/distributors/ks-template", get(ks_template))
        .route("/api/distributors/{id}", put(update).delete(remove))
        .route("/api/distributors/{id}/inventories", get(history).post(send_inventory))
        .route("/api/distributors/{id}/inventories/preview", post(preview))
        .route("/api/distributor-inventories/{id}/resend", post(resend))
}

/// Destinataire par défaut (guide du réassort KS Distribution)
pub const KS_RECIPIENT: &str = "stock@ks-distribution.fr";
const KINDS: &[&str] = &["box", "mystery", "premium", "card", "other"];
const NOTE_MAX: usize = 2000;
const HISTORY_LIMIT: i64 = 30;

// ---------- Données ----------

/// Casier de la machine (spirale)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub code: String,
    pub shelf: i32,
    pub product: String,
    pub kind: String,
    pub capacity: i32,
}

/// Casier tel qu'inventorié (copie figée du casier + unités)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub code: String,
    pub shelf: i32,
    pub product: String,
    pub kind: String,
    pub capacity: i32,
    pub units: i32,
}

/// Réserve restante d'un étage
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShelfStock {
    pub shelf: i32,
    pub stock: i32,
}

/// Casiers du guide « réassort » de KS Distribution (page 3)
pub fn ks_slots() -> Vec<Slot> {
    let mut slots = Vec::new();
    for shelf in 1..=7 {
        for column in 1..=3 {
            let code = format!("{shelf}0{column}");
            let (product, kind, capacity) = match code.as_str() {
                "101" | "102" | "103" => ("Boîte cadeaux", "box", 6),
                "403" | "501" | "502" | "503" | "601" | "602" | "603" => ("Booster Premium noir", "premium", 30),
                "701" | "702" | "703" => ("Carte à l'unité", "card", 25),
                _ => ("Booster Mystère rouge", "mystery", 30),
            };
            slots.push(Slot {
                code,
                shelf,
                product: product.to_string(),
                kind: kind.to_string(),
                capacity,
            });
        }
    }
    slots
}

#[derive(Debug, Clone, FromRow)]
struct MachineRow {
    id: i32,
    group_id: i32,
    group_name: Option<String>,
    name: String,
    recipient_email: String,
    cc_email: Option<String>,
    slots: SqlJson<Vec<Slot>>,
    updated_at: Option<NaiveDateTime>,
}

impl MachineRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "groupId": self.group_id,
            "groupName": self.group_name,
            "name": self.name,
            "recipientEmail": self.recipient_email,
            "ccEmail": self.cc_email,
            "slots": self.slots.0,
            "updatedAt": self.updated_at.map(|date| crate::js::iso(&date.and_utc())),
        })
    }
}

const MACHINE_SELECT: &str = "SELECT m.id, m.group_id, g.name AS group_name, m.name, m.recipient_email,
        m.cc_email, m.slots, m.updated_at
   FROM distributor_machines m LEFT JOIN groups g ON g.id = m.group_id";

#[derive(Debug, Clone, FromRow)]
struct InventoryRow {
    id: i32,
    machine_id: i32,
    group_id: i32,
    lines: SqlJson<Vec<Line>>,
    shelf_stock: SqlJson<Vec<ShelfStock>>,
    note: Option<String>,
    sent_to: Option<String>,
    cc: Option<String>,
    subject: Option<String>,
    status: String,
    error_message: Option<String>,
    created_by: Option<String>,
    created_by_name: Option<String>,
    created_at: Option<NaiveDateTime>,
    sent_at: Option<NaiveDateTime>,
}

impl InventoryRow {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "machineId": self.machine_id,
            "groupId": self.group_id,
            "lines": self.lines.0,
            "shelfStock": self.shelf_stock.0,
            "note": self.note,
            "sentTo": self.sent_to,
            "cc": self.cc,
            "subject": self.subject,
            "status": self.status,
            "errorMessage": self.error_message,
            "createdBy": self.created_by,
            "createdByName": self.created_by_name,
            "createdAt": self.created_at.map(|date| crate::js::iso(&date.and_utc())),
            "sentAt": self.sent_at.map(|date| crate::js::iso(&date.and_utc())),
        })
    }
}

const INVENTORY_COLUMNS: &str = "id, machine_id, group_id, lines, shelf_stock, note, sent_to, cc, subject,
        status, error_message, created_by, created_by_name, created_at, sent_at";

// ---------- Droits ----------

fn admin_only(user: &CurrentUser) -> Result<(), AppError> {
    if user.is_admin() {
        Ok(())
    } else {
        Err(AppError::forbidden("Réservé aux administrateurs"))
    }
}

fn can_send(user: &CurrentUser) -> Result<(), AppError> {
    if crate::access::has_permission(user.role(), "distributor", "create") {
        Ok(())
    } else {
        Err(AppError::forbidden("Insufficient permissions"))
    }
}

/// Machine visible : admin, ou magasin de l'utilisateur
fn check_group(user: &CurrentUser, group_id: i32) -> Result<(), AppError> {
    if user.is_admin() || user.group_ids().contains(&group_id) {
        Ok(())
    } else {
        Err(AppError::forbidden("Ce distributeur n'appartient pas à vos magasins"))
    }
}

async fn load_machine(state: &AppState, id: i32) -> Result<MachineRow, AppError> {
    sqlx::query_as::<_, MachineRow>(&format!("{MACHINE_SELECT} WHERE m.id = $1"))
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .or_500("Lecture du distributeur impossible")?
        .ok_or_else(|| AppError::not_found("Distributeur introuvable"))
}

// ---------- Validation ----------

fn is_email(value: &str) -> bool {
    let value = value.trim();
    match value.split_once('@') {
        Some((local, domain)) => {
            !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !value.contains(char::is_whitespace)
        }
        None => false,
    }
}

/// Adresses séparées par des virgules ; vide → None
fn email_list(value: Option<&str>, label: &str) -> Result<Option<String>, String> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let addresses: Vec<&str> = value.split([',', ';']).map(str::trim).filter(|part| !part.is_empty()).collect();
    if let Some(bad) = addresses.iter().find(|address| !is_email(address)) {
        return Err(format!("{label} : adresse invalide « {bad} »"));
    }
    Ok(Some(addresses.join(", ")))
}

/// Réglages d'une machine lus dans le corps de la requête
#[derive(Debug, Clone, PartialEq)]
pub struct MachineInput {
    pub name: String,
    pub recipient_email: String,
    pub cc_email: Option<String>,
    pub slots: Vec<Slot>,
}

fn int_of(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64().or_else(|| number.as_f64().filter(|n| n.fract() == 0.0).map(|n| n as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub fn parse_machine(body: &Value) -> Result<MachineInput, String> {
    let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
    let name = text("name");
    if name.is_empty() {
        return Err("Donnez un nom au distributeur".into());
    }
    let recipient_email = email_list(Some(&text("recipientEmail")), "Destinataire")?
        .ok_or_else(|| "Renseignez l'adresse du destinataire".to_string())?;
    let cc_email = email_list(body.get("ccEmail").and_then(Value::as_str), "Copie")?;
    let raw = body
        .get("slots")
        .and_then(Value::as_array)
        .filter(|slots| !slots.is_empty())
        .ok_or_else(|| "Ajoutez au moins un casier".to_string())?;
    let mut codes = HashSet::new();
    let mut slots = Vec::with_capacity(raw.len());
    for slot in raw {
        let field = |key: &str| slot.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        let code = field("code");
        if code.is_empty() || code.len() > 10 {
            return Err("Chaque casier doit avoir un numéro (10 caractères au plus)".into());
        }
        if !codes.insert(code.clone()) {
            return Err(format!("Casier {code} en double"));
        }
        let shelf = int_of(slot.get("shelf"))
            .filter(|shelf| (1..=20).contains(shelf))
            .ok_or_else(|| format!("Casier {code} : étage invalide (1 à 20)"))? as i32;
        let capacity = int_of(slot.get("capacity"))
            .filter(|capacity| (1..=999).contains(capacity))
            .ok_or_else(|| format!("Casier {code} : capacité invalide (1 à 999)"))? as i32;
        let product = field("product");
        if product.is_empty() {
            return Err(format!("Casier {code} : indiquez le produit"));
        }
        let kind = field("kind");
        let kind = if KINDS.contains(&kind.as_str()) { kind } else { "other".to_string() };
        slots.push(Slot {
            code,
            shelf,
            product,
            kind,
            capacity,
        });
    }
    slots.sort_by(|a, b| a.shelf.cmp(&b.shelf).then_with(|| natural(&a.code).cmp(&natural(&b.code))));
    Ok(MachineInput {
        name,
        recipient_email,
        cc_email,
        slots,
    })
}

/// Tri des numéros de casier : numérique quand c'est possible
fn natural(code: &str) -> (u64, String) {
    (code.parse().unwrap_or(u64::MAX), code.to_string())
}

/// Inventaire saisi
#[derive(Debug, Clone, PartialEq)]
pub struct InventoryInput {
    pub lines: Vec<Line>,
    pub shelf_stock: Vec<ShelfStock>,
    pub note: Option<String>,
}

/// Contrôle de la saisie par rapport aux casiers de la machine : chaque casier
/// renseigné, 0 ≤ unités ≤ capacité, réserve ≥ 0 (étage absent : 0)
pub fn parse_inventory(slots: &[Slot], body: &Value) -> Result<InventoryInput, String> {
    let mut units: BTreeMap<String, i64> = BTreeMap::new();
    for line in body.get("lines").and_then(Value::as_array).into_iter().flatten() {
        let code = line.get("code").and_then(Value::as_str).map(str::trim).unwrap_or_default();
        if !slots.iter().any(|slot| slot.code == code) {
            return Err(format!("Casier inconnu : {code}"));
        }
        let value = int_of(line.get("units")).ok_or_else(|| format!("Casier {code} : nombre d'unités invalide"))?;
        units.insert(code.to_string(), value);
    }
    let mut lines = Vec::with_capacity(slots.len());
    for slot in slots {
        let value = *units
            .get(&slot.code)
            .ok_or_else(|| format!("Casier {} non renseigné", slot.code))?;
        if value < 0 || value > i64::from(slot.capacity) {
            return Err(format!(
                "Casier {} : {value} unités pour une capacité de {}",
                slot.code, slot.capacity
            ));
        }
        lines.push(Line {
            code: slot.code.clone(),
            shelf: slot.shelf,
            product: slot.product.clone(),
            kind: slot.kind.clone(),
            capacity: slot.capacity,
            units: value as i32,
        });
    }

    let shelves: Vec<i32> = shelves_of(slots);
    let mut stock: BTreeMap<i32, i64> = BTreeMap::new();
    for entry in body.get("shelfStock").and_then(Value::as_array).into_iter().flatten() {
        let shelf = int_of(entry.get("shelf")).unwrap_or(-1) as i32;
        if !shelves.contains(&shelf) {
            return Err(format!("Étage inconnu : {shelf}"));
        }
        let value = match entry.get("stock") {
            None | Some(Value::Null) => 0,
            Some(Value::String(text)) if text.trim().is_empty() => 0,
            value => int_of(value).ok_or_else(|| format!("Étage {shelf} : stock invalide"))?,
        };
        if !(0..=9999).contains(&value) {
            return Err(format!("Étage {shelf} : stock invalide ({value})"));
        }
        stock.insert(shelf, value);
    }
    let shelf_stock = shelves
        .iter()
        .map(|shelf| ShelfStock {
            shelf: *shelf,
            stock: stock.get(shelf).copied().unwrap_or(0) as i32,
        })
        .collect();

    let note = body
        .get("note")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_string);
    if note.as_ref().is_some_and(|note| note.chars().count() > NOTE_MAX) {
        return Err(format!("Remarque trop longue ({NOTE_MAX} caractères au plus)"));
    }
    Ok(InventoryInput {
        lines,
        shelf_stock,
        note,
    })
}

fn shelves_of(slots: &[Slot]) -> Vec<i32> {
    let mut shelves: Vec<i32> = slots.iter().map(|slot| slot.shelf).collect();
    shelves.sort_unstable();
    shelves.dedup();
    shelves
}

// ---------- Mail ----------

/// Récapitulatif d'un produit
#[derive(Debug, Clone, PartialEq)]
pub struct ProductSummary {
    pub product: String,
    pub slots: usize,
    pub units: i32,
    pub capacity: i32,
    pub empty: usize,
}

/// Totaux par produit, dans l'ordre des casiers
pub fn summarize(lines: &[Line]) -> Vec<ProductSummary> {
    let mut summary: Vec<ProductSummary> = Vec::new();
    for line in lines {
        let index = match summary.iter().position(|entry| entry.product == line.product) {
            Some(index) => index,
            None => {
                summary.push(ProductSummary {
                    product: line.product.clone(),
                    slots: 0,
                    units: 0,
                    capacity: 0,
                    empty: 0,
                });
                summary.len() - 1
            }
        };
        let entry = &mut summary[index];
        entry.slots += 1;
        entry.units += line.units;
        entry.capacity += line.capacity;
        if line.units == 0 {
            entry.empty += 1;
        }
    }
    summary
}

/// Contenu du mail, avant la signature
pub struct MailContent {
    pub subject: String,
    pub html: String,
    pub text: String,
}

const CELL: &str = "border:1px solid #444;padding:3px 12px;text-align:center;";
const HEAD: &str = "border:1px solid #444;padding:3px 12px;text-align:center;background:#f0f0f0;font-weight:bold;";

pub fn render_inventory(
    machine_name: &str,
    store_name: &str,
    date: &str,
    inventory: &InventoryInput,
) -> MailContent {
    let subject = format!("Inventaire après rechargement – {machine_name} – {store_name} – {date}");
    let stock_of = |shelf: i32| {
        inventory
            .shelf_stock
            .iter()
            .find(|entry| entry.shelf == shelf)
            .map_or(0, |entry| entry.stock)
    };

    // Tableau du modèle KS : Rang | unité | Stock (fusionné par étage)
    let mut rows = String::new();
    let mut text_rows = String::new();
    for shelf in shelves_of_lines(&inventory.lines) {
        let lines: Vec<&Line> = inventory.lines.iter().filter(|line| line.shelf == shelf).collect();
        for (index, line) in lines.iter().enumerate() {
            let stock_cell = if index == 0 {
                format!(
                    "<td rowspan=\"{}\" style=\"{CELL}vertical-align:middle;\">{}</td>",
                    lines.len(),
                    stock_of(shelf)
                )
            } else {
                String::new()
            };
            rows.push_str(&format!(
                "<tr><td style=\"{CELL}\">{}</td><td style=\"{CELL}\">{}</td>{stock_cell}</tr>\n",
                escape_html(&line.code),
                line.units
            ));
        }
        let detail = lines
            .iter()
            .map(|line| format!("{} : {}", line.code, line.units))
            .collect::<Vec<_>>()
            .join(" | ");
        text_rows.push_str(&format!("Étage {shelf} – {detail} – stock : {}\n", stock_of(shelf)));
    }
    let table = format!(
        "<table style=\"border-collapse:collapse;margin:0 0 16px 0;font-size:13px;\">\n<tr><th style=\"{HEAD}\">Rang</th><th style=\"{HEAD}\">unité</th><th style=\"{HEAD}\">Stock</th></tr>\n{rows}</table>"
    );

    // Récapitulatif par produit
    let summary = summarize(&inventory.lines);
    let reserve: i32 = inventory.shelf_stock.iter().map(|entry| entry.stock).sum();
    let summary_rows: String = summary
        .iter()
        .map(|entry| {
            format!(
                "<tr><td style=\"{CELL}text-align:left;\">{}</td><td style=\"{CELL}\">{}</td><td style=\"{CELL}\">{} / {}</td><td style=\"{CELL}\">{}</td></tr>\n",
                escape_html(&entry.product),
                entry.slots,
                entry.units,
                entry.capacity,
                entry.empty
            )
        })
        .collect();
    let summary_table = format!(
        "<p style=\"margin:0 0 6px 0;\"><strong>Récapitulatif par produit</strong></p>\n<table style=\"border-collapse:collapse;margin:0 0 8px 0;font-size:13px;\">\n<tr><th style=\"{HEAD}text-align:left;\">Produit</th><th style=\"{HEAD}\">Casiers</th><th style=\"{HEAD}\">En machine / capacité</th><th style=\"{HEAD}\">Casiers vides</th></tr>\n{summary_rows}</table>\n<p style=\"margin:0 0 16px 0;\">Stock restant en réserve : <strong>{reserve}</strong></p>"
    );
    let summary_text: String = summary
        .iter()
        .map(|entry| {
            format!(
                "- {} : {} / {} en machine, {} casier(s), {} vide(s)\n",
                entry.product, entry.units, entry.capacity, entry.slots, entry.empty
            )
        })
        .collect();

    let note_html = inventory
        .note
        .as_deref()
        .map(|note| {
            format!(
                "<p style=\"margin:0 0 12px 0;\"><strong>Remarque :</strong><br>{}</p>",
                escape_html(note).replace('\n', "<br>")
            )
        })
        .unwrap_or_default();
    let note_text = inventory
        .note
        .as_deref()
        .map(|note| format!("Remarque :\n{note}\n\n"))
        .unwrap_or_default();

    let html = format!(
        "<div style=\"font-family:Arial,Helvetica,sans-serif;font-size:14px;color:#222;line-height:1.5;\">\n<p style=\"margin:0 0 12px 0;\">Bonjour,</p>\n<p style=\"margin:0 0 12px 0;\">Veuillez trouver ci-dessous l'inventaire après rechargement :</p>\n{table}\n{summary_table}\n{note_html}<p style=\"margin:0 0 12px 0;\">Cordialement,</p>\n"
    );
    let text = format!(
        "Bonjour,\n\nVeuillez trouver ci-dessous l'inventaire après rechargement :\n\n{text_rows}\nRécapitulatif par produit :\n{summary_text}Stock restant en réserve : {reserve}\n\n{note_text}Cordialement,\n"
    );
    MailContent { subject, html, text }
}

fn shelves_of_lines(lines: &[Line]) -> Vec<i32> {
    let mut shelves: Vec<i32> = lines.iter().map(|line| line.shelf).collect();
    shelves.sort_unstable();
    shelves.dedup();
    shelves
}

/// Ce qu'il faut pour composer et envoyer le mail d'un magasin
struct Sending {
    account: mail::SmtpAccount,
    group: GroupsRow,
    settings: Option<super::mail_settings::MailSettingsRow>,
}

async fn sending_for(state: &AppState, group_id: i32) -> Result<Sending, AppError> {
    let group: GroupsRow = db::find_by_id(&state.db, group_id)
        .await
        .or_500("Lecture du magasin impossible")?
        .ok_or_else(|| AppError::not_found("Magasin du distributeur introuvable"))?;
    let settings = super::mail_settings::load(&state.db)
        .await
        .or_500("Lecture des paramètres de mail impossible")?;
    let account = super::mail_settings::account_for_group(&group, settings.as_ref())
        .map_err(|message| AppError::bad_request(&message))?;
    Ok(Sending {
        account,
        group,
        settings,
    })
}

/// Mail complet : contenu, signature réglée (ou celle du magasin)
fn compose(
    sending: &Sending,
    machine_name: &str,
    date: &str,
    inventory: &InventoryInput,
    user_name: &str,
    inline_images: bool,
) -> Composed {
    let mut store = StoreSignature::of_group(&sending.group);
    store.email = sending.account.sender_email.clone();
    let content = render_inventory(machine_name, &sending.group.name, date, inventory);
    let settings = sending.settings.as_ref().map(|settings| settings.content());
    let vars = mail_templates::store_variables(&store, user_name);
    let (signature_html, signature_text, images) = mail_templates::signature(
        settings.as_ref(),
        &store,
        sending.group.logo.as_deref(),
        &vars,
        inline_images,
    );
    let mut text = content.text;
    if !signature_text.is_empty() {
        text.push('\n');
        text.push_str(&signature_text);
    }
    Composed {
        subject: content.subject,
        html: format!("{}<div>{signature_html}</div>\n</div>", content.html),
        text,
        images,
        attachments: Vec::new(),
    }
}

/// Copie : celle du réglage, sinon l'adresse d'envoi (le magasin garde une trace)
fn cc_for(machine_cc: Option<&str>, account: &mail::SmtpAccount, to: &str) -> Option<String> {
    let cc = machine_cc
        .map(str::trim)
        .filter(|cc| !cc.is_empty())
        .map(str::to_string)
        .or_else(|| account.sender_email.as_deref().map(str::trim).map(str::to_string))
        .filter(|cc| !cc.is_empty())?;
    let to: Vec<String> = to.split(',').map(|part| part.trim().to_lowercase()).collect();
    let kept: Vec<&str> = cc
        .split(',')
        .map(str::trim)
        .filter(|address| !address.is_empty() && !to.contains(&address.to_lowercase()))
        .collect();
    (!kept.is_empty()).then(|| kept.join(", "))
}

fn date_label(date: chrono::NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

// ---------- Routes ----------

async fn list(State(state): State<AppState>, user: CurrentUser) -> ApiResult {
    let machines: Vec<MachineRow> = if user.is_admin() {
        sqlx::query_as(&format!("{MACHINE_SELECT} ORDER BY g.name, m.id"))
            .fetch_all(&state.db)
            .await
    } else {
        sqlx::query_as(&format!("{MACHINE_SELECT} WHERE m.group_id = ANY($1) ORDER BY g.name, m.id"))
            .bind(user.group_ids())
            .fetch_all(&state.db)
            .await
    }
    .or_500("Lecture des distributeurs impossible")?;
    Ok(Json(json!({
        "machines": machines.iter().map(MachineRow::to_json).collect::<Vec<_>>(),
        "canManage": user.is_admin(),
        "canSend": crate::access::has_permission(user.role(), "distributor", "create"),
    }))
    .into_response())
}

async fn ks_template(user: CurrentUser) -> ApiResult {
    admin_only(&user)?;
    Ok(Json(json!({
        "name": "Distributeur Pokémon",
        "recipientEmail": KS_RECIPIENT,
        "slots": ks_slots(),
    }))
    .into_response())
}

async fn create(State(state): State<AppState>, user: CurrentUser, JsonBody(body): JsonBody) -> ApiResult {
    admin_only(&user)?;
    let input = parse_machine(&body).map_err(|message| AppError::bad_request(&message))?;
    let group_id = int_of(body.get("groupId"))
        .map(|id| id as i32)
        .ok_or_else(|| AppError::bad_request("Choisissez le magasin"))?;
    let exists: Option<i32> = sqlx::query_scalar("SELECT id FROM distributor_machines WHERE group_id = $1")
        .bind(group_id)
        .fetch_optional(&state.db)
        .await
        .or_500("Lecture des distributeurs impossible")?;
    if exists.is_some() {
        return Err(AppError::bad_request("Ce magasin a déjà un distributeur"));
    }
    let id: i32 = sqlx::query_scalar(
        "INSERT INTO distributor_machines (group_id, name, recipient_email, cc_email, slots, created_by)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
    )
    .bind(group_id)
    .bind(&input.name)
    .bind(&input.recipient_email)
    .bind(&input.cc_email)
    .bind(SqlJson(&input.slots))
    .bind(user.id())
    .fetch_one(&state.db)
    .await
    .map_err(|error| {
        if error.to_string().contains("foreign key") {
            AppError::bad_request("Magasin introuvable")
        } else {
            tracing::error!(%error, "création du distributeur");
            AppError::internal("Création du distributeur impossible")
        }
    })?;
    let machine = load_machine(&state, id).await?;
    Ok(Json(machine.to_json()).into_response())
}

async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody,
) -> ApiResult {
    admin_only(&user)?;
    let id = int_id(&id, "Distributeur introuvable")?;
    let input = parse_machine(&body).map_err(|message| AppError::bad_request(&message))?;
    let updated = sqlx::query(
        "UPDATE distributor_machines SET name = $2, recipient_email = $3, cc_email = $4, slots = $5,
                updated_at = CURRENT_TIMESTAMP
          WHERE id = $1",
    )
    .bind(id)
    .bind(&input.name)
    .bind(&input.recipient_email)
    .bind(&input.cc_email)
    .bind(SqlJson(&input.slots))
    .execute(&state.db)
    .await
    .or_500("Enregistrement du distributeur impossible")?;
    if updated.rows_affected() == 0 {
        return Err(AppError::not_found("Distributeur introuvable"));
    }
    let machine = load_machine(&state, id).await?;
    Ok(Json(machine.to_json()).into_response())
}

async fn remove(State(state): State<AppState>, user: CurrentUser, Path(id): Path<String>) -> ApiResult {
    admin_only(&user)?;
    let id = int_id(&id, "Distributeur introuvable")?;
    sqlx::query("DELETE FROM distributor_machines WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .or_500("Suppression du distributeur impossible")?;
    Ok(Json(json!({ "success": true })).into_response())
}

async fn history(State(state): State<AppState>, user: CurrentUser, Path(id): Path<String>) -> ApiResult {
    let id = int_id(&id, "Distributeur introuvable")?;
    let machine = load_machine(&state, id).await?;
    check_group(&user, machine.group_id)?;
    let rows: Vec<InventoryRow> = sqlx::query_as(&format!(
        "SELECT {INVENTORY_COLUMNS} FROM distributor_inventories WHERE machine_id = $1
          ORDER BY created_at DESC, id DESC LIMIT $2"
    ))
    .bind(id)
    .bind(HISTORY_LIMIT)
    .fetch_all(&state.db)
    .await
    .or_500("Lecture de l'historique impossible")?;
    Ok(Json(rows.iter().map(InventoryRow::to_json).collect::<Vec<_>>()).into_response())
}

async fn preview(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody,
) -> ApiResult {
    can_send(&user)?;
    let id = int_id(&id, "Distributeur introuvable")?;
    let machine = load_machine(&state, id).await?;
    check_group(&user, machine.group_id)?;
    let inventory = parse_inventory(&machine.slots.0, &body).map_err(|message| AppError::bad_request(&message))?;
    let sending = sending_for(&state, machine.group_id).await?;
    let user_name = super::reconciliation::display_name(&user);
    let mail = compose(
        &sending,
        &machine.name,
        &date_label(crate::clock::today()),
        &inventory,
        &user_name,
        false,
    );
    let cc = cc_for(machine.cc_email.as_deref(), &sending.account, &machine.recipient_email);
    Ok(Json(json!({
        "subject": mail.subject,
        "html": mail.html,
        "text": mail.text,
        "to": machine.recipient_email,
        "cc": cc,
        "from": sending.account.sender_email,
    }))
    .into_response())
}

/// Envoie le mail d'un inventaire enregistré et met à jour son statut
async fn deliver(
    state: &AppState,
    machine: &MachineRow,
    inventory_id: i32,
    inventory: &InventoryInput,
    date: chrono::NaiveDate,
    user_name: &str,
) -> Result<InventoryRow, AppError> {
    let outcome = match sending_for(state, machine.group_id).await {
        Ok(sending) => {
            let composed = compose(&sending, &machine.name, &date_label(date), inventory, user_name, true);
            let cc = cc_for(machine.cc_email.as_deref(), &sending.account, &machine.recipient_email);
            let sent = mail::send_composed_with_cc(
                &sending.account,
                &composed,
                &machine.recipient_email,
                cc.as_deref(),
                &state.config.encryption_key,
            )
            .await;
            (composed.subject, cc, sent)
        }
        Err(error) => (
            String::new(),
            None,
            Err(error.body.get("message").and_then(Value::as_str).unwrap_or_default().to_string()),
        ),
    };
    let (subject, cc, sent) = outcome;
    let (status, message_id, error_message) = match sent {
        Ok(message_id) => ("sent", Some(message_id), None),
        Err(message) if message.is_empty() => ("failed", None, Some("Erreur inconnue".to_string())),
        Err(message) => ("failed", None, Some(message)),
    };
    sqlx::query_as::<_, InventoryRow>(&format!(
        "UPDATE distributor_inventories
            SET status = $2, error_message = $3, message_id = $4, sent_to = $5, cc = $6,
                subject = NULLIF($7, ''),
                sent_at = CASE WHEN $2 = 'sent' THEN CURRENT_TIMESTAMP ELSE sent_at END
          WHERE id = $1
      RETURNING {INVENTORY_COLUMNS}"
    ))
    .bind(inventory_id)
    .bind(status)
    .bind(error_message)
    .bind(message_id)
    .bind(&machine.recipient_email)
    .bind(cc)
    .bind(subject)
    .fetch_one(&state.db)
    .await
    .or_500("Enregistrement de l'envoi impossible")
}

fn sent_response(row: &InventoryRow) -> ApiResult {
    let message = if row.status == "sent" {
        format!("Inventaire envoyé à {}", row.sent_to.as_deref().unwrap_or_default())
    } else {
        format!(
            "Inventaire enregistré mais mail non envoyé : {}",
            row.error_message.as_deref().unwrap_or("erreur inconnue")
        )
    };
    Ok(Json(json!({
        "success": row.status == "sent",
        "message": message,
        "inventory": row.to_json(),
    }))
    .into_response())
}

async fn send_inventory(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody,
) -> ApiResult {
    can_send(&user)?;
    let id = int_id(&id, "Distributeur introuvable")?;
    let machine = load_machine(&state, id).await?;
    check_group(&user, machine.group_id)?;
    let inventory = parse_inventory(&machine.slots.0, &body).map_err(|message| AppError::bad_request(&message))?;
    let user_name = super::reconciliation::display_name(&user);
    // L'inventaire est gardé même si l'envoi échoue (nouvel essai depuis l'historique)
    let inventory_id: i32 = sqlx::query_scalar(
        "INSERT INTO distributor_inventories
           (machine_id, group_id, lines, shelf_stock, note, status, created_by, created_by_name)
         VALUES ($1, $2, $3, $4, $5, 'pending', $6, $7) RETURNING id",
    )
    .bind(machine.id)
    .bind(machine.group_id)
    .bind(SqlJson(&inventory.lines))
    .bind(SqlJson(&inventory.shelf_stock))
    .bind(&inventory.note)
    .bind(user.id())
    .bind(&user_name)
    .fetch_one(&state.db)
    .await
    .or_500("Enregistrement de l'inventaire impossible")?;
    let row = deliver(&state, &machine, inventory_id, &inventory, crate::clock::today(), &user_name).await?;
    sent_response(&row)
}

async fn resend(State(state): State<AppState>, user: CurrentUser, Path(id): Path<String>) -> ApiResult {
    can_send(&user)?;
    let id = int_id(&id, "Inventaire introuvable")?;
    let row: InventoryRow = sqlx::query_as(&format!(
        "SELECT {INVENTORY_COLUMNS} FROM distributor_inventories WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .or_500("Lecture de l'inventaire impossible")?
    .ok_or_else(|| AppError::not_found("Inventaire introuvable"))?;
    check_group(&user, row.group_id)?;
    if row.status == "sent" {
        return Err(AppError::bad_request("Cet inventaire a déjà été envoyé"));
    }
    let machine = load_machine(&state, row.machine_id).await?;
    let inventory = InventoryInput {
        lines: row.lines.0.clone(),
        shelf_stock: row.shelf_stock.0.clone(),
        note: row.note.clone(),
    };
    let date = row
        .created_at
        .map(crate::clock::paris_date)
        .unwrap_or_else(crate::clock::today);
    let user_name = row
        .created_by_name
        .clone()
        .unwrap_or_else(|| super::reconciliation::display_name(&user));
    let row = deliver(&state, &machine, row.id, &inventory, date, &user_name).await?;
    sent_response(&row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> Vec<Slot> {
        ks_slots()
    }

    fn full_body(units: i64) -> Value {
        json!({
            "lines": slots().iter().map(|slot| json!({ "code": slot.code, "units": units.min(i64::from(slot.capacity)) })).collect::<Vec<_>>(),
            "shelfStock": [{ "shelf": 1, "stock": 11 }, { "shelf": 7, "stock": "23" }],
        })
    }

    #[test]
    fn modele_ks_21_casiers() {
        let slots = ks_slots();
        assert_eq!(slots.len(), 21);
        let find = |code: &str| slots.iter().find(|slot| slot.code == code).unwrap().clone();
        assert_eq!(find("101").capacity, 6);
        assert_eq!(find("402").kind, "mystery");
        assert_eq!(find("403").kind, "premium");
        assert_eq!(find("603").product, "Booster Premium noir");
        assert_eq!(find("703").capacity, 25);
        assert_eq!(find("703").shelf, 7);
    }

    #[test]
    fn inventaire_valide_reserve_par_etage() {
        let input = parse_inventory(&slots(), &full_body(30)).unwrap();
        assert_eq!(input.lines.len(), 21);
        assert_eq!(input.lines[0].units, 6);
        assert_eq!(input.shelf_stock.len(), 7);
        assert_eq!(input.shelf_stock[0], ShelfStock { shelf: 1, stock: 11 });
        assert_eq!(input.shelf_stock[1].stock, 0);
        assert_eq!(input.shelf_stock[6].stock, 23);
    }

    #[test]
    fn inventaire_refuse_les_erreurs() {
        let mut body = full_body(0);
        body["lines"][3]["units"] = json!(31);
        assert!(parse_inventory(&slots(), &body).unwrap_err().contains("capacité de 30"));
        let mut body = full_body(0);
        body["lines"].as_array_mut().unwrap().remove(0);
        assert_eq!(parse_inventory(&slots(), &body).unwrap_err(), "Casier 101 non renseigné");
        let mut body = full_body(0);
        body["lines"][0]["code"] = json!("999");
        assert!(parse_inventory(&slots(), &body).unwrap_err().contains("inconnu"));
        let mut body = full_body(0);
        body["shelfStock"][0]["stock"] = json!(-2);
        assert!(parse_inventory(&slots(), &body).is_err());
        let mut body = full_body(0);
        body["lines"][0]["units"] = json!(-1);
        assert!(parse_inventory(&slots(), &body).is_err());
    }

    #[test]
    fn mail_au_format_ks() {
        let mut input = parse_inventory(&slots(), &full_body(30)).unwrap();
        input.lines[0].units = 0;
        input.note = Some("101 <bloqué>\nà revoir".into());
        let mail = render_inventory("Distributeur Pokémon", "Frouard", "02/12/2026", &input);
        assert_eq!(
            mail.subject,
            "Inventaire après rechargement – Distributeur Pokémon – Frouard – 02/12/2026"
        );
        assert!(mail.html.contains("Veuillez trouver ci-dessous l'inventaire après rechargement"));
        // Stock fusionné sur les 3 casiers de l'étage
        assert_eq!(mail.html.matches("rowspan=\"3\"").count(), 7);
        assert!(mail.html.contains(">11</td>"));
        assert!(mail.html.contains("101 &lt;bloqué&gt;<br>à revoir"));
        assert!(!mail.html.contains("<bloqué>"));
        // Récapitulatif : boîtes 0+6+6 / 18, une vide ; réserve 34
        assert!(mail.html.contains("Boîte cadeaux</td><td style=\"border:1px solid #444;padding:3px 12px;text-align:center;\">3</td><td style=\"border:1px solid #444;padding:3px 12px;text-align:center;\">12 / 18</td>"));
        assert!(mail.html.contains("réserve : <strong>34</strong>"));
        assert!(mail.text.contains("Étage 1 – 101 : 0 | 102 : 6 | 103 : 6 – stock : 11"));
        assert!(mail.text.contains("- Booster Mystère rouge : 240 / 240 en machine, 8 casier(s), 0 vide(s)"));
    }

    #[test]
    fn recapitulatif_par_produit() {
        let input = parse_inventory(&slots(), &full_body(10)).unwrap();
        let summary = summarize(&input.lines);
        assert_eq!(summary.len(), 4);
        assert_eq!(summary[1].product, "Booster Mystère rouge");
        assert_eq!(summary[1].slots, 8);
        assert_eq!(summary[2].slots, 7);
        assert_eq!(summary[3].units, 30);
    }

    #[test]
    fn reglages_de_la_machine() {
        let body = json!({
            "name": " Distributeur Pokémon ",
            "recipientEmail": KS_RECIPIENT,
            "ccEmail": "magasin@exemple.fr; direction@exemple.fr",
            "slots": [
                { "code": "102", "shelf": 1, "product": "Boîte", "kind": "box", "capacity": "6" },
                { "code": "101", "shelf": 1, "product": "Boîte", "kind": "??", "capacity": 6 },
            ],
        });
        let input = parse_machine(&body).unwrap();
        assert_eq!(input.name, "Distributeur Pokémon");
        assert_eq!(input.cc_email.as_deref(), Some("magasin@exemple.fr, direction@exemple.fr"));
        assert_eq!(input.slots[0].code, "101");
        assert_eq!(input.slots[0].kind, "other");
        let mut bad = body.clone();
        bad["recipientEmail"] = json!("pas-une-adresse");
        assert!(parse_machine(&bad).is_err());
        let mut bad = body.clone();
        bad["slots"][1]["code"] = json!("102");
        assert_eq!(parse_machine(&bad).unwrap_err(), "Casier 102 en double");
        let mut bad = body;
        bad["slots"][0]["capacity"] = json!(0);
        assert!(parse_machine(&bad).is_err());
    }

    #[test]
    fn copie_par_defaut_adresse_d_envoi() {
        let account = mail::SmtpAccount {
            sender_email: Some("frouard@magasin.fr".into()),
            ..Default::default()
        };
        assert_eq!(cc_for(None, &account, KS_RECIPIENT).as_deref(), Some("frouard@magasin.fr"));
        assert_eq!(cc_for(Some("a@b.fr"), &account, KS_RECIPIENT).as_deref(), Some("a@b.fr"));
        assert_eq!(cc_for(Some(KS_RECIPIENT), &account, KS_RECIPIENT), None);
    }
}
