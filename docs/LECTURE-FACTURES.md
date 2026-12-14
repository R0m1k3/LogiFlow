# Lecture des factures par LogiFlow (sans N8N)

Depuis le rapprochement BL / factures, le bouton « Envoyer Facture/Avoir » d'un magasin activé
ne passe plus par le webhook N8N : LogiFlow lit le PDF lui-même.

## Déroulé

1. Le PDF est lu par OpenRouter (`google/gemini-3.5-flash-lite`, greffon `file-parser`, OCR
   `mistral-ocr`), avec le prompt des workflows N8N « Webhook Frouard / Houdemont - V3 Vision AI ».
2. Une fenêtre montre les valeurs lues (n° de facture, dates, HT, TVA, TTC, n° de BL) : on corrige
   si besoin. HT + TVA ≠ TTC est signalé ; une facture déjà présente dans NocoDB est refusée.
3. « Enregistrer et envoyer » :
   - ligne ajoutée à la table NocoDB du magasin (colonnes de la fiche magasin, à défaut celles des
     workflows : `RefFacture`, `date`, `Montant HT`, `TVA`, `Montant TTC`, `Echeance`,
     `Fournisseurs`, `Sort`, `Numero_BL`) ;
   - message sur le canal Mattermost du magasin (webhook entrant) ;
   - PDF envoyé à l'adresse de dépôt du magasin (Dext, Yooz…) depuis son compte d'envoi
     (Paramètres > Mails fournisseurs) ;
   - facture validée dans LogiFlow (`invoice_validations`, source `lecture`).

Chaque traitement est noté dans `invoice_reading_logs` (Paramètres > Lecture des factures).

## Mise en service

Paramètres > Lecture des factures :

1. Clé API OpenRouter, puis « Essayer sur un PDF ».
2. Pour chaque magasin : activer, adresse de dépôt, webhook entrant Mattermost (« Message de test »).
3. Vérifier quelques factures, puis désactiver le workflow N8N du magasin.

Un magasin non activé garde l'ancien envoi au webhook N8N.

## Routes

| Route | Rôle |
|---|---|
| `POST /api/reconciliation/read-invoice` (multipart `file`, `deliveryId`) | lecture seule |
| `POST /api/reconciliation/submit-invoice` (multipart `file`, `deliveryId`, `type`, `fields`) | enregistrement |
| `GET/PUT /api/invoice-reading/settings`, `PUT /api/invoice-reading/stores/{id}` | réglages (admin) |
| `POST /api/invoice-reading/test`, `POST /api/invoice-reading/stores/{id}/test-mattermost` | essais (admin) |
| `GET /api/invoice-reading/logs`, `GET /api/invoice-reading/enabled-stores` | journal, magasins activés |

Tests locaux : la variable `OPENROUTER_URL` remplace l'adresse de l'API OpenRouter.
