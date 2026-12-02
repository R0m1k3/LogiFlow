import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Switch } from "@/components/ui/switch";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useToast } from "@/hooks/use-toast";
import { apiRequest } from "@/lib/queryClient";
import StoreMailAccounts, { type StoreAccount } from "@/components/mail/StoreMailAccounts";
import {
  Bold,
  FileSpreadsheet,
  FileText,
  ImagePlus,
  Italic,
  Link2,
  Loader2,
  Mail,
  PenLine,
  RemoveFormatting,
  RotateCcw,
  Save,
  Send,
  Server,
  Underline,
} from "lucide-react";

type DocumentType = "invoice" | "bl";

interface Template {
  subject: string;
  body: string;
}

interface Placeholder {
  name: string;
  description: string;
}

interface SettingsResponse {
  settings: {
    smtpEnabled: boolean;
    smtpHost: string | null;
    smtpPort: number | null;
    smtpSecure: boolean;
    smtpUser: string | null;
    hasPassword: boolean;
    smtpSenderEmail: string | null;
    smtpSenderName: string | null;
    invoiceSubject: string | null;
    invoiceBody: string | null;
    blSubject: string | null;
    blBody: string | null;
    signatureHtml: string | null;
  };
  stores: StoreAccount[];
  defaults: Record<DocumentType, Template>;
  placeholders: Placeholder[];
}

interface Draft {
  smtpEnabled: boolean;
  smtpHost: string;
  smtpPort: string;
  smtpSecure: boolean;
  smtpUser: string;
  smtpPassword: string;
  smtpSenderEmail: string;
  smtpSenderName: string;
  invoiceSubject: string;
  invoiceBody: string;
  blSubject: string;
  blBody: string;
  signatureHtml: string;
}

const SIGNATURE_VARIABLES = ["utilisateur", "magasin", "adresse", "telephone", "email"];
const TEMPLATE_VARIABLES = [
  "fournisseur",
  "magasin",
  "livraison",
  "date_livraison",
  "numero_bl",
  "montant_bl",
  "reference_facture",
  "details",
  "utilisateur",
];

/** Image réduite (480 px de large au plus) en data URI, pour garder le mail léger */
async function imageToDataUri(file: File): Promise<string> {
  const original = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(new Error("Lecture de l'image impossible"));
    reader.readAsDataURL(file);
  });
  if (file.type === "image/gif" || file.type === "image/svg+xml") return original;

  const image = await new Promise<HTMLImageElement>((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Image illisible"));
    img.src = original;
  });
  const maxWidth = 480;
  if (image.width <= maxWidth && file.size < 300_000) return original;
  const scale = Math.min(1, maxWidth / image.width);
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(image.width * scale);
  canvas.height = Math.round(image.height * scale);
  canvas.getContext("2d")?.drawImage(image, 0, 0, canvas.width, canvas.height);
  return file.type === "image/png" ? canvas.toDataURL("image/png") : canvas.toDataURL("image/jpeg", 0.88);
}

function toDraft(data: SettingsResponse): Draft {
  const s = data.settings;
  return {
    smtpEnabled: s.smtpEnabled,
    smtpHost: s.smtpHost || "",
    smtpPort: s.smtpPort ? String(s.smtpPort) : "",
    smtpSecure: s.smtpSecure,
    smtpUser: s.smtpUser || "",
    smtpPassword: "",
    smtpSenderEmail: s.smtpSenderEmail || "",
    smtpSenderName: s.smtpSenderName || "",
    invoiceSubject: s.invoiceSubject || data.defaults.invoice.subject,
    invoiceBody: s.invoiceBody || data.defaults.invoice.body,
    blSubject: s.blSubject || data.defaults.bl.subject,
    blBody: s.blBody || data.defaults.bl.body,
    signatureHtml: s.signatureHtml || "",
  };
}

export default function SupplierMailSettings() {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const { data, isLoading } = useQuery<SettingsResponse>({ queryKey: ["/api/supplier-mail-settings"] });

  const [draft, setDraft] = useState<Draft | null>(null);
  const [documentType, setDocumentType] = useState<DocumentType>("invoice");
  const [preview, setPreview] = useState<{ subject: string; html: string } | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testAddress, setTestAddress] = useState("");

  const subjectRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const lastFieldRef = useRef<"subject" | "body">("body");
  const signatureRef = useRef<HTMLDivElement>(null);
  const imageInputRef = useRef<HTMLInputElement>(null);

  // Brouillon initialisé une fois, quand les réglages arrivent
  useEffect(() => {
    if (data && !draft) {
      const initial = toDraft(data);
      setDraft(initial);
      if (signatureRef.current) signatureRef.current.innerHTML = initial.signatureHtml;
    }
  }, [data, draft]);

  useEffect(() => {
    if (draft && signatureRef.current && signatureRef.current.innerHTML === "" && draft.signatureHtml) {
      signatureRef.current.innerHTML = draft.signatureHtml;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [draft === null]);

  const update = (patch: Partial<Draft>) => setDraft(prev => (prev ? { ...prev, ...patch } : prev));

  const subjectKey = documentType === "invoice" ? "invoiceSubject" : "blSubject";
  const bodyKey = documentType === "invoice" ? "invoiceBody" : "blBody";

  // Aperçu du modèle affiché, rafraîchi après une courte pause de saisie
  useEffect(() => {
    if (!draft) return;
    const timer = setTimeout(async () => {
      try {
        const result = await apiRequest("/api/supplier-mail-settings/preview", "POST", {
          documentType,
          invoiceSubject: draft.invoiceSubject,
          invoiceBody: draft.invoiceBody,
          blSubject: draft.blSubject,
          blBody: draft.blBody,
          signatureHtml: draft.signatureHtml,
          smtpSenderEmail: draft.smtpSenderEmail,
        });
        setPreview(result);
        setPreviewError(null);
      } catch (error: any) {
        setPreviewError(error?.message || "Aperçu indisponible");
      }
    }, 400);
    return () => clearTimeout(timer);
  }, [
    documentType,
    draft?.invoiceSubject,
    draft?.invoiceBody,
    draft?.blSubject,
    draft?.blBody,
    draft?.signatureHtml,
    draft?.smtpSenderEmail,
  ]);

  const insertVariable = (name: string) => {
    if (!draft) return;
    const token = `{${name}}`;
    const field = lastFieldRef.current;
    const element = field === "subject" ? subjectRef.current : bodyRef.current;
    const key = field === "subject" ? subjectKey : bodyKey;
    const value = draft[key];
    const start = element?.selectionStart ?? value.length;
    const end = element?.selectionEnd ?? value.length;
    update({ [key]: value.slice(0, start) + token + value.slice(end) } as Partial<Draft>);
    requestAnimationFrame(() => {
      element?.focus();
      element?.setSelectionRange(start + token.length, start + token.length);
    });
  };

  const resetTemplate = () => {
    if (!data) return;
    update({
      [subjectKey]: data.defaults[documentType].subject,
      [bodyKey]: data.defaults[documentType].body,
    } as Partial<Draft>);
  };

  // ---------- Signature ----------

  const syncSignature = () => update({ signatureHtml: signatureRef.current?.innerHTML || "" });

  const format = (command: string, value?: string) => {
    signatureRef.current?.focus();
    document.execCommand(command, false, value);
    syncSignature();
  };

  const insertLink = () => {
    const url = window.prompt("Adresse du lien (https://… ou mailto:…)");
    if (url) format("createLink", url);
  };

  const insertImage = async (file: File) => {
    if (!file.type.startsWith("image/")) {
      toast({ title: "Fichier refusé", description: "Choisissez une image (PNG, JPG, GIF).", variant: "destructive" });
      return;
    }
    try {
      const uri = await imageToDataUri(file);
      if (uri.length > 1_500_000) {
        toast({ title: "Image trop lourde", description: "Utilisez une image plus petite (1 Mo au plus).", variant: "destructive" });
        return;
      }
      format("insertHTML", `<img src="${uri}" alt="" style="max-width:240px;height:auto;">`);
    } catch (error: any) {
      toast({ title: "Image refusée", description: error?.message, variant: "destructive" });
    }
  };

  const handleSignaturePaste = (event: React.ClipboardEvent<HTMLDivElement>) => {
    const image = Array.from(event.clipboardData.files).find(file => file.type.startsWith("image/"));
    if (image) {
      event.preventDefault();
      insertImage(image);
    }
  };

  // ---------- Enregistrement et test ----------

  const payload = () => ({
    ...draft,
    smtpPort: draft?.smtpPort ? Number(draft.smtpPort) : null,
    // Un modèle identique au texte par défaut reste « par défaut » (suivra ses évolutions)
    invoiceSubject: draft?.invoiceSubject === data?.defaults.invoice.subject ? null : draft?.invoiceSubject,
    invoiceBody: draft?.invoiceBody === data?.defaults.invoice.body ? null : draft?.invoiceBody,
    blSubject: draft?.blSubject === data?.defaults.bl.subject ? null : draft?.blSubject,
    blBody: draft?.blBody === data?.defaults.bl.body ? null : draft?.blBody,
  });

  const save = async (silent = false) => {
    setSaving(true);
    try {
      await apiRequest("/api/supplier-mail-settings", "PUT", payload());
      update({ smtpPassword: "" });
      await queryClient.invalidateQueries({ queryKey: ["/api/supplier-mail-settings"] });
      if (!silent) toast({ title: "Paramètres enregistrés", description: "Les prochains mails utiliseront ces réglages." });
      return true;
    } catch (error: any) {
      toast({ title: "Enregistrement impossible", description: error?.message, variant: "destructive" });
      return false;
    } finally {
      setSaving(false);
    }
  };

  const sendTest = async () => {
    if (!testAddress.includes("@")) {
      toast({ title: "Adresse manquante", description: "Indiquez l'adresse qui recevra le mail de test.", variant: "destructive" });
      return;
    }
    setTesting(true);
    try {
      if (!(await save(true))) return;
      const result = await apiRequest("/api/supplier-mail-settings/test", "POST", { to: testAddress, documentType });
      toast({ title: "Mail de test envoyé", description: result?.message });
    } catch (error: any) {
      toast({ title: "Envoi impossible", description: error?.message, variant: "destructive" });
    } finally {
      setTesting(false);
    }
  };

  if (isLoading || !draft || !data) {
    return (
      <div className="flex items-center justify-center h-64 text-gray-500">
        <Loader2 className="w-5 h-5 animate-spin mr-2" />
        Chargement des paramètres de mail…
      </div>
    );
  }

  const descriptions = new Map(data.placeholders.map(p => [p.name, p.description]));

  return (
    <div className="h-full overflow-y-auto space-y-6 pb-24">
      {/* Compte d'envoi */}
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <Server className="w-5 h-5 text-blue-600" />
            Compte d'envoi général
          </CardTitle>
          <CardDescription>
            Compte utilisé par les magasins qui n'ont pas leur propre compte (section suivante), pour les demandes
            de facture et de BL comme pour l'inventaire du distributeur.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-5">
          <label className="flex items-center gap-3 cursor-pointer w-fit">
            <Switch checked={draft.smtpEnabled} onCheckedChange={checked => update({ smtpEnabled: checked })} />
            <span className="text-sm font-medium text-gray-900">Envoyer les mails depuis l'application</span>
          </label>

          <fieldset disabled={!draft.smtpEnabled} className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4 disabled:opacity-60">
            <div className="space-y-1.5 sm:col-span-2 lg:col-span-3">
              <Label htmlFor="mail-host">Serveur SMTP</Label>
              <Input id="mail-host" value={draft.smtpHost} onChange={e => update({ smtpHost: e.target.value })} placeholder="smtp.office365.com" />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="mail-port">Port</Label>
              <Input id="mail-port" inputMode="numeric" value={draft.smtpPort} onChange={e => update({ smtpPort: e.target.value.replace(/\D/g, "") })} placeholder="587" />
            </div>
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="mail-user">Identifiant</Label>
              <Input id="mail-user" autoComplete="off" value={draft.smtpUser} onChange={e => update({ smtpUser: e.target.value })} placeholder="compta@magasin.fr" />
            </div>
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="mail-password">Mot de passe</Label>
              <Input
                id="mail-password"
                type="password"
                autoComplete="new-password"
                value={draft.smtpPassword}
                onChange={e => update({ smtpPassword: e.target.value })}
                placeholder={data.settings.hasPassword ? "Enregistré : laisser vide pour le garder" : ""}
              />
            </div>
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="mail-sender">Adresse d'expédition</Label>
              <Input id="mail-sender" type="email" value={draft.smtpSenderEmail} onChange={e => update({ smtpSenderEmail: e.target.value })} placeholder="compta@magasin.fr" />
            </div>
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="mail-sender-name">Nom affiché</Label>
              <Input id="mail-sender-name" value={draft.smtpSenderName} onChange={e => update({ smtpSenderName: e.target.value })} placeholder="Nom du magasin si vide" />
            </div>
            <label className="flex items-center gap-3 cursor-pointer sm:col-span-2 lg:col-span-4 w-fit">
              <Switch checked={draft.smtpSecure} onCheckedChange={checked => update({ smtpSecure: checked })} />
              <span className="text-sm text-gray-700">Connexion chiffrée dès le départ (SSL, port 465). Sinon STARTTLS si le serveur le propose.</span>
            </label>
          </fieldset>
        </CardContent>
      </Card>

      <StoreMailAccounts
        stores={data.stores ?? []}
        general={{
          enabled: data.settings.smtpEnabled,
          host: data.settings.smtpHost ?? "",
          port: data.settings.smtpPort ? String(data.settings.smtpPort) : "",
          secure: data.settings.smtpSecure,
          senderEmail: data.settings.smtpSenderEmail ?? "",
        }}
      />

      {/* Modèles */}
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <Mail className="w-5 h-5 text-blue-600" />
            Modèles de mail
          </CardTitle>
          <CardDescription>
            Un mail pour demander la facture, un autre pour le bon de livraison. Les variables entre accolades
            sont remplacées par les informations de la livraison.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-5">
          <div role="tablist" aria-label="Modèle affiché" className="inline-flex rounded-lg border border-gray-200 bg-gray-50 p-1">
            {([
              ["invoice", "Demande de facture", FileText],
              ["bl", "Demande de BL", FileSpreadsheet],
            ] as const).map(([value, label, Icon]) => (
              <button
                key={value}
                role="tab"
                aria-selected={documentType === value}
                onClick={() => setDocumentType(value)}
                className={`flex items-center gap-2 rounded-md px-3 py-1.5 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 ${
                  documentType === value ? "bg-white text-gray-900 shadow-sm" : "text-gray-600 hover:text-gray-900"
                }`}
              >
                <Icon className="w-4 h-4" />
                {label}
              </button>
            ))}
          </div>

          <div className="grid gap-6 xl:grid-cols-2">
            <div className="space-y-4">
              <div className="space-y-1.5">
                <Label htmlFor="mail-subject">Objet</Label>
                <Input
                  id="mail-subject"
                  ref={subjectRef}
                  value={draft[subjectKey]}
                  onFocus={() => (lastFieldRef.current = "subject")}
                  onChange={e => update({ [subjectKey]: e.target.value } as Partial<Draft>)}
                />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="mail-body">Texte du mail</Label>
                <Textarea
                  id="mail-body"
                  ref={bodyRef}
                  rows={13}
                  className="font-normal leading-relaxed"
                  value={draft[bodyKey]}
                  onFocus={() => (lastFieldRef.current = "body")}
                  onChange={e => update({ [bodyKey]: e.target.value } as Partial<Draft>)}
                />
                <p className="text-xs text-gray-500">
                  La signature est ajoutée à la fin. Laissez une ligne vide entre deux paragraphes.
                </p>
              </div>
              <div className="space-y-2">
                <p className="text-sm font-medium text-gray-700">Insérer une variable</p>
                <div className="flex flex-wrap gap-1.5">
                  {TEMPLATE_VARIABLES.map(name => (
                    <button
                      key={name}
                      type="button"
                      onMouseDown={e => e.preventDefault()}
                      onClick={() => insertVariable(name)}
                      title={descriptions.get(name)}
                      className="rounded-md border border-gray-200 bg-white px-2 py-1 font-mono text-xs text-gray-700 hover:border-blue-300 hover:bg-blue-50 hover:text-blue-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
                    >
                      {`{${name}}`}
                    </button>
                  ))}
                </div>
              </div>
              <Button type="button" variant="ghost" size="sm" onClick={resetTemplate} className="text-gray-600 -ml-2">
                <RotateCcw className="w-4 h-4 mr-2" />
                Revenir au texte par défaut
              </Button>
            </div>

            <div className="space-y-1.5 min-w-0">
              <p className="text-sm font-medium text-gray-700">Aperçu avec une livraison d'exemple</p>
              <div className="rounded-lg border border-gray-200 bg-white overflow-hidden">
                <div className="border-b border-gray-100 bg-gray-50 px-4 py-2.5 text-sm">
                  <span className="text-gray-500">Objet : </span>
                  <span className="font-medium text-gray-900 break-words">{preview?.subject || "…"}</span>
                </div>
                {previewError ? (
                  <p className="p-4 text-sm text-red-600">{previewError}</p>
                ) : (
                  <iframe
                    title="Aperçu du mail"
                    sandbox=""
                    srcDoc={`<!doctype html><html><body style="margin:16px;">${preview?.html || ""}</body></html>`}
                    className="block w-full h-[460px] bg-white"
                  />
                )}
              </div>
            </div>
          </div>
        </CardContent>
      </Card>

      {/* Signature */}
      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            <PenLine className="w-5 h-5 text-blue-600" />
            Signature
          </CardTitle>
          <CardDescription>
            Ajoutée sous les deux mails. Texte mis en forme, liens et images (logo, bannière) : collez une image
            ou utilisez le bouton. Vide : la signature reprend le nom, l'adresse, le téléphone et le logo du magasin.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="rounded-lg border border-gray-200 focus-within:border-blue-400 focus-within:ring-2 focus-within:ring-blue-100">
            <div className="flex flex-wrap items-center gap-1 border-b border-gray-100 bg-gray-50 px-2 py-1.5">
              {[
                { icon: Bold, label: "Gras", action: () => format("bold") },
                { icon: Italic, label: "Italique", action: () => format("italic") },
                { icon: Underline, label: "Souligné", action: () => format("underline") },
                { icon: Link2, label: "Lien", action: insertLink },
                { icon: ImagePlus, label: "Image", action: () => imageInputRef.current?.click() },
                { icon: RemoveFormatting, label: "Effacer la mise en forme", action: () => format("removeFormat") },
              ].map(({ icon: Icon, label, action }) => (
                <button
                  key={label}
                  type="button"
                  title={label}
                  aria-label={label}
                  onMouseDown={e => e.preventDefault()}
                  onClick={action}
                  className="rounded p-1.5 text-gray-600 hover:bg-white hover:text-gray-900 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
                >
                  <Icon className="w-4 h-4" />
                </button>
              ))}
              <label className="ml-1 flex items-center gap-1.5 text-xs text-gray-600" title="Couleur du texte">
                <span>Couleur</span>
                <input
                  type="color"
                  defaultValue="#1f2937"
                  onMouseDown={e => e.stopPropagation()}
                  onChange={e => format("foreColor", e.target.value)}
                  className="h-6 w-6 cursor-pointer rounded border border-gray-200 bg-white p-0"
                />
              </label>
              <input
                ref={imageInputRef}
                type="file"
                accept="image/*"
                className="hidden"
                onChange={e => {
                  const file = e.target.files?.[0];
                  if (file) insertImage(file);
                  e.target.value = "";
                }}
              />
            </div>
            <div
              ref={signatureRef}
              contentEditable
              suppressContentEditableWarning
              role="textbox"
              aria-multiline="true"
              aria-label="Signature du mail"
              onInput={syncSignature}
              onBlur={syncSignature}
              onPaste={handleSignaturePaste}
              data-placeholder="Cordialement, {utilisateur} — {magasin}"
              className="min-h-[140px] px-4 py-3 text-sm text-gray-800 leading-relaxed focus:outline-none [&_img]:inline-block [&_img]:max-w-full [&_a]:text-blue-600 [&_a]:underline empty:before:content-[attr(data-placeholder)] empty:before:text-gray-400"
            />
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-xs text-gray-500 mr-1">Variables :</span>
            {SIGNATURE_VARIABLES.map(name => (
              <button
                key={name}
                type="button"
                title={descriptions.get(name)}
                onMouseDown={e => e.preventDefault()}
                onClick={() => format("insertText", `{${name}}`)}
                className="rounded-md border border-gray-200 bg-white px-2 py-1 font-mono text-xs text-gray-700 hover:border-blue-300 hover:bg-blue-50 hover:text-blue-700"
              >
                {`{${name}}`}
              </button>
            ))}
          </div>
        </CardContent>
      </Card>

      {/* Actions */}
      <div className="sticky bottom-0 -mx-6 border-t border-gray-200 bg-white/95 px-6 py-3 backdrop-blur supports-[backdrop-filter]:bg-white/80">
        <div className="flex flex-wrap items-center gap-3">
          <Button onClick={() => save()} disabled={saving || testing}>
            {saving && !testing ? <Loader2 className="w-4 h-4 mr-2 animate-spin" /> : <Save className="w-4 h-4 mr-2" />}
            Enregistrer
          </Button>
          <div className="flex items-center gap-2 ml-auto">
            <Label htmlFor="mail-test" className="sr-only">Adresse du mail de test</Label>
            <Input
              id="mail-test"
              type="email"
              value={testAddress}
              onChange={e => setTestAddress(e.target.value)}
              placeholder="Adresse du mail de test"
              className="w-64"
            />
            <Button variant="outline" onClick={sendTest} disabled={testing || saving || !draft.smtpEnabled}>
              {testing ? <Loader2 className="w-4 h-4 mr-2 animate-spin" /> : <Send className="w-4 h-4 mr-2" />}
              Envoyer un test ({documentType === "invoice" ? "facture" : "BL"})
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
