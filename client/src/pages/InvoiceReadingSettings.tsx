import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, FileSearch, History, Loader2, Mail, MessageSquare, Save, ScanText, Store } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useToast } from "@/hooks/use-toast";
import { apiRequest } from "@/lib/queryClient";
import { cn } from "@/lib/utils";

interface ReadingStore {
  groupId: number;
  name: string;
  color: string | null;
  enabled: boolean;
  accountingEmail: string | null;
  mattermostSet: boolean;
  checkDuplicates: boolean;
  nocodbTableId: string | null;
  webhookUrlSet: boolean;
  storeSmtpEnabled: boolean;
}

interface ReadingData {
  settings: {
    apiKeySet: boolean;
    model: string | null;
    ocrEngine: string | null;
    mailSubject: string | null;
    mailBody: string | null;
  };
  stores: ReadingStore[];
  defaults: { model: string; ocrEngine: string; mailSubject: string; mailBody: string };
  placeholders: { name: string; description: string }[];
}

interface ReadingLogEntry {
  id: number;
  groupName: string | null;
  supplierName: string | null;
  documentType: string | null;
  fileName: string | null;
  status: string;
  fields: { reference?: string | null; amountTtc?: number | null } | null;
  mailTo: string | null;
  mailStatus: string | null;
  mailError: string | null;
  mattermostStatus: string | null;
  errorMessage: string | null;
  createdByName: string | null;
  createdAt: string | null;
}

/** Message lisible d'une erreur de apiRequest (« 400: {"error": …} ») */
export function errorMessage(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  const json = text.replace(/^\d{3}:\s*/, "");
  try {
    const parsed = JSON.parse(json);
    if (parsed && typeof parsed.error === "string") return parsed.error;
    if (parsed && typeof parsed.message === "string") return parsed.message;
  } catch {
    // texte brut
  }
  return json || "Erreur inconnue";
}

const QUERY_KEY = ["/api/invoice-reading/settings"];

export default function InvoiceReadingSettings() {
  const { data, isLoading } = useQuery<ReadingData>({ queryKey: QUERY_KEY });

  if (isLoading || !data) {
    return (
      <div className="flex items-center gap-2 text-gray-600 p-6">
        <Loader2 className="w-4 h-4 animate-spin" aria-hidden /> Chargement…
      </div>
    );
  }

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-4xl space-y-6 pb-10">
        <div>
          <h2 className="text-xl font-semibold text-gray-900">Lecture des factures</h2>
          <p className="text-sm text-gray-600 mt-1 max-w-2xl">
            LogiFlow lit lui-même les factures envoyées depuis le rapprochement, sans passer par N8N : le PDF est lu
            par un modèle d'IA, vous vérifiez les montants, puis la facture est enregistrée dans NocoDB, envoyée à la
            compta par mail et annoncée sur Mattermost.
          </p>
        </div>
        <ModelCard data={data} />
        <StoresCard stores={data.stores} />
        <MailCard data={data} />
        <LogCard />
      </div>
    </div>
  );
}

// ---------- Modèle ----------

function ModelCard({ data }: { data: ReadingData }) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const [apiKey, setApiKey] = useState("");
  const [model, setModel] = useState(data.settings.model ?? "");
  const [ocrEngine, setOcrEngine] = useState(data.settings.ocrEngine ?? "");
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<any>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const save = async () => {
    setSaving(true);
    try {
      await apiRequest("/api/invoice-reading/settings", "PUT", {
        apiKey: apiKey || null,
        model,
        ocrEngine,
        mailSubject: data.settings.mailSubject,
        mailBody: data.settings.mailBody,
      });
      setApiKey("");
      await queryClient.invalidateQueries({ queryKey: QUERY_KEY });
      toast({ title: "Réglages enregistrés" });
    } catch (error) {
      toast({ title: "Enregistrement impossible", description: errorMessage(error), variant: "destructive" });
    } finally {
      setSaving(false);
    }
  };

  const test = async (file: File) => {
    setTesting(true);
    setTestResult(null);
    try {
      const form = new FormData();
      form.append("file", file);
      const response = await fetch("/api/invoice-reading/test", { method: "POST", body: form, credentials: "include" });
      const body = await response.json().catch(() => ({}));
      if (!response.ok) throw new Error(body.error || `Erreur ${response.status}`);
      setTestResult(body);
    } catch (error) {
      toast({ title: "Lecture impossible", description: errorMessage(error), variant: "destructive" });
    } finally {
      setTesting(false);
      if (fileInput.current) fileInput.current.value = "";
    }
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <ScanText className="w-5 h-5 text-blue-600" aria-hidden />
          Modèle de lecture
        </CardTitle>
        <CardDescription>
          OpenRouter, avec la lecture des PDF par l'OCR Mistral : le même réglage que les workflows N8N.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="grid gap-4 sm:grid-cols-2">
          <div className="space-y-1.5 sm:col-span-2">
            <Label htmlFor="reading-key">Clé API OpenRouter</Label>
            <Input
              id="reading-key"
              type="password"
              autoComplete="new-password"
              value={apiKey}
              onChange={(e) => setApiKey(e.target.value)}
              placeholder={data.settings.apiKeySet ? "Enregistrée : laisser vide pour la garder" : "sk-or-…"}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="reading-model">Modèle</Label>
            <Input id="reading-model" value={model} onChange={(e) => setModel(e.target.value)} placeholder={data.defaults.model} />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="reading-ocr">Moteur de lecture des PDF</Label>
            <Input id="reading-ocr" value={ocrEngine} onChange={(e) => setOcrEngine(e.target.value)} placeholder={data.defaults.ocrEngine} />
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" onClick={save} disabled={saving} className="bg-primary hover:bg-blue-700 text-white">
            {saving ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <Save className="w-4 h-4 mr-2" aria-hidden />}
            Enregistrer
          </Button>
          <input
            ref={fileInput}
            type="file"
            accept="application/pdf,.pdf"
            className="hidden"
            onChange={(e) => e.target.files?.[0] && test(e.target.files[0])}
          />
          <Button type="button" variant="outline" disabled={testing || !data.settings.apiKeySet} onClick={() => fileInput.current?.click()}>
            {testing ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <FileSearch className="w-4 h-4 mr-2" aria-hidden />}
            {testing ? "Lecture en cours…" : "Essayer sur un PDF"}
          </Button>
          {!data.settings.apiKeySet && <span className="text-sm text-gray-500">Enregistrez d'abord la clé.</span>}
        </div>
        {testResult && (
          <div className="rounded-lg border border-gray-200 bg-gray-50 p-4 text-sm space-y-2">
            <p className="text-gray-600">
              Lu en {(testResult.durationMs / 1000).toFixed(1)} s par {testResult.model}
            </p>
            <dl className="grid grid-cols-2 sm:grid-cols-4 gap-x-4 gap-y-2">
              {[
                ["N° facture", testResult.fields.reference],
                ["Date", testResult.fields.invoiceDate],
                ["Échéance", testResult.fields.dueDate],
                ["N° BL", testResult.fields.blNumber],
                ["HT", testResult.fields.amountHt],
                ["TVA", testResult.fields.amountTva],
                ["TTC", testResult.fields.amountTtc],
              ].map(([label, value]) => (
                <div key={label as string}>
                  <dt className="text-xs text-gray-500">{label}</dt>
                  <dd className="font-medium text-gray-900 tabular-nums">{value ?? "—"}</dd>
                </div>
              ))}
            </dl>
            {testResult.warnings?.length > 0 && (
              <ul className="text-amber-800 list-disc pl-5">
                {testResult.warnings.map((warning: string) => (
                  <li key={warning}>{warning}</li>
                ))}
              </ul>
            )}
          </div>
        )}
      </CardContent>
    </Card>
  );
}

// ---------- Magasins ----------

function StoresCard({ stores }: { stores: ReadingStore[] }) {
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Store className="w-5 h-5 text-blue-600" aria-hidden />
          Magasins
        </CardTitle>
        <CardDescription>
          Un magasin non activé continue d'envoyer ses factures au webhook N8N. Activez-en un, vérifiez quelques
          factures, puis éteignez son workflow dans N8N.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {stores.length === 0 ? (
          <p className="text-sm text-gray-600">Aucun magasin.</p>
        ) : (
          stores.map((store) => <StoreRow key={store.groupId} store={store} />)
        )}
      </CardContent>
    </Card>
  );
}

function StoreRow({ store }: { store: ReadingStore }) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [enabled, setEnabled] = useState(store.enabled);
  const [email, setEmail] = useState(store.accountingEmail ?? "");
  const [mattermost, setMattermost] = useState("");
  const [clearMattermost, setClearMattermost] = useState(false);
  const [checkDuplicates, setCheckDuplicates] = useState(store.checkDuplicates);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);

  useEffect(() => {
    setEnabled(store.enabled);
    setEmail(store.accountingEmail ?? "");
    setCheckDuplicates(store.checkDuplicates);
  }, [store]);

  const save = async (silent = false) => {
    setSaving(true);
    try {
      await apiRequest(`/api/invoice-reading/stores/${store.groupId}`, "PUT", {
        enabled,
        accountingEmail: email,
        mattermostWebhookUrl: mattermost || null,
        clearMattermost,
        checkDuplicates,
      });
      setMattermost("");
      setClearMattermost(false);
      await queryClient.invalidateQueries({ queryKey: QUERY_KEY });
      queryClient.invalidateQueries({ queryKey: ["/api/invoice-reading/enabled-stores"] });
      if (!silent) {
        toast({
          title: `${store.name} enregistré`,
          description: enabled ? "Les factures seront lues par LogiFlow." : "Les factures partent au webhook N8N.",
        });
      }
      return true;
    } catch (error) {
      toast({ title: "Enregistrement impossible", description: errorMessage(error), variant: "destructive" });
      return false;
    } finally {
      setSaving(false);
    }
  };

  const testMattermost = async () => {
    setTesting(true);
    try {
      if (!(await save(true))) return;
      await apiRequest(`/api/invoice-reading/stores/${store.groupId}/test-mattermost`, "POST");
      toast({ title: "Message envoyé", description: "Vérifiez le canal Mattermost du magasin." });
    } catch (error) {
      toast({ title: "Envoi impossible", description: errorMessage(error), variant: "destructive" });
    } finally {
      setTesting(false);
    }
  };

  const id = (field: string) => `reading-${store.groupId}-${field}`;

  return (
    <div className="rounded-lg border border-gray-200">
      <button
        type="button"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
        className="w-full flex items-center gap-3 px-4 py-3 text-left rounded-lg hover:bg-gray-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
      >
        <span className="w-2.5 h-2.5 rounded-full shrink-0" style={{ backgroundColor: store.color ?? "#94a3b8" }} aria-hidden />
        <span className="font-medium text-gray-900 min-w-0 truncate">{store.name}</span>
        <span
          className={cn(
            "text-xs rounded-full px-2 py-0.5 shrink-0",
            store.enabled ? "bg-emerald-50 text-emerald-800" : "bg-gray-100 text-gray-700",
          )}
        >
          {store.enabled ? "Lecture par LogiFlow" : store.webhookUrlSet ? "Webhook N8N" : "Non configuré"}
        </span>
        <span className="text-sm text-gray-600 truncate ml-auto">{store.accountingEmail ?? ""}</span>
        <ChevronDown className={cn("w-4 h-4 text-gray-500 shrink-0 transition-transform", open && "rotate-180")} aria-hidden />
      </button>

      {open && (
        <div className="border-t border-gray-100 px-4 py-4 space-y-4">
          <label className="flex items-center gap-3 cursor-pointer w-fit">
            <Switch checked={enabled} onCheckedChange={setEnabled} />
            <span className="text-sm text-gray-800">Lire les factures de {store.name} avec LogiFlow</span>
          </label>

          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor={id("email")}>Adresse de dépôt des factures</Label>
              <Input id={id("email")} type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder="magasin@dext.cc" />
              <p className="text-xs text-gray-500">
                Le PDF y est envoyé (Dext, Yooz…) depuis le compte d'envoi du magasin
                {store.storeSmtpEnabled ? "" : " (compte général)"}. Vide : pas de mail.
              </p>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor={id("mattermost")}>Webhook entrant Mattermost</Label>
              <Input
                id={id("mattermost")}
                type="url"
                value={mattermost}
                onChange={(e) => {
                  setMattermost(e.target.value);
                  setClearMattermost(false);
                }}
                placeholder={store.mattermostSet && !clearMattermost ? "Enregistré : laisser vide pour le garder" : "https://mattermost…/hooks/…"}
              />
              <p className="text-xs text-gray-500">
                Mattermost › Intégrations › Webhooks entrants, sur le canal du magasin. Vide : pas de message.
                {store.mattermostSet && !clearMattermost && (
                  <>
                    {" "}
                    <button type="button" className="underline text-gray-700" onClick={() => setClearMattermost(true)}>
                      Retirer
                    </button>
                  </>
                )}
              </p>
            </div>
          </div>

          <label className="flex items-center gap-3 cursor-pointer w-fit">
            <Switch checked={checkDuplicates} onCheckedChange={setCheckDuplicates} />
            <span className="text-sm text-gray-700">Refuser une facture déjà présente dans NocoDB (même numéro)</span>
          </label>

          <p className="text-xs text-gray-500">
            Table NocoDB : {store.nocodbTableId ?? "table par défaut"} (réglée dans la fiche du magasin), avec ses noms
            de colonnes.
          </p>

          <div className="flex flex-wrap items-center gap-2">
            <Button type="button" onClick={() => save()} disabled={saving} className="bg-primary hover:bg-blue-700 text-white">
              {saving ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <Save className="w-4 h-4 mr-2" aria-hidden />}
              Enregistrer
            </Button>
            <Button type="button" variant="outline" onClick={testMattermost} disabled={testing || saving || (!store.mattermostSet && !mattermost)}>
              {testing ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <MessageSquare className="w-4 h-4 mr-2" aria-hidden />}
              Message de test
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

// ---------- Mail ----------

function MailCard({ data }: { data: ReadingData }) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const [subject, setSubject] = useState(data.settings.mailSubject ?? "");
  const [body, setBody] = useState(data.settings.mailBody ?? "");
  const [saving, setSaving] = useState(false);

  const save = async () => {
    setSaving(true);
    try {
      await apiRequest("/api/invoice-reading/settings", "PUT", {
        model: data.settings.model,
        ocrEngine: data.settings.ocrEngine,
        mailSubject: subject,
        mailBody: body,
      });
      await queryClient.invalidateQueries({ queryKey: QUERY_KEY });
      toast({ title: "Texte du mail enregistré" });
    } catch (error) {
      toast({ title: "Enregistrement impossible", description: errorMessage(error), variant: "destructive" });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Mail className="w-5 h-5 text-blue-600" aria-hidden />
          Mail envoyé à la compta
        </CardTitle>
        <CardDescription>Le PDF de la facture est joint. Laissez vide pour garder le texte par défaut.</CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="space-y-1.5">
          <Label htmlFor="reading-subject">Objet</Label>
          <Input id="reading-subject" value={subject} onChange={(e) => setSubject(e.target.value)} placeholder={data.defaults.mailSubject} />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="reading-body">Texte</Label>
          <Textarea id="reading-body" rows={7} value={body} onChange={(e) => setBody(e.target.value)} placeholder={data.defaults.mailBody} />
        </div>
        <p className="text-xs text-gray-500">
          Variables :{" "}
          {data.placeholders.map((placeholder, index) => (
            <span key={placeholder.name}>
              {index > 0 && ", "}
              <code className="text-gray-700">{placeholder.name}</code> {placeholder.description.toLowerCase()}
            </span>
          ))}
        </p>
        <Button type="button" onClick={save} disabled={saving} className="bg-primary hover:bg-blue-700 text-white">
          {saving ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <Save className="w-4 h-4 mr-2" aria-hidden />}
          Enregistrer
        </Button>
      </CardContent>
    </Card>
  );
}

// ---------- Journal ----------

const STATUS_LABELS: Record<string, { label: string; className: string }> = {
  enregistree: { label: "Enregistrée", className: "bg-emerald-50 text-emerald-800" },
  doublon: { label: "Doublon refusé", className: "bg-amber-50 text-amber-800" },
  lecture_ko: { label: "Lecture impossible", className: "bg-red-50 text-red-800" },
  erreur: { label: "Erreur", className: "bg-red-50 text-red-800" },
};

function LogCard() {
  const { data: logs = [], isLoading } = useQuery<ReadingLogEntry[]>({ queryKey: ["/api/invoice-reading/logs"] });

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <History className="w-5 h-5 text-blue-600" aria-hidden />
          Dernières factures traitées
        </CardTitle>
      </CardHeader>
      <CardContent>
        {isLoading ? (
          <p className="text-sm text-gray-600">Chargement…</p>
        ) : logs.length === 0 ? (
          <p className="text-sm text-gray-600">Aucune facture lue par LogiFlow pour l'instant.</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-sm">
              <thead>
                <tr className="text-left text-xs text-gray-500 border-b">
                  <th className="py-2 pr-3 font-medium">Date</th>
                  <th className="py-2 pr-3 font-medium">Magasin</th>
                  <th className="py-2 pr-3 font-medium">Fournisseur</th>
                  <th className="py-2 pr-3 font-medium">N° facture</th>
                  <th className="py-2 pr-3 font-medium text-right">TTC</th>
                  <th className="py-2 pr-3 font-medium">Résultat</th>
                  <th className="py-2 font-medium">Mail</th>
                </tr>
              </thead>
              <tbody>
                {logs.map((log) => {
                  const status = STATUS_LABELS[log.status] ?? { label: log.status, className: "bg-gray-100 text-gray-700" };
                  return (
                    <tr key={log.id} className="border-b border-gray-100 align-top">
                      <td className="py-2 pr-3 whitespace-nowrap text-gray-600">
                        {log.createdAt ? new Date(log.createdAt).toLocaleString("fr-FR", { dateStyle: "short", timeStyle: "short" }) : "—"}
                      </td>
                      <td className="py-2 pr-3">{log.groupName ?? "—"}</td>
                      <td className="py-2 pr-3">{log.supplierName ?? "—"}</td>
                      <td className="py-2 pr-3 font-medium">{log.fields?.reference ?? "—"}</td>
                      <td className="py-2 pr-3 text-right tabular-nums">
                        {log.fields?.amountTtc != null ? `${log.fields.amountTtc.toFixed(2)} €` : "—"}
                      </td>
                      <td className="py-2 pr-3">
                        <span className={cn("text-xs rounded-full px-2 py-0.5 whitespace-nowrap", status.className)}>{status.label}</span>
                        {log.errorMessage && <p className="text-xs text-gray-500 mt-1 max-w-xs">{log.errorMessage}</p>}
                      </td>
                      <td className="py-2 text-xs">
                        {log.mailStatus === "sent" && <span className="text-emerald-700">Envoyé à {log.mailTo}</span>}
                        {log.mailStatus === "failed" && <span className="text-red-700">Échec : {log.mailError}</span>}
                        {(!log.mailStatus || log.mailStatus === "skipped") && <span className="text-gray-400">—</span>}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </CardContent>
    </Card>
  );
}
