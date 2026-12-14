import { useEffect, useState } from "react";
import { AlertTriangle, Loader2, Mail, Send } from "lucide-react";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

/** Réponse de POST /api/reconciliation/read-invoice */
export interface InvoiceReading {
  fields: {
    reference: string | null;
    invoiceDate: string | null;
    dueDate: string | null;
    amountHt: number | null;
    amountTva: number | null;
    amountTtc: number | null;
    blNumber: string | null;
  };
  blFromDelivery: boolean;
  referenceSuggestion: string | null;
  warnings: string[];
  duplicate: { reference: unknown; supplier: unknown; amountTtc: unknown; date: unknown } | null;
  model: string;
  durationMs: number;
  fileName: string;
  supplierName: string | null;
  deliveryBlNumber: string | null;
  accountingEmail: string | null;
}

/** Réponse de POST /api/reconciliation/submit-invoice */
export interface InvoiceSubmitResult {
  success: boolean;
  reference: string;
  mail: { status: "sent" | "failed" | "skipped"; to: string | null; error: string | null };
  mattermost: { status: "sent" | "failed" | "skipped" };
  validation: unknown;
}

interface Draft {
  documentType: "Facture" | "Avoir";
  reference: string;
  invoiceDate: string;
  dueDate: string;
  amountHt: string;
  amountTva: string;
  amountTtc: string;
  blNumber: string;
}

const amountText = (value: number | null) => (value == null ? "" : value.toFixed(2).replace(".", ","));
const toNumber = (text: string) => {
  const cleaned = text.replace(/\s|€/g, "").replace(",", ".");
  if (!cleaned) return null;
  const number = Number(cleaned);
  return Number.isFinite(number) ? number : NaN;
};

const draftOf = (reading: InvoiceReading): Draft => ({
  documentType: "Facture",
  reference: reading.fields.reference ?? "",
  invoiceDate: reading.fields.invoiceDate ?? "",
  dueDate: reading.fields.dueDate ?? "",
  amountHt: amountText(reading.fields.amountHt),
  amountTva: amountText(reading.fields.amountTva),
  amountTtc: amountText(reading.fields.amountTtc),
  blNumber: reading.fields.blNumber ?? "",
});

interface Props {
  open: boolean;
  reading: InvoiceReading | null;
  deliveryId: number | null;
  file: File | null;
  storeName?: string;
  onCancel: () => void;
  onSubmitted: (result: InvoiceSubmitResult) => void;
  /** Doublon détecté à l'enregistrement (409) : la facture est déjà dans NocoDB */
  onDuplicate: (message: string) => void;
}

/** Vérification des valeurs lues sur la facture, puis enregistrement */
export default function InvoiceReviewModal({ open, reading, deliveryId, file, storeName, onCancel, onSubmitted, onDuplicate }: Props) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (reading) {
      setDraft(draftOf(reading));
      setError(null);
    }
  }, [reading]);

  if (!reading || !draft) return null;
  const update = (patch: Partial<Draft>) => setDraft((previous) => (previous ? { ...previous, ...patch } : previous));

  const ht = toNumber(draft.amountHt);
  const tva = toNumber(draft.amountTva);
  const ttc = toNumber(draft.amountTtc);
  const invalidAmount = [ht, tva, ttc].some((value) => value !== null && Number.isNaN(value));
  const incoherent =
    ht != null && tva != null && ttc != null && !invalidAmount && Math.abs(ht + tva - ttc) > 0.02;
  const canSubmit = draft.reference.trim() !== "" && !invalidAmount && !submitting && !reading.duplicate;

  const submit = async () => {
    if (!file || deliveryId == null) return;
    setSubmitting(true);
    setError(null);
    try {
      const form = new FormData();
      form.append("file", file);
      form.append("deliveryId", String(deliveryId));
      form.append("type", draft.documentType);
      form.append(
        "fields",
        JSON.stringify({
          reference: draft.reference.trim(),
          invoiceDate: draft.invoiceDate,
          dueDate: draft.dueDate,
          amountHt: ht,
          amountTva: tva,
          amountTtc: ttc,
          blNumber: draft.blNumber.trim(),
        }),
      );
      const response = await fetch("/api/reconciliation/submit-invoice", { method: "POST", body: form, credentials: "include" });
      const body = await response.json().catch(() => ({}));
      if (response.status === 409) {
        onDuplicate(body.error || "Facture déjà enregistrée dans NocoDB");
        return;
      }
      if (!response.ok) throw new Error(body.error || `Erreur ${response.status}`);
      onSubmitted(body as InvoiceSubmitResult);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : String(caught));
    } finally {
      setSubmitting(false);
    }
  };

  const field = (key: keyof Draft, label: string, props: React.InputHTMLAttributes<HTMLInputElement> = {}) => (
    <div className="space-y-1.5">
      <Label htmlFor={`review-${key}`}>{label}</Label>
      <Input
        id={`review-${key}`}
        value={draft[key]}
        onChange={(event) => update({ [key]: event.target.value } as Partial<Draft>)}
        {...props}
      />
    </div>
  );

  const amountProps = { inputMode: "decimal" as const, className: "text-right tabular-nums" };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && !submitting && onCancel()}>
      <DialogContent className="sm:max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Vérifier la facture</DialogTitle>
          <DialogDescription>
            {reading.supplierName ?? "Fournisseur"}
            {storeName ? ` · ${storeName}` : ""} · lue en {(reading.durationMs / 1000).toFixed(1)} s. Corrigez si besoin,
            puis enregistrez.
          </DialogDescription>
        </DialogHeader>

        {reading.duplicate && (
          <div role="alert" className="flex gap-2 rounded-md border border-amber-200 bg-amber-50 p-3 text-sm text-amber-900">
            <AlertTriangle className="w-4 h-4 mt-0.5 shrink-0" aria-hidden />
            <p>
              La facture <strong>{String(reading.duplicate.reference ?? draft.reference)}</strong> est déjà dans NocoDB
              {reading.duplicate.amountTtc != null ? ` (${String(reading.duplicate.amountTtc)} € TTC)` : ""}. Rien ne sera
              envoyé une seconde fois.
            </p>
          </div>
        )}

        {reading.warnings.length > 0 && !reading.duplicate && (
          <ul className="rounded-md border border-amber-200 bg-amber-50 p-3 text-sm text-amber-900 space-y-1">
            {reading.warnings.map((warning) => (
              <li key={warning} className="flex gap-2">
                <AlertTriangle className="w-4 h-4 mt-0.5 shrink-0" aria-hidden />
                {warning}
              </li>
            ))}
          </ul>
        )}

        <div className="grid gap-4 sm:grid-cols-2">
          <div className="space-y-1.5">
            <Label>Type</Label>
            <div role="radiogroup" aria-label="Type de document" className="inline-flex rounded-lg border border-gray-200 bg-gray-50 p-1">
              {(["Facture", "Avoir"] as const).map((type) => (
                <button
                  key={type}
                  type="button"
                  role="radio"
                  aria-checked={draft.documentType === type}
                  onClick={() => update({ documentType: type })}
                  className={cn(
                    "rounded-md px-3 py-1 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500",
                    draft.documentType === type ? "bg-white text-gray-900 shadow-sm" : "text-gray-600 hover:text-gray-900",
                  )}
                >
                  {type}
                </button>
              ))}
            </div>
          </div>
          <div className="space-y-1.5">
            {field("reference", "N° de facture", { autoFocus: !draft.reference, placeholder: reading.referenceSuggestion ?? "" })}
            {!draft.reference && reading.referenceSuggestion && (
              <button type="button" className="text-xs text-blue-700 underline" onClick={() => update({ reference: reading.referenceSuggestion ?? "" })}>
                Reprendre « {reading.referenceSuggestion} » (nom du fichier)
              </button>
            )}
          </div>
          {field("invoiceDate", "Date de facture", { type: "date" })}
          {field("dueDate", "Échéance", { type: "date" })}
          {field("amountHt", "Montant HT (€)", amountProps)}
          {field("amountTva", "TVA (€)", amountProps)}
          <div className="space-y-1.5">
            {field("amountTtc", "Montant TTC (€)", {
              ...amountProps,
              className: cn(amountProps.className, incoherent && "border-amber-400 focus-visible:ring-amber-400"),
            })}
            {incoherent && ht != null && tva != null && (
              <p className="text-xs text-amber-800">
                HT + TVA = {(ht + tva).toFixed(2).replace(".", ",")} €
              </p>
            )}
          </div>
          <div className="space-y-1.5">
            {field("blNumber", "N° de BL")}
            {reading.blFromDelivery && <p className="text-xs text-gray-500">Non lu sur la facture : repris de la livraison.</p>}
          </div>
        </div>

        <p className="flex items-center gap-2 text-xs text-gray-500">
          <Mail className="w-3.5 h-3.5" aria-hidden />
          {reading.accountingEmail
            ? `Le PDF sera envoyé à ${reading.accountingEmail}.`
            : "Aucune adresse de dépôt réglée : pas de mail à la compta."}
        </p>

        {error && (
          <p role="alert" className="text-sm text-red-700">
            {error}
          </p>
        )}

        <DialogFooter>
          <Button variant="outline" onClick={onCancel} disabled={submitting}>
            {reading.duplicate ? "Fermer" : "Annuler"}
          </Button>
          {!reading.duplicate && (
            <Button onClick={submit} disabled={!canSubmit}>
              {submitting ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <Send className="w-4 h-4 mr-2" aria-hidden />}
              {submitting ? "Enregistrement…" : "Enregistrer et envoyer"}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** Résumé du résultat, pour le message de confirmation */
export function describeSubmit(result: InvoiceSubmitResult): { ok: boolean; text: string } {
  const parts = [`Facture ${result.reference} enregistrée dans NocoDB`];
  let ok = true;
  if (result.mail.status === "sent") parts.push(`PDF envoyé à ${result.mail.to}`);
  if (result.mail.status === "failed") {
    ok = false;
    parts.push(`mail non envoyé : ${result.mail.error ?? "erreur"}`);
  }
  if (result.mattermost.status === "failed") {
    ok = false;
    parts.push("message Mattermost non envoyé");
  }
  return { ok, text: parts.join(" · ") };
}

