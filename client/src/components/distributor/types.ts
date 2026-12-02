// Distributeur (réassort par casier) : types partagés par la page et les réglages

export type SlotKind = "box" | "mystery" | "premium" | "card" | "other";

export interface Slot {
  code: string;
  shelf: number;
  product: string;
  kind: SlotKind;
  capacity: number;
}

export interface Machine {
  id: number;
  groupId: number;
  groupName: string | null;
  name: string;
  recipientEmail: string;
  ccEmail: string | null;
  slots: Slot[];
  updatedAt: string | null;
}

export interface MachinesResponse {
  machines: Machine[];
  canManage: boolean;
  canSend: boolean;
}

export interface InventoryLine extends Slot {
  units: number;
}

export interface ShelfStock {
  shelf: number;
  stock: number;
}

export interface Inventory {
  id: number;
  machineId: number;
  groupId: number;
  lines: InventoryLine[];
  shelfStock: ShelfStock[];
  note: string | null;
  sentTo: string | null;
  cc: string | null;
  subject: string | null;
  status: "pending" | "sent" | "failed";
  errorMessage: string | null;
  createdByName: string | null;
  createdAt: string | null;
  sentAt: string | null;
}

export const KIND_LABELS: Record<SlotKind, string> = {
  box: "Boîte mystère",
  mystery: "Booster mystère",
  premium: "Booster premium",
  card: "Carte à l'unité",
  other: "Autre",
};

// Pastille de couleur par produit, reprise du schéma du guide KS
export const KIND_SWATCH: Record<SlotKind, string> = {
  box: "bg-amber-400",
  mystery: "bg-red-600",
  premium: "bg-zinc-800",
  card: "bg-violet-600",
  other: "bg-sky-600",
};

// Couleurs du schéma SVG de la machine (mêmes teintes que KIND_SWATCH)
export const KIND_FILL: Record<SlotKind, string> = {
  box: "#fbbf24",
  mystery: "#dc2626",
  premium: "#27272a",
  card: "#7c3aed",
  other: "#0284c7",
};

/** Élément de la machine qu'on peut sélectionner : un casier ou la réserve d'un étage */
export type MachineTarget = { type: "slot"; code: string } | { type: "reserve"; shelf: number };

export function sameTarget(a: MachineTarget | null | undefined, b: MachineTarget | null | undefined): boolean {
  if (!a || !b) return false;
  return a.type === "slot" ? b.type === "slot" && a.code === b.code : b.type === "reserve" && a.shelf === b.shelf;
}

/** Ordre de lecture de la machine : étage par étage, casiers puis réserve */
export function machineOrder(slots: Slot[]): MachineTarget[][] {
  return shelvesOf(slots).map((shelf) => [
    ...slots.filter((slot) => slot.shelf === shelf).map((slot): MachineTarget => ({ type: "slot", code: slot.code })),
    { type: "reserve", shelf },
  ]);
}

/** Message lisible d'une erreur de apiRequest (« 400: {"message": …} ») */
export function errorMessage(error: unknown): string {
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

export function shelvesOf(slots: Slot[]): number[] {
  return Array.from(new Set(slots.map((slot) => slot.shelf))).sort((a, b) => a - b);
}
