import { useState } from "react";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Loader2, Plus, Save, Trash2, Wand2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { useToast } from "@/hooks/use-toast";
import { apiRequest } from "@/lib/queryClient";
import { cn } from "@/lib/utils";
import { type Machine, type Slot, type SlotKind, KIND_LABELS, KIND_SWATCH, errorMessage } from "./types";

interface Form {
  name: string;
  recipientEmail: string;
  ccEmail: string;
  slots: Slot[];
}

interface Template {
  name: string;
  recipientEmail: string;
  slots: Slot[];
}

const formOf = (machine: Machine): Form => ({
  name: machine.name,
  recipientEmail: machine.recipientEmail,
  ccEmail: machine.ccEmail ?? "",
  slots: machine.slots,
});

export default function DistributorSettings({
  groupId,
  storeName,
  machine,
}: {
  groupId: number;
  storeName: string;
  machine: Machine | undefined;
}) {
  const { toast } = useToast();
  const queryClient = useQueryClient();
  const [form, setForm] = useState<Form | null>(() => (machine ? formOf(machine) : null));
  const [confirmDelete, setConfirmDelete] = useState(false);

  const refresh = () => queryClient.invalidateQueries({ queryKey: ["/api/distributors"] });

  const fromTemplate = useMutation({
    mutationFn: (): Promise<Template> => apiRequest("/api/distributors/ks-template"),
    onSuccess: (template) =>
      setForm({ name: template.name, recipientEmail: template.recipientEmail, ccEmail: "", slots: template.slots }),
    onError: (error) => toast({ title: "Modèle indisponible", description: errorMessage(error), variant: "destructive" }),
  });

  const save = useMutation({
    mutationFn: (data: Form) =>
      machine
        ? apiRequest(`/api/distributors/${machine.id}`, "PUT", data)
        : apiRequest("/api/distributors", "POST", { ...data, groupId }),
    onSuccess: (saved: Machine) => {
      setForm(formOf(saved));
      refresh();
      toast({ title: "Distributeur enregistré", description: `${saved.name} · ${storeName}` });
    },
    onError: (error) => toast({ title: "Enregistrement impossible", description: errorMessage(error), variant: "destructive" }),
  });

  const remove = useMutation({
    mutationFn: () => apiRequest(`/api/distributors/${machine?.id}`, "DELETE"),
    onSuccess: () => {
      setForm(null);
      setConfirmDelete(false);
      refresh();
      toast({ title: "Distributeur supprimé" });
    },
    onError: (error) => toast({ title: "Suppression impossible", description: errorMessage(error), variant: "destructive" }),
  });

  if (!form) {
    return (
      <div className="rounded-lg border border-gray-200 bg-white p-6 max-w-xl space-y-4">
        <div>
          <h3 className="font-semibold text-gray-900">Créer le distributeur de {storeName}</h3>
          <p className="text-sm text-gray-600 mt-1">
            Le modèle reprend le guide du réassort KS Distribution : 21 casiers sur 7 étages, envoi à
            stock@ks-distribution.fr. Tout reste modifiable avant d'enregistrer.
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            className="bg-primary hover:bg-blue-700 text-white"
            onClick={() => fromTemplate.mutate()}
            disabled={fromTemplate.isPending}
          >
            {fromTemplate.isPending ? (
              <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden />
            ) : (
              <Wand2 className="w-4 h-4 mr-2" aria-hidden />
            )}
            Créer depuis le guide KS
          </Button>
          <Button
            variant="outline"
            onClick={() =>
              setForm({
                name: "Distributeur",
                recipientEmail: "",
                ccEmail: "",
                slots: [{ code: "101", shelf: 1, product: "", kind: "other", capacity: 10 }],
              })
            }
          >
            Partir de zéro
          </Button>
        </div>
      </div>
    );
  }

  const setSlot = (index: number, patch: Partial<Slot>) =>
    setForm({ ...form, slots: form.slots.map((slot, i) => (i === index ? { ...slot, ...patch } : slot)) });
  const addSlot = () => {
    const lastSlot = form.slots[form.slots.length - 1];
    const shelf = lastSlot?.shelf ?? 1;
    const sameShelf = form.slots.filter((slot) => slot.shelf === shelf).length;
    setForm({
      ...form,
      slots: [
        ...form.slots,
        {
          code: `${shelf}0${sameShelf + 1}`,
          shelf,
          product: lastSlot?.product ?? "",
          kind: lastSlot?.kind ?? "other",
          capacity: lastSlot?.capacity ?? 10,
        },
      ],
    });
  };

  return (
    <form
      className="space-y-6 max-w-4xl"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(form);
      }}
    >
      <section className="rounded-lg border border-gray-200 bg-white p-5 space-y-4">
        <h3 className="font-semibold text-gray-900">Machine de {storeName}</h3>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
          <div className="space-y-1.5">
            <Label htmlFor="machine-name">Nom</Label>
            <Input
              id="machine-name"
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              required
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="machine-to">Destinataire de l'inventaire</Label>
            <Input
              id="machine-to"
              type="text"
              inputMode="email"
              value={form.recipientEmail}
              onChange={(event) => setForm({ ...form, recipientEmail: event.target.value })}
              placeholder="stock@ks-distribution.fr"
              required
            />
          </div>
          <div className="space-y-1.5 sm:col-span-2">
            <Label htmlFor="machine-cc">Copie</Label>
            <Input
              id="machine-cc"
              type="text"
              inputMode="email"
              value={form.ccEmail}
              onChange={(event) => setForm({ ...form, ccEmail: event.target.value })}
              placeholder="Vide : l'adresse d'envoi du magasin reçoit la copie"
            />
            <p className="text-xs text-gray-500">
              Plusieurs adresses possibles, séparées par des virgules. Le mail part avec le compte de la fiche magasin
              s'il est activé, sinon celui de Paramètres &gt; Mails fournisseurs.
            </p>
          </div>
        </div>
      </section>

      <section className="rounded-lg border border-gray-200 bg-white p-5 space-y-3">
        <div className="flex items-center justify-between gap-3">
          <h3 className="font-semibold text-gray-900">
            Casiers <span className="text-gray-500 font-normal tabular-nums">({form.slots.length})</span>
          </h3>
          <Button type="button" variant="outline" size="sm" onClick={addSlot}>
            <Plus className="w-4 h-4 mr-2" aria-hidden />
            Ajouter un casier
          </Button>
        </div>
        <div className="hidden sm:grid grid-cols-[5rem_4.5rem_minmax(0,1fr)_11rem_5.5rem_2.5rem] gap-2 text-xs font-medium text-gray-600 px-1">
          <span>Numéro</span>
          <span>Étage</span>
          <span>Produit</span>
          <span>Type</span>
          <span>Capacité</span>
          <span className="sr-only">Supprimer</span>
        </div>
        <ul className="space-y-2">
          {form.slots.map((slot, index) => (
            <li
              key={index}
              className="grid grid-cols-[5rem_4.5rem_minmax(0,1fr)] sm:grid-cols-[5rem_4.5rem_minmax(0,1fr)_11rem_5.5rem_2.5rem] gap-2 items-center rounded-md sm:rounded-none border sm:border-0 border-gray-200 p-2 sm:p-0"
            >
              <Input
                value={slot.code}
                onChange={(event) => setSlot(index, { code: event.target.value })}
                aria-label="Numéro du casier"
                className="tabular-nums"
              />
              <Input
                type="number"
                inputMode="numeric"
                min={1}
                max={20}
                value={slot.shelf}
                onChange={(event) => setSlot(index, { shelf: Number(event.target.value) })}
                aria-label={`Étage du casier ${slot.code}`}
                className="tabular-nums"
              />
              <Input
                value={slot.product}
                onChange={(event) => setSlot(index, { product: event.target.value })}
                aria-label={`Produit du casier ${slot.code}`}
              />
              <Select value={slot.kind} onValueChange={(value) => setSlot(index, { kind: value as SlotKind })}>
                <SelectTrigger aria-label={`Type du casier ${slot.code}`}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {(Object.keys(KIND_LABELS) as SlotKind[]).map((kind) => (
                    <SelectItem key={kind} value={kind}>
                      <span className="flex items-center gap-2">
                        <span className={cn("w-2.5 h-2.5 rounded-full", KIND_SWATCH[kind])} aria-hidden />
                        {KIND_LABELS[kind]}
                      </span>
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Input
                type="number"
                inputMode="numeric"
                min={1}
                max={999}
                value={slot.capacity}
                onChange={(event) => setSlot(index, { capacity: Number(event.target.value) })}
                aria-label={`Capacité du casier ${slot.code}`}
                className="tabular-nums"
              />
              <Button
                type="button"
                variant="ghost"
                size="icon"
                onClick={() => setForm({ ...form, slots: form.slots.filter((_, i) => i !== index) })}
                disabled={form.slots.length <= 1}
                aria-label={`Supprimer le casier ${slot.code}`}
                className="text-gray-500 hover:text-red-700 justify-self-end"
              >
                <Trash2 className="w-4 h-4" aria-hidden />
              </Button>
            </li>
          ))}
        </ul>
      </section>

      <div className="flex flex-wrap items-center gap-3">
        <Button type="submit" className="bg-primary hover:bg-blue-700 text-white" disabled={save.isPending}>
          {save.isPending ? (
            <Loader2 className="w-4 h-4 mr-2 animate-spin" aria-hidden />
          ) : (
            <Save className="w-4 h-4 mr-2" aria-hidden />
          )}
          Enregistrer
        </Button>
        {machine ? (
          <Button
            type="button"
            variant="ghost"
            className="text-red-700 hover:text-red-800 hover:bg-red-50 ml-auto"
            onClick={() => setConfirmDelete(true)}
          >
            <Trash2 className="w-4 h-4 mr-2" aria-hidden />
            Supprimer le distributeur
          </Button>
        ) : (
          <Button type="button" variant="ghost" onClick={() => setForm(null)}>
            Annuler
          </Button>
        )}
      </div>

      <AlertDialog open={confirmDelete} onOpenChange={setConfirmDelete}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Supprimer le distributeur de {storeName} ?</AlertDialogTitle>
            <AlertDialogDescription>
              Les casiers et tout l'historique des inventaires de ce magasin seront effacés.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Annuler</AlertDialogCancel>
            <AlertDialogAction className="bg-red-600 hover:bg-red-700" onClick={() => remove.mutate()}>
              Supprimer
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </form>
  );
}
