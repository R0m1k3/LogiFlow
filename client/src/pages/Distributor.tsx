import { useEffect, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { format } from "date-fns";
import { fr } from "date-fns/locale";
import {
  AlertTriangle,
  CheckCircle2,
  History,
  Loader2,
  Mail,
  Minus,
  Plus,
  RotateCcw,
  Send,
  Settings2,
  Grid3x3,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Badge } from "@/components/ui/badge";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { useToast } from "@/hooks/use-toast";
import { useStore } from "@/contexts/StoreContext";
import { usePhoneMode } from "@/hooks/use-phone-mode";
import { apiRequest } from "@/lib/queryClient";
import { cn } from "@/lib/utils";
import DistributorSettings from "@/components/distributor/DistributorSettings";
import {
  type Inventory,
  type Machine,
  type MachinesResponse,
  KIND_LABELS,
  KIND_SWATCH,
  errorMessage,
  shelvesOf,
} from "@/components/distributor/types";

interface Draft {
  units: Record<string, number>;
  stock: Record<number, number>;
  note: string;
}

interface Preview {
  subject: string;
  html: string;
  to: string;
  cc: string | null;
  from: string | null;
}

const draftKey = (machineId: number) => `logiflow-distributor-draft-${machineId}`;

function readDraft(machineId: number): Draft | null {
  try {
    const raw = localStorage.getItem(draftKey(machineId));
    return raw ? (JSON.parse(raw) as Draft) : null;
  } catch {
    return null;
  }
}

/** Saisie de départ : dernier inventaire envoyé (casiers encore présents), sinon vide */
function draftFrom(machine: Machine, last: Inventory | undefined): Draft {
  const units: Record<string, number> = {};
  for (const slot of machine.slots) {
    const previous = last?.lines.find((line) => line.code === slot.code);
    units[slot.code] = previous ? Math.min(previous.units, slot.capacity) : 0;
  }
  const stock: Record<number, number> = {};
  for (const shelf of shelvesOf(machine.slots)) {
    stock[shelf] = last?.shelfStock.find((entry) => entry.shelf === shelf)?.stock ?? 0;
  }
  return { units, stock, note: "" };
}

function formatDate(value: string | null): string {
  if (!value) return "";
  return format(new Date(value), "EEEE d MMMM yyyy 'à' HH:mm", { locale: fr });
}

export default function Distributor() {
  const { stores, selectedStoreId } = useStore();

  const { data, isLoading } = useQuery<MachinesResponse>({
    queryKey: ["/api/distributors"],
  });
  const machines = data?.machines ?? [];

  // Magasin affiché : celui choisi dans l'en-tête, sinon le premier qui a un distributeur
  const [groupId, setGroupId] = useState<number | null>(null);
  useEffect(() => {
    if (groupId !== null || !data) return;
    const preferred =
      (selectedStoreId && (machines.some((m) => m.groupId === selectedStoreId) || data.canManage)
        ? selectedStoreId
        : null) ??
      machines[0]?.groupId ??
      stores[0]?.id ??
      null;
    setGroupId(preferred);
  }, [data, groupId, machines, selectedStoreId, stores]);

  const machine = machines.find((m) => m.groupId === groupId);
  const storeChoices = data?.canManage
    ? stores
    : stores.filter((store) => machines.some((m) => m.groupId === store.id));

  return (
    <div className="p-1 sm:p-6 space-y-6">
      <div className="flex flex-col sm:flex-row sm:items-end sm:justify-between gap-4">
        <div>
          <h2 className="text-2xl font-semibold text-gray-900 flex items-center">
            <Grid3x3 className="w-6 h-6 mr-3 text-blue-600" aria-hidden />
            Distributeur
          </h2>
          <p className="text-gray-600 mt-1">
            {machine
              ? `${machine.name} · inventaire après réassort, envoyé à ${machine.recipientEmail}`
              : "Inventaire après réassort, casier par casier"}
          </p>
        </div>
        {storeChoices.length > 1 && (
          <div className="sm:w-60">
            <Label htmlFor="distributor-store" className="sr-only">
              Magasin
            </Label>
            <Select value={groupId ? String(groupId) : undefined} onValueChange={(value) => setGroupId(Number(value))}>
              <SelectTrigger id="distributor-store" className="bg-white">
                <SelectValue placeholder="Magasin" />
              </SelectTrigger>
              <SelectContent>
                {storeChoices.map((store) => (
                  <SelectItem key={store.id} value={String(store.id)}>
                    {store.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
      </div>

      {isLoading ? (
        <div className="flex items-center justify-center py-16 text-gray-500">
          <Loader2 className="w-5 h-5 mr-2 animate-spin" aria-hidden />
          Chargement…
        </div>
      ) : (
        <Tabs defaultValue="inventory" className="space-y-6">
          <TabsList>
            <TabsTrigger value="inventory" className="gap-2">
              <Grid3x3 className="w-4 h-4" aria-hidden />
              Inventaire
            </TabsTrigger>
            <TabsTrigger value="history" className="gap-2" disabled={!machine}>
              <History className="w-4 h-4" aria-hidden />
              Historique
            </TabsTrigger>
            {data?.canManage && (
              <TabsTrigger value="settings" className="gap-2">
                <Settings2 className="w-4 h-4" aria-hidden />
                Réglages
              </TabsTrigger>
            )}
          </TabsList>

          <TabsContent value="inventory">
            {machine ? (
              <InventoryForm key={machine.id} machine={machine} canSend={data?.canSend ?? false} />
            ) : (
              <NoMachine canManage={data?.canManage ?? false} storeName={stores.find((s) => s.id === groupId)?.name} />
            )}
          </TabsContent>

          <TabsContent value="history">{machine && <HistoryList machine={machine} canSend={data?.canSend ?? false} />}</TabsContent>

          {data?.canManage && (
            <TabsContent value="settings">
              {groupId ? (
                <DistributorSettings
                  key={groupId}
                  groupId={groupId}
                  storeName={stores.find((s) => s.id === groupId)?.name ?? `Magasin ${groupId}`}
                  machine={machine}
                />
              ) : (
                <p className="text-gray-600">Choisissez un magasin.</p>
              )}
            </TabsContent>
          )}
        </Tabs>
      )}
    </div>
  );
}

function NoMachine({ canManage, storeName }: { canManage: boolean; storeName?: string }) {
  return (
    <div className="rounded-lg border border-dashed border-gray-300 bg-white px-6 py-12 text-center max-w-xl">
      <Grid3x3 className="w-10 h-10 text-gray-400 mx-auto mb-3" aria-hidden />
      <p className="font-medium text-gray-900">
        {storeName ? `Pas encore de distributeur pour ${storeName}` : "Aucun distributeur"}
      </p>
      <p className="text-sm text-gray-600 mt-1">
        {canManage
          ? "Créez-le dans l'onglet Réglages : le modèle du guide KS Distribution remplit les 21 casiers en un clic."
          : "Un administrateur doit d'abord le créer."}
      </p>
    </div>
  );
}

// ---------- Saisie ----------

function InventoryForm({ machine, canSend }: { machine: Machine; canSend: boolean }) {
  const { toast } = useToast();
  const { isPhoneMode } = usePhoneMode();
  const queryClient = useQueryClient();
  const historyKey = [`/api/distributors/${machine.id}/inventories`];
  const { data: history, isLoading: historyLoading } = useQuery<Inventory[]>({ queryKey: historyKey });
  const last = history?.[0];

  const [draft, setDraft] = useState<Draft | null>(() => readDraft(machine.id));
  const [fromDraft, setFromDraft] = useState(() => readDraft(machine.id) !== null);

  // Sans brouillon : on repart du dernier inventaire dès qu'il est chargé
  useEffect(() => {
    if (draft === null && !historyLoading) setDraft(draftFrom(machine, last));
  }, [draft, historyLoading, last, machine]);

  // Brouillon gardé sur l'appareil tant qu'il n'est pas envoyé
  const update = (next: Draft) => {
    setDraft(next);
    setFromDraft(true);
    localStorage.setItem(draftKey(machine.id), JSON.stringify(next));
  };

  const shelves = useMemo(() => shelvesOf(machine.slots), [machine.slots]);
  const [preview, setPreview] = useState<Preview | null>(null);

  const payload = () => ({
    lines: machine.slots.map((slot) => ({ code: slot.code, units: draft?.units[slot.code] ?? 0 })),
    shelfStock: shelves.map((shelf) => ({ shelf, stock: draft?.stock[shelf] ?? 0 })),
    note: draft?.note ?? "",
  });

  const previewMutation = useMutation({
    mutationFn: () => apiRequest(`/api/distributors/${machine.id}/inventories/preview`, "POST", payload()),
    onSuccess: (result: Preview) => setPreview(result),
    onError: (error) => toast({ title: "Aperçu impossible", description: errorMessage(error), variant: "destructive" }),
  });

  const sendMutation = useMutation({
    mutationFn: () => apiRequest(`/api/distributors/${machine.id}/inventories`, "POST", payload()),
    onSuccess: (result: { success: boolean; message: string }) => {
      queryClient.invalidateQueries({ queryKey: historyKey });
      setPreview(null);
      if (result.success) {
        localStorage.removeItem(draftKey(machine.id));
        setFromDraft(false);
        toast({ title: "Inventaire envoyé", description: result.message });
      } else {
        toast({
          title: "Mail non envoyé",
          description: `${result.message}. L'inventaire est gardé : renvoyez-le depuis l'historique.`,
          variant: "destructive",
        });
      }
    },
    onError: (error) => toast({ title: "Envoi impossible", description: errorMessage(error), variant: "destructive" }),
  });

  if (!draft) {
    return (
      <div className="flex items-center text-gray-500 py-10">
        <Loader2 className="w-5 h-5 mr-2 animate-spin" aria-hidden />
        Chargement du dernier inventaire…
      </div>
    );
  }

  const setUnits = (code: string, value: number, capacity: number) =>
    update({ ...draft, units: { ...draft.units, [code]: Math.max(0, Math.min(capacity, Math.round(value) || 0)) } });
  const setStock = (shelf: number, value: number) =>
    update({ ...draft, stock: { ...draft.stock, [shelf]: Math.max(0, Math.round(value) || 0) } });
  const fillAll = () =>
    update({ ...draft, units: Object.fromEntries(machine.slots.map((slot) => [slot.code, slot.capacity])) });
  const restart = () => {
    localStorage.removeItem(draftKey(machine.id));
    setFromDraft(false);
    setDraft(draftFrom(machine, last));
  };

  const notFull = machine.slots.filter((slot) => (draft.units[slot.code] ?? 0) < slot.capacity);
  const empty = machine.slots.filter((slot) => (draft.units[slot.code] ?? 0) === 0);
  const reserve = shelves.reduce((total, shelf) => total + (draft.stock[shelf] ?? 0), 0);

  // Totaux par produit, dans l'ordre des casiers
  const summary: { product: string; kind: Machine["slots"][number]["kind"]; units: number; capacity: number }[] = [];
  for (const slot of machine.slots) {
    let entry = summary.find((item) => item.product === slot.product);
    if (!entry) {
      entry = { product: slot.product, kind: slot.kind, units: 0, capacity: 0 };
      summary.push(entry);
    }
    entry.units += draft.units[slot.code] ?? 0;
    entry.capacity += slot.capacity;
  }

  const sendBar = (
    <Button
      className="w-full h-12 text-base bg-primary hover:bg-blue-700 text-white"
      onClick={() => previewMutation.mutate()}
      disabled={!canSend || previewMutation.isPending}
    >
      {previewMutation.isPending ? (
        <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden />
      ) : (
        <Mail className="w-4 h-4 mr-2" aria-hidden />
      )}
      Vérifier le mail et envoyer
    </Button>
  );

  return (
    <div className="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_20rem] gap-6 items-start">
      <section aria-label="Casiers de la machine" className="space-y-3">
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" size="sm" onClick={fillAll}>
            <CheckCircle2 className="w-4 h-4 mr-2 text-green-600" aria-hidden />
            Tout plein
          </Button>
          {(fromDraft || !last) && (
            <Button variant="outline" size="sm" onClick={restart} disabled={!fromDraft}>
              <RotateCcw className="w-4 h-4 mr-2" aria-hidden />
              {last ? "Repartir du dernier envoi" : "Tout effacer"}
            </Button>
          )}
          <p className="text-sm text-gray-500 ml-auto">
            {fromDraft
              ? "Brouillon en cours, gardé sur cet appareil"
              : last
                ? `Repris du dernier inventaire (${format(new Date(last.createdAt ?? Date.now()), "d MMM", { locale: fr })})`
                : "Premier inventaire"}
          </p>
        </div>

        <div className="rounded-xl border border-gray-200 bg-gray-50 p-2 sm:p-3 space-y-2">
          {shelves.map((shelf) => {
            const slots = machine.slots.filter((slot) => slot.shelf === shelf);
            return (
              <div
                key={shelf}
                className="grid grid-cols-[repeat(3,minmax(0,1fr))] sm:grid-cols-[3.5rem_repeat(3,minmax(0,1fr))_6.5rem] gap-2 items-stretch"
              >
                <div className="hidden sm:flex flex-col justify-center text-xs text-gray-500">
                  <span className="font-medium text-gray-700">Étage</span>
                  <span className="text-lg font-semibold text-gray-900 tabular-nums leading-none">{shelf}</span>
                </div>
                {slots.map((slot) => (
                  <SlotTile
                    key={slot.code}
                    code={slot.code}
                    product={slot.product}
                    kind={slot.kind}
                    capacity={slot.capacity}
                    units={draft.units[slot.code] ?? 0}
                    onChange={(value) => setUnits(slot.code, value, slot.capacity)}
                  />
                ))}
                <label className="col-span-3 sm:col-span-1 flex sm:flex-col items-center sm:items-stretch justify-between sm:justify-center gap-2 rounded-lg border border-dashed border-gray-300 bg-white px-3 py-2">
                  <span className="text-xs font-medium text-gray-600">
                    <span className="sm:hidden">Étage {shelf} · </span>Réserve
                  </span>
                  <Input
                    type="number"
                    inputMode="numeric"
                    min={0}
                    value={draft.stock[shelf] ?? 0}
                    onFocus={(event) => event.currentTarget.select()}
                    onChange={(event) => setStock(shelf, Number(event.target.value))}
                    className="h-9 w-24 sm:w-full text-center tabular-nums"
                    aria-label={`Stock en réserve, étage ${shelf}`}
                  />
                </label>
              </div>
            );
          })}
        </div>
      </section>

      <aside className="space-y-4 lg:sticky lg:top-4">
        <div className="rounded-xl border border-gray-200 bg-white p-4 space-y-3">
          <h3 className="font-semibold text-gray-900">Récapitulatif</h3>
          <ul className="space-y-2 text-sm">
            {summary.map((item) => (
              <li key={item.product} className="flex items-center justify-between gap-3">
                <span className="flex items-center gap-2 min-w-0">
                  <span className={cn("w-2.5 h-2.5 rounded-full shrink-0", KIND_SWATCH[item.kind])} aria-hidden />
                  <span className="truncate text-gray-700">{item.product}</span>
                </span>
                <span className="tabular-nums text-gray-900 font-medium">
                  {item.units}
                  <span className="text-gray-500 font-normal"> / {item.capacity}</span>
                </span>
              </li>
            ))}
            <li className="flex items-center justify-between border-t border-gray-100 pt-2">
              <span className="text-gray-700">Stock en réserve</span>
              <span className="tabular-nums font-medium text-gray-900">{reserve}</span>
            </li>
          </ul>
          {notFull.length > 0 ? (
            <p className="text-sm text-amber-800 bg-amber-50 border border-amber-200 rounded-md px-3 py-2">
              {notFull.length} casier{notFull.length > 1 ? "s" : ""} pas plein{notFull.length > 1 ? "s" : ""}
              {empty.length > 0 && `, dont ${empty.length} vide${empty.length > 1 ? "s" : ""}`} :{" "}
              <span className="tabular-nums">{notFull.map((slot) => slot.code).join(", ")}</span>
            </p>
          ) : (
            <p className="text-sm text-green-800 bg-green-50 border border-green-200 rounded-md px-3 py-2">
              Tous les casiers sont pleins.
            </p>
          )}
        </div>

        <div className="rounded-xl border border-gray-200 bg-white p-4 space-y-2">
          <Label htmlFor="distributor-note">Remarque (facultatif)</Label>
          <Textarea
            id="distributor-note"
            value={draft.note}
            onChange={(event) => update({ ...draft, note: event.target.value })}
            placeholder="Ex. : spirale 101 bloquée, colis incomplet…"
            rows={3}
            maxLength={2000}
          />
        </div>

        <div className="hidden lg:block">{sendBar}</div>
        {!canSend && <p className="text-sm text-gray-500">Votre rôle ne permet pas d'envoyer l'inventaire.</p>}
      </aside>

      {/* Écran étroit : bouton d'envoi toujours sous le pouce (au-dessus de la barre du bas en mode téléphone) */}
      <div
        className={cn(
          "lg:hidden z-30 border-t border-gray-200 bg-white px-4 py-3 shadow-[0_-4px_12px_rgba(15,23,42,0.08)]",
          isPhoneMode ? "fixed inset-x-0" : "sticky bottom-0 -mx-1 sm:-mx-6",
        )}
        style={isPhoneMode ? { bottom: "calc(4rem + env(safe-area-inset-bottom))" } : undefined}
      >
        {sendBar}
      </div>
      {isPhoneMode && <div className="h-20 lg:hidden" aria-hidden />}

      <Dialog open={preview !== null} onOpenChange={(open) => !open && setPreview(null)}>
        <DialogContent className="max-w-3xl max-h-[92vh] flex flex-col">
          <DialogHeader>
            <DialogTitle>Vérifier avant l'envoi</DialogTitle>
            <DialogDescription>Le mail part tel qu'il s'affiche ci-dessous.</DialogDescription>
          </DialogHeader>
          {preview && (
            <div className="space-y-3 min-h-0 flex flex-col">
              <dl className="grid grid-cols-[4.5rem_minmax(0,1fr)] gap-x-3 gap-y-1 text-sm">
                <dt className="text-gray-500">À</dt>
                <dd className="text-gray-900 break-all">{preview.to}</dd>
                {preview.cc && (
                  <>
                    <dt className="text-gray-500">Copie</dt>
                    <dd className="text-gray-900 break-all">{preview.cc}</dd>
                  </>
                )}
                {preview.from && (
                  <>
                    <dt className="text-gray-500">De</dt>
                    <dd className="text-gray-900 break-all">{preview.from}</dd>
                  </>
                )}
                <dt className="text-gray-500">Objet</dt>
                <dd className="text-gray-900 font-medium">{preview.subject}</dd>
              </dl>
              <iframe
                title="Aperçu du mail"
                srcDoc={preview.html}
                sandbox=""
                className="w-full h-[55vh] rounded-md border border-gray-200 bg-white"
              />
            </div>
          )}
          <DialogFooter className="gap-2">
            <Button variant="outline" onClick={() => setPreview(null)}>
              Corriger
            </Button>
            <Button
              className="bg-primary hover:bg-blue-700 text-white"
              onClick={() => sendMutation.mutate()}
              disabled={sendMutation.isPending}
            >
              {sendMutation.isPending ? (
                <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden />
              ) : (
                <Send className="w-4 h-4 mr-2" aria-hidden />
              )}
              Envoyer l'inventaire
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function SlotTile({
  code,
  product,
  kind,
  capacity,
  units,
  onChange,
}: {
  code: string;
  product: string;
  kind: Machine["slots"][number]["kind"];
  capacity: number;
  units: number;
  onChange: (value: number) => void;
}) {
  const full = units >= capacity;
  const isEmpty = units === 0;
  return (
    <div
      className={cn(
        "rounded-lg border bg-white p-2 flex flex-col gap-1.5 min-w-0",
        isEmpty ? "border-red-300 bg-red-50" : full ? "border-gray-200" : "border-amber-300 bg-amber-50",
      )}
    >
      <div className="flex items-center justify-between gap-1">
        <span className="font-semibold text-gray-900 tabular-nums">{code}</span>
        <span className={cn("w-2.5 h-2.5 rounded-full shrink-0", KIND_SWATCH[kind])} title={KIND_LABELS[kind]} aria-hidden />
      </div>
      <span className="text-[11px] leading-tight text-gray-600 truncate" title={product}>
        {product}
      </span>
      <div className="relative">
        <input
          type="number"
          inputMode="numeric"
          min={0}
          max={capacity}
          value={units}
          onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => onChange(Number(event.target.value))}
          className="h-10 w-full rounded-md border border-gray-200 bg-white pr-9 pl-2 text-center text-lg font-semibold tabular-nums text-gray-900 [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
          aria-label={`Unités dans le casier ${code}, capacité ${capacity}`}
        />
        <span className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 text-xs text-gray-500 tabular-nums" aria-hidden>
          /{capacity}
        </span>
      </div>
      <div className="grid grid-cols-2 gap-1">
        <button
          type="button"
          onClick={() => onChange(units - 1)}
          disabled={units <= 0}
          className="h-9 rounded-md border border-gray-200 bg-white flex items-center justify-center text-gray-700 hover:bg-gray-50 disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
          aria-label={`Retirer une unité, casier ${code}`}
        >
          <Minus className="w-4 h-4" aria-hidden />
        </button>
        <button
          type="button"
          onClick={() => onChange(units + 1)}
          disabled={full}
          className="h-9 rounded-md border border-gray-200 bg-white flex items-center justify-center text-gray-700 hover:bg-gray-50 disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500"
          aria-label={`Ajouter une unité, casier ${code}`}
        >
          <Plus className="w-4 h-4" aria-hidden />
        </button>
      </div>
      <button
        type="button"
        onClick={() => onChange(capacity)}
        disabled={full}
        className="text-xs text-blue-700 hover:underline underline-offset-2 disabled:text-gray-400 disabled:no-underline text-left tabular-nums focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 rounded"
      >
        {full ? "Plein" : "Mettre plein"}
      </button>
    </div>
  );
}

// ---------- Historique ----------

function HistoryList({ machine, canSend }: { machine: Machine; canSend: boolean }) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const historyKey = [`/api/distributors/${machine.id}/inventories`];
  const { data: history = [], isLoading } = useQuery<Inventory[]>({ queryKey: historyKey });
  const [open, setOpen] = useState<number | null>(null);

  const resend = useMutation({
    mutationFn: (id: number) => apiRequest(`/api/distributor-inventories/${id}/resend`, "POST"),
    onSuccess: (result: { success: boolean; message: string }) => {
      queryClient.invalidateQueries({ queryKey: historyKey });
      toast({
        title: result.success ? "Inventaire envoyé" : "Mail toujours pas envoyé",
        description: result.message,
        variant: result.success ? "default" : "destructive",
      });
    },
    onError: (error) => toast({ title: "Envoi impossible", description: errorMessage(error), variant: "destructive" }),
  });

  if (isLoading) {
    return (
      <div className="flex items-center text-gray-500 py-10">
        <Loader2 className="w-5 h-5 mr-2 animate-spin" aria-hidden />
        Chargement…
      </div>
    );
  }
  if (history.length === 0) {
    return <p className="text-gray-600">Aucun inventaire envoyé pour le moment.</p>;
  }

  return (
    <ul className="space-y-3 max-w-3xl">
      {history.map((item) => {
        const units = item.lines.reduce((total, line) => total + line.units, 0);
        const capacity = item.lines.reduce((total, line) => total + line.capacity, 0);
        const reserve = item.shelfStock.reduce((total, entry) => total + entry.stock, 0);
        const expanded = open === item.id;
        return (
          <li key={item.id} className="rounded-lg border border-gray-200 bg-white">
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2 p-4">
              <div className="min-w-0 flex-1">
                <p className="font-medium text-gray-900 first-letter:uppercase">{formatDate(item.createdAt)}</p>
                <p className="text-sm text-gray-600">
                  {item.createdByName ?? "—"} · <span className="tabular-nums">{units} / {capacity}</span> en machine ·
                  réserve <span className="tabular-nums">{reserve}</span>
                </p>
              </div>
              {item.status === "sent" ? (
                <Badge className="bg-green-100 text-green-800 hover:bg-green-100">Envoyé</Badge>
              ) : (
                <Badge className="bg-red-100 text-red-800 hover:bg-red-100">Non envoyé</Badge>
              )}
              <Button variant="ghost" size="sm" onClick={() => setOpen(expanded ? null : item.id)} aria-expanded={expanded}>
                {expanded ? "Masquer" : "Détail"}
              </Button>
              {item.status !== "sent" && canSend && (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => resend.mutate(item.id)}
                  disabled={resend.isPending}
                >
                  <Send className="w-4 h-4 mr-2" aria-hidden />
                  Renvoyer
                </Button>
              )}
            </div>
            {item.status !== "sent" && item.errorMessage && (
              <p className="mx-4 mb-3 flex items-start gap-2 text-sm text-red-800 bg-red-50 border border-red-200 rounded-md px-3 py-2">
                <AlertTriangle className="w-4 h-4 mt-0.5 shrink-0" aria-hidden />
                {item.errorMessage}
              </p>
            )}
            {expanded && (
              <div className="border-t border-gray-100 p-4 space-y-3 text-sm">
                {item.sentTo && (
                  <p className="text-gray-600">
                    À {item.sentTo}
                    {item.cc ? `, copie ${item.cc}` : ""}
                  </p>
                )}
                <div className="grid grid-cols-3 sm:grid-cols-7 gap-2">
                  {shelvesOf(item.lines).map((shelf) => (
                    <div key={shelf} className="rounded-md border border-gray-200 p-2">
                      <p className="text-xs text-gray-500 mb-1">Étage {shelf}</p>
                      {item.lines
                        .filter((line) => line.shelf === shelf)
                        .map((line) => (
                          <p key={line.code} className="flex justify-between tabular-nums">
                            <span className="text-gray-600">{line.code}</span>
                            <span className={cn("font-medium", line.units === 0 ? "text-red-700" : "text-gray-900")}>
                              {line.units}
                            </span>
                          </p>
                        ))}
                      <p className="flex justify-between tabular-nums border-t border-gray-100 mt-1 pt-1 text-gray-600">
                        <span>Rés.</span>
                        <span>{item.shelfStock.find((entry) => entry.shelf === shelf)?.stock ?? 0}</span>
                      </p>
                    </div>
                  ))}
                </div>
                {item.note && <p className="text-gray-700 whitespace-pre-line">Remarque : {item.note}</p>}
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
