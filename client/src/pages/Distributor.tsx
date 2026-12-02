import { useEffect, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { format } from "date-fns";
import { fr } from "date-fns/locale";
import {
  AlertTriangle,
  CheckCircle2,
  History,
  ListChecks,
  Loader2,
  Mail,
  RotateCcw,
  Send,
  Settings2,
  Grid3x3,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Badge } from "@/components/ui/badge";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "@/components/ui/sheet";
import { useToast } from "@/hooks/use-toast";
import { useStore } from "@/contexts/StoreContext";
import { apiRequest } from "@/lib/queryClient";
import { cn } from "@/lib/utils";
import DistributorSettings from "@/components/distributor/DistributorSettings";
import MachineSvg from "@/components/distributor/MachineSvg";
import SlotEditor from "@/components/distributor/SlotEditor";
import { useFitHeight } from "@/components/distributor/useFitHeight";
import {
  type Inventory,
  type Machine,
  type MachineTarget,
  type MachinesResponse,
  KIND_SWATCH,
  errorMessage,
  machineOrder,
  sameTarget,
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

// Hauteur de la barre du bas (téléphone) : saisie du casier touché ou envoi
const PANEL_HEIGHT = 168;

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
    <div className="space-y-3">
      {isLoading ? (
        <div className="flex items-center justify-center py-16 text-gray-500">
          <Loader2 className="w-5 h-5 mr-2 animate-spin" aria-hidden />
          Chargement…
        </div>
      ) : (
        <Tabs defaultValue="inventory" className="space-y-3">
          <div className="flex flex-wrap items-center gap-x-2 sm:gap-x-4 gap-y-2">
            <h2 className="text-lg sm:text-xl font-semibold text-gray-900 flex items-center">
              <Grid3x3 className="hidden sm:block w-5 h-5 mr-2 text-blue-600" aria-hidden />
              Distributeur
            </h2>
            <TabsList className="h-9">
              <TabsTrigger value="inventory" className="gap-2 px-2.5 sm:px-3" aria-label="Inventaire">
                <Grid3x3 className="w-4 h-4" aria-hidden />
                <span className="hidden sm:inline">Inventaire</span>
              </TabsTrigger>
              <TabsTrigger value="history" className="gap-2 px-2.5 sm:px-3" disabled={!machine} aria-label="Historique">
                <History className="w-4 h-4" aria-hidden />
                <span className="hidden sm:inline">Historique</span>
              </TabsTrigger>
              {data?.canManage && (
                <TabsTrigger value="settings" className="gap-2 px-2.5 sm:px-3" aria-label="Réglages">
                  <Settings2 className="w-4 h-4" aria-hidden />
                  <span className="hidden sm:inline">Réglages</span>
                </TabsTrigger>
              )}
            </TabsList>
            {storeChoices.length > 1 && (
              <div className="ml-auto w-28 sm:w-56">
                <Label htmlFor="distributor-store" className="sr-only">
                  Magasin
                </Label>
                <Select value={groupId ? String(groupId) : undefined} onValueChange={(value) => setGroupId(Number(value))}>
                  <SelectTrigger id="distributor-store" className="bg-white h-9 text-sm">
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
          <TabsContent value="inventory" className="mt-0">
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

function useWide() {
  const query = "(min-width: 1024px)";
  const [wide, setWide] = useState(() => typeof window !== "undefined" && window.matchMedia(query).matches);
  useEffect(() => {
    const media = window.matchMedia(query);
    const update = () => setWide(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  return wide;
}

function InventoryForm({ machine, canSend }: { machine: Machine; canSend: boolean }) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const wide = useWide();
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
  const order = useMemo(() => machineOrder(machine.slots).flat(), [machine.slots]);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [detailsOpen, setDetailsOpen] = useState(false);

  // Grand écran : un élément toujours sélectionné ; téléphone : la saisie s'ouvre au toucher
  const [selected, setSelected] = useState<MachineTarget | null>(null);
  const current: MachineTarget | null = selected ?? (wide ? order[0] ?? null : null);

  // Le schéma prend toute la hauteur libre ; sur téléphone on garde la place de la barre du bas
  const [fitHeight, machineRef] = useFitHeight(wide ? 0 : PANEL_HEIGHT + 8, wide ? 360 : 220);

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

  const slotOf = (code: string) => machine.slots.find((slot) => slot.code === code);
  const valueOf = (target: MachineTarget) =>
    target.type === "slot" ? draft.units[target.code] ?? 0 : draft.stock[target.shelf] ?? 0;
  const setValue = (target: MachineTarget, value: number) => {
    if (target.type === "slot") {
      const capacity = slotOf(target.code)?.capacity ?? 0;
      update({ ...draft, units: { ...draft.units, [target.code]: Math.max(0, Math.min(capacity, Math.round(value) || 0)) } });
    } else {
      update({ ...draft, stock: { ...draft.stock, [target.shelf]: Math.max(0, Math.round(value) || 0) } });
    }
  };
  const step = (delta: number) => {
    if (!current) return;
    const index = order.findIndex((target) => sameTarget(target, current));
    setSelected(order[(index + delta + order.length) % order.length]);
  };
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

  const draftStatus = fromDraft
    ? "Brouillon gardé sur cet appareil"
    : last
      ? `Repris du dernier envoi (${format(new Date(last.createdAt ?? Date.now()), "d MMM", { locale: fr })})`
      : "Premier inventaire";

  const sendButton = (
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
      {wide ? "Vérifier le mail et envoyer" : "Vérifier et envoyer"}
    </Button>
  );

  const fillAllButton = (
    <Button variant="outline" size="sm" className="h-8" onClick={fillAll} disabled={notFull.length === 0}>
      <CheckCircle2 className="w-4 h-4 mr-1.5 text-green-600" aria-hidden />
      Tout plein
    </Button>
  );

  const recap = (
    <div className="space-y-3">
      <ul className="space-y-1.5 text-sm">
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
        <li className="flex items-center justify-between border-t border-gray-100 pt-1.5">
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
  );

  const note = (
    <div className="space-y-1.5">
      <Label htmlFor="distributor-note">Remarque (facultatif)</Label>
      <Textarea
        id="distributor-note"
        value={draft.note}
        onChange={(event) => update({ ...draft, note: event.target.value })}
        placeholder="Ex. : spirale 101 bloquée, colis incomplet…"
        rows={2}
        maxLength={2000}
      />
    </div>
  );

  const editor = current && (
    <SlotEditor
      target={current}
      slot={current.type === "slot" ? slotOf(current.code) : undefined}
      value={valueOf(current)}
      onChange={(value) => setValue(current, value)}
      onPrev={() => step(-1)}
      onNext={() => step(1)}
      onClose={wide ? undefined : () => setSelected(null)}
      compact={!wide}
    />
  );

  const machineView = (
    <MachineSvg
      name={machine.name}
      slots={machine.slots}
      units={draft.units}
      stock={draft.stock}
      selected={current}
      onSelect={setSelected}
      onStep={(target, delta) => setValue(target, valueOf(target) + delta)}
      onFill={(target) => target.type === "slot" && setValue(target, slotOf(target.code)?.capacity ?? 0)}
      style={{ height: fitHeight }}
    />
  );

  return (
    <div className="space-y-2">
      {/* Actions rapides (les totaux sont dans le bandeau de la machine) */}
      {wide && (
        <div className="flex items-center justify-end gap-2">
          <span className="text-xs text-gray-500 mr-auto">{draftStatus}</span>
          {(fromDraft || !last) && (
            <Button variant="outline" size="sm" className="h-8" onClick={restart} disabled={!fromDraft}>
              <RotateCcw className="w-4 h-4 mr-1.5" aria-hidden />
              {last ? "Repartir du dernier envoi" : "Tout effacer"}
            </Button>
          )}
          {fillAllButton}
        </div>
      )}

      {wide ? (
        <div className="flex gap-5 items-start">
          <div ref={machineRef} className="min-w-0 flex-1" style={{ maxWidth: Math.round(fitHeight * 1.05) }}>
            {machineView}
          </div>
          <aside className="w-80 2xl:w-96 shrink-0 flex flex-col gap-3" style={{ height: fitHeight }} aria-label="Saisie et envoi">
            <div className="rounded-xl border border-gray-200 bg-white p-4 shrink-0">{editor}</div>
            <div className="rounded-xl border border-gray-200 bg-white p-4 space-y-3 flex-1 min-h-0 overflow-y-auto">
              <h3 className="font-semibold text-gray-900">Récapitulatif</h3>
              {recap}
              {note}
            </div>
            <div className="shrink-0 space-y-1.5">
              {sendButton}
              <p className="text-xs text-gray-500 text-center">
                {canSend ? `Envoyé à ${machine.recipientEmail}` : "Votre rôle ne permet pas d'envoyer l'inventaire."}
              </p>
            </div>
          </aside>
        </div>
      ) : (
        <>
          <div ref={machineRef}>{machineView}</div>
          {/* Barre du bas : saisie du casier touché, sinon envoi */}
          <div
            className="rounded-xl border border-gray-200 bg-white p-3 shadow-[0_-2px_10px_rgba(15,23,42,0.06)] flex flex-col justify-center"
            style={{ height: PANEL_HEIGHT }}
          >
            {editor ?? (
              <div className="space-y-2">
                <div className="flex items-center gap-2">
                  <p className="text-xs text-gray-500 flex-1 leading-tight">Touchez un casier pour le modifier</p>
                  {fillAllButton}
                  <Button variant="outline" size="sm" className="h-8" onClick={() => setDetailsOpen(true)}>
                    <ListChecks className="w-4 h-4 mr-1.5" aria-hidden />
                    Détails
                  </Button>
                </div>
                {sendButton}
              </div>
            )}
          </div>
          <Sheet open={detailsOpen} onOpenChange={setDetailsOpen}>
            <SheetContent
              side="bottom"
              className="max-h-[85vh] overflow-y-auto rounded-t-xl p-4 space-y-4"
              onOpenAutoFocus={(event) => event.preventDefault()}
            >
              <SheetHeader className="text-left">
                <SheetTitle>Récapitulatif</SheetTitle>
                <SheetDescription>{draftStatus}</SheetDescription>
              </SheetHeader>
              {recap}
              {note}
              {(fromDraft || !last) && (
                <Button variant="outline" className="w-full" onClick={restart} disabled={!fromDraft}>
                  <RotateCcw className="w-4 h-4 mr-2" aria-hidden />
                  {last ? "Repartir du dernier envoi" : "Tout effacer"}
                </Button>
              )}
              {!canSend && <p className="text-sm text-gray-500">Votre rôle ne permet pas d'envoyer l'inventaire.</p>}
            </SheetContent>
          </Sheet>
        </>
      )}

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
                <MachineSvg
                  name={item.createdAt ? format(new Date(item.createdAt), "d MMM yyyy", { locale: fr }) : undefined}
                  slots={item.lines}
                  units={Object.fromEntries(item.lines.map((line) => [line.code, line.units]))}
                  stock={Object.fromEntries(item.shelfStock.map((entry) => [entry.shelf, entry.stock]))}
                  readOnly
                  className="max-w-[22rem]"
                  style={{ height: 380 }}
                />
                {item.note && <p className="text-gray-700 whitespace-pre-line">Remarque : {item.note}</p>}
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}
