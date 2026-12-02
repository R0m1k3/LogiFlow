import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { ChevronDown, Loader2, Save, Send, Store } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useToast } from "@/hooks/use-toast";
import { apiRequest } from "@/lib/queryClient";
import { cn } from "@/lib/utils";

export interface StoreAccount {
  groupId: number;
  name: string;
  smtpEnabled: boolean;
  smtpHost: string | null;
  smtpPort: number | null;
  smtpSecure: boolean;
  smtpUser: string | null;
  hasPassword: boolean;
  smtpSenderEmail: string | null;
  smtpSenderName: string | null;
}

/** Serveur du compte général, proposé par défaut pour le compte d'un magasin */
export interface GeneralServer {
  enabled: boolean;
  host: string;
  port: string;
  secure: boolean;
  senderEmail: string;
}

/** Message lisible d'une erreur de apiRequest (« 400: {"message": …} ») */
function errorMessage(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  const json = text.replace(/^\d{3}:\s*/, "");
  try {
    const parsed = JSON.parse(json);
    if (parsed && typeof parsed.message === "string") return parsed.message;
  } catch {
    // texte brut
  }
  return json || "Erreur inconnue";
}

export default function StoreMailAccounts({ stores, general }: { stores: StoreAccount[]; general: GeneralServer }) {
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Store className="w-5 h-5 text-blue-600" />
          Compte d'envoi par magasin
        </CardTitle>
        <CardDescription>
          Chaque magasin peut envoyer depuis sa propre adresse : demandes de facture et de BL, inventaire du
          distributeur. Sans compte propre, il utilise le compte général ci-dessus.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {stores.length === 0 ? (
          <p className="text-sm text-gray-600">Aucun magasin.</p>
        ) : (
          stores.map((store) => <StoreRow key={store.groupId} store={store} general={general} />)
        )}
      </CardContent>
    </Card>
  );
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
}

const draftOf = (store: StoreAccount): Draft => ({
  smtpEnabled: store.smtpEnabled,
  smtpHost: store.smtpHost ?? "",
  smtpPort: store.smtpPort ? String(store.smtpPort) : "",
  smtpSecure: store.smtpSecure,
  smtpUser: store.smtpUser ?? "",
  smtpPassword: "",
  smtpSenderEmail: store.smtpSenderEmail ?? "",
  smtpSenderName: store.smtpSenderName ?? "",
});

function StoreRow({ store, general }: { store: StoreAccount; general: GeneralServer }) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState<Draft>(() => draftOf(store));
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testAddress, setTestAddress] = useState("");
  const update = (patch: Partial<Draft>) => setDraft((previous) => ({ ...previous, ...patch }));

  // Adresse réellement utilisée aujourd'hui (réglages enregistrés)
  const current = store.smtpEnabled
    ? { label: "Compte du magasin", address: store.smtpSenderEmail }
    : { label: "Compte général", address: general.enabled ? general.senderEmail : null };

  // Passage au compte du magasin : serveur du compte général proposé s'il n'y en a pas
  const choose = (own: boolean) => {
    if (own && !draft.smtpHost) {
      update({ smtpEnabled: true, smtpHost: general.host, smtpPort: general.port, smtpSecure: general.secure });
    } else {
      update({ smtpEnabled: own });
    }
  };

  const save = async (silent = false) => {
    setSaving(true);
    try {
      const result = await apiRequest(`/api/supplier-mail-settings/stores/${store.groupId}`, "PUT", {
        ...draft,
        // Identifiant vide : l'adresse d'expédition (cas le plus courant)
        smtpUser: draft.smtpUser || (draft.smtpEnabled ? draft.smtpSenderEmail : ""),
        smtpPort: draft.smtpPort ? Number(draft.smtpPort) : null,
      });
      setDraft(draftOf(result.store));
      await queryClient.invalidateQueries({ queryKey: ["/api/supplier-mail-settings"] });
      if (!silent) toast({ title: `${store.name} enregistré`, description: result.store.smtpEnabled ? "Compte du magasin activé." : "Le magasin utilise le compte général." });
      return true;
    } catch (error) {
      toast({ title: "Enregistrement impossible", description: errorMessage(error), variant: "destructive" });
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
      const result = await apiRequest(`/api/supplier-mail-settings/stores/${store.groupId}/test`, "POST", { to: testAddress });
      toast({ title: "Mail de test envoyé", description: result?.message });
    } catch (error) {
      toast({ title: "Envoi impossible", description: errorMessage(error), variant: "destructive" });
    } finally {
      setTesting(false);
    }
  };

  const id = (field: string) => `store-${store.groupId}-${field}`;

  return (
    <div className="rounded-lg border border-gray-200">
      <button
        type="button"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
        className="w-full flex items-center gap-3 px-4 py-3 text-left rounded-lg hover:bg-gray-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
      >
        <span className="font-medium text-gray-900 min-w-0 truncate">{store.name}</span>
        <span
          className={cn(
            "text-xs rounded-full px-2 py-0.5 shrink-0",
            store.smtpEnabled ? "bg-blue-50 text-blue-800" : "bg-gray-100 text-gray-700",
          )}
        >
          {current.label}
        </span>
        <span className="text-sm text-gray-600 truncate ml-auto">{current.address ?? "aucune adresse : envoi impossible"}</span>
        <ChevronDown className={cn("w-4 h-4 text-gray-500 shrink-0 transition-transform", open && "rotate-180")} aria-hidden />
      </button>

      {open && (
        <div className="border-t border-gray-100 px-4 py-4 space-y-4">
          <div role="radiogroup" aria-label={`Compte d'envoi de ${store.name}`} className="inline-flex rounded-lg border border-gray-200 bg-gray-50 p-1">
            {([
              [false, "Compte général"],
              [true, "Compte du magasin"],
            ] as const).map(([own, label]) => (
              <button
                key={label}
                type="button"
                role="radio"
                aria-checked={draft.smtpEnabled === own}
                onClick={() => choose(own)}
                className={cn(
                  "rounded-md px-3 py-1.5 text-sm font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500",
                  draft.smtpEnabled === own ? "bg-white text-gray-900 shadow-sm" : "text-gray-600 hover:text-gray-900",
                )}
              >
                {label}
              </button>
            ))}
          </div>

          {draft.smtpEnabled ? (
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor={id("sender")}>Adresse d'expédition</Label>
                <Input id={id("sender")} type="email" value={draft.smtpSenderEmail} onChange={(e) => update({ smtpSenderEmail: e.target.value })} placeholder="magasin@exemple.fr" />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor={id("name")}>Nom affiché</Label>
                <Input id={id("name")} value={draft.smtpSenderName} onChange={(e) => update({ smtpSenderName: e.target.value })} placeholder={store.name} />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor={id("user")}>Identifiant</Label>
                <Input id={id("user")} autoComplete="off" value={draft.smtpUser} onChange={(e) => update({ smtpUser: e.target.value })} placeholder={draft.smtpSenderEmail || "Adresse d'expédition si vide"} />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor={id("password")}>Mot de passe</Label>
                <Input
                  id={id("password")}
                  type="password"
                  autoComplete="new-password"
                  value={draft.smtpPassword}
                  onChange={(e) => update({ smtpPassword: e.target.value })}
                  placeholder={store.hasPassword ? "Enregistré : laisser vide pour le garder" : ""}
                />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor={id("host")}>Serveur SMTP</Label>
                <Input id={id("host")} value={draft.smtpHost} onChange={(e) => update({ smtpHost: e.target.value })} placeholder={general.host || "smtp.office365.com"} />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor={id("port")}>Port</Label>
                <Input id={id("port")} inputMode="numeric" value={draft.smtpPort} onChange={(e) => update({ smtpPort: e.target.value.replace(/\D/g, "") })} placeholder="587" />
              </div>
              <label className="flex items-center gap-3 cursor-pointer sm:col-span-2 w-fit">
                <Switch checked={draft.smtpSecure} onCheckedChange={(checked) => update({ smtpSecure: checked })} />
                <span className="text-sm text-gray-700">Connexion chiffrée dès le départ (SSL, port 465)</span>
              </label>
              <p className="text-xs text-gray-500 sm:col-span-2">
                Serveur et port repris du compte général : si les deux adresses sont chez le même hébergeur, seuls
                l'adresse et le mot de passe changent.
              </p>
            </div>
          ) : (
            <p className="text-sm text-gray-600">
              Les mails de {store.name} partent du compte général
              {general.enabled && general.senderEmail ? ` (${general.senderEmail})` : ", qui n'est pas encore activé"}.
            </p>
          )}

          <div className="flex flex-wrap items-center gap-2 pt-1">
            <Button type="button" onClick={() => save()} disabled={saving} className="bg-primary hover:bg-blue-700 text-white">
              {saving ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <Save className="w-4 h-4 mr-2" aria-hidden />}
              Enregistrer
            </Button>
            <div className="flex items-center gap-2 ml-auto w-full sm:w-auto">
              <Input
                type="email"
                value={testAddress}
                onChange={(e) => setTestAddress(e.target.value)}
                placeholder="Adresse du test"
                aria-label={`Adresse qui reçoit le mail de test de ${store.name}`}
                className="sm:w-56"
              />
              <Button type="button" variant="outline" onClick={sendTest} disabled={testing || saving}>
                {testing ? <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden /> : <Send className="w-4 h-4 mr-2" aria-hidden />}
                Mail de test
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
