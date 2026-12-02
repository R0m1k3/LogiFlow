// Saisie d'un casier ou de la réserve d'un étage (colonne de droite ou barre du bas sur téléphone)
import { ChevronLeft, ChevronRight, Minus, Plus, X } from "lucide-react";
import { cn } from "@/lib/utils";
import { type MachineTarget, type Slot, KIND_LABELS, KIND_SWATCH } from "./types";

interface SlotEditorProps {
  target: MachineTarget;
  slot?: Slot;
  value: number;
  onChange: (value: number) => void;
  onPrev: () => void;
  onNext: () => void;
  onClose?: () => void;
  compact?: boolean;
}

const squareButton =
  "flex items-center justify-center rounded-md border border-gray-200 bg-white text-gray-700 hover:bg-gray-50 active:bg-gray-100 disabled:opacity-40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500";

export default function SlotEditor({ target, slot, value, onChange, onPrev, onNext, onClose, compact = false }: SlotEditorProps) {
  const capacity = target.type === "slot" ? slot?.capacity ?? 0 : undefined;
  const full = capacity !== undefined && value >= capacity;
  const title = target.type === "slot" ? `Casier ${target.code}` : `Réserve, étage ${target.shelf}`;
  const subtitle =
    target.type === "slot" && slot
      ? `${slot.product} · ${capacity} max`
      : "Stock restant hors machine pour cet étage";
  const size = compact ? "h-11 w-11" : "h-12 w-12";

  return (
    <div className={cn("space-y-2", compact ? "" : "space-y-3")}>
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="font-semibold text-gray-900 leading-tight tabular-nums">{title}</p>
          <p className="text-xs text-gray-600 truncate flex items-center gap-1.5 mt-0.5">
            {target.type === "slot" && slot && (
              <span
                className={cn("w-2 h-2 rounded-full shrink-0", KIND_SWATCH[slot.kind])}
                title={KIND_LABELS[slot.kind]}
                aria-hidden
              />
            )}
            <span className="truncate">{subtitle}</span>
          </p>
        </div>
        {onClose && (
          <button
            type="button"
            onClick={onClose}
            className={cn(squareButton, "h-9 w-9 border-transparent")}
            aria-label="Fermer la saisie"
          >
            <X className="w-4 h-4" aria-hidden />
          </button>
        )}
      </div>

      <div className="flex items-center gap-1.5">
        <button type="button" onClick={onPrev} className={cn(squareButton, size, "border-transparent")} aria-label="Élément précédent">
          <ChevronLeft className="w-5 h-5" aria-hidden />
        </button>
        <button
          type="button"
          onClick={() => onChange(value - 1)}
          disabled={value <= 0}
          className={cn(squareButton, size)}
          aria-label="Retirer une unité"
        >
          <Minus className="w-5 h-5" aria-hidden />
        </button>
        <div className="relative flex-1 min-w-[4.5rem]">
          <input
            type="number"
            inputMode="numeric"
            min={0}
            max={capacity}
            value={value}
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => onChange(Number(event.target.value))}
            className={cn(
              "w-full rounded-md border border-gray-300 bg-white text-center text-xl font-semibold tabular-nums text-gray-900 [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500",
              compact ? "h-11" : "h-12",
              capacity !== undefined && "pr-9",
            )}
            aria-label={target.type === "slot" ? `Unités dans le casier ${target.code}` : `Réserve de l'étage ${target.shelf}`}
          />
          {capacity !== undefined && (
            <span className="pointer-events-none absolute right-2.5 top-1/2 -translate-y-1/2 text-sm text-gray-500 tabular-nums" aria-hidden>
              /{capacity}
            </span>
          )}
        </div>
        <button
          type="button"
          onClick={() => onChange(value + 1)}
          disabled={full}
          className={cn(squareButton, size)}
          aria-label="Ajouter une unité"
        >
          <Plus className="w-5 h-5" aria-hidden />
        </button>
        <button type="button" onClick={onNext} className={cn(squareButton, size, "border-transparent")} aria-label="Élément suivant">
          <ChevronRight className="w-5 h-5" aria-hidden />
        </button>
      </div>

      {capacity !== undefined && (
        <div className="grid grid-cols-2 gap-1.5">
          <button
            type="button"
            onClick={() => onChange(0)}
            disabled={value === 0}
            className={cn(squareButton, "h-9 text-sm font-medium")}
          >
            Vide
          </button>
          <button
            type="button"
            onClick={() => onChange(capacity)}
            disabled={full}
            className={cn(squareButton, "h-9 text-sm font-medium text-blue-700 border-blue-200 bg-blue-50 hover:bg-blue-100")}
          >
            {full ? "Plein" : "Mettre plein"}
          </button>
        </div>
      )}
    </div>
  );
}
