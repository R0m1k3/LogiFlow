// Schéma SVG de la machine : étages de casiers (spirales) + réserve de chaque étage.
// Mis en page au pixel près à partir de la taille réelle du conteneur.
import { type KeyboardEvent, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cn } from "@/lib/utils";
import {
  type MachineTarget,
  type Slot,
  KIND_FILL,
  KIND_LABELS,
  machineOrder,
  sameTarget,
  shelvesOf,
} from "./types";

interface MachineSvgProps {
  name?: string;
  slots: Slot[];
  units: Record<string, number>;
  stock: Record<number, number>;
  selected?: MachineTarget | null;
  onSelect?: (target: MachineTarget) => void;
  onStep?: (target: MachineTarget, delta: number) => void;
  onFill?: (target: MachineTarget) => void;
  readOnly?: boolean;
  className?: string;
  style?: React.CSSProperties;
}

const FRAME = "#312e81"; // indigo-900, rappel de la borne
const INTERIOR = "#eef2ff"; // indigo-50
const PLATE = "#c7d2fe"; // indigo-200
const MISSING = "#e5e7eb"; // gray-200
const MISSING_STROKE = "#9ca3af"; // gray-400
const SELECTED = "#2563eb"; // blue-600

function useSize(ref: React.RefObject<HTMLDivElement>) {
  const [size, setSize] = useState({ width: 0, height: 0 });
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const update = () => setSize({ width: element.clientWidth, height: element.clientHeight });
    update();
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref]);
  return size;
}

/** Grille d'emplacements la plus lisible pour `capacity` places dans w × h */
function sliceGrid(capacity: number, w: number, h: number) {
  let best = { rows: 1, cols: capacity, score: -1 };
  for (let rows = 1; rows <= Math.min(5, capacity); rows++) {
    const cols = Math.ceil(capacity / rows);
    const score = Math.min(w / cols, (h / rows) * 0.6);
    if (score > best.score) best = { rows, cols, score };
  }
  return best;
}

function clamp(value: number, min: number, max: number) {
  return Math.max(min, Math.min(max, value));
}

export default function MachineSvg({
  name,
  slots,
  units,
  stock,
  selected,
  onSelect,
  onStep,
  onFill,
  readOnly = false,
  className,
  style,
}: MachineSvgProps) {
  const boxRef = useRef<HTMLDivElement>(null);
  const { width, height } = useSize(boxRef);
  const order = useMemo(() => machineOrder(slots), [slots]);
  const shelves = useMemo(() => shelvesOf(slots), [slots]);
  const cellRefs = useRef(new Map<string, SVGGElement>());
  const keyOf = (target: MachineTarget) => (target.type === "slot" ? `s:${target.code}` : `r:${target.shelf}`);

  // La sélection suit le focus clavier
  useEffect(() => {
    if (readOnly || !selected) return;
    const element = cellRefs.current.get(keyOf(selected));
    if (element && boxRef.current?.contains(document.activeElement) && document.activeElement !== element) {
      element.focus();
    }
  }, [selected, readOnly]);

  const onKeyDown = (event: KeyboardEvent<SVGGElement>, target: MachineTarget, row: number, col: number) => {
    const move = (r: number, c: number) => {
      const nextRow = order[clamp(r, 0, order.length - 1)];
      const next = nextRow[clamp(c, 0, nextRow.length - 1)];
      onSelect?.(next);
      cellRefs.current.get(keyOf(next))?.focus();
    };
    switch (event.key) {
      case "ArrowRight":
        move(row, col + 1);
        break;
      case "ArrowLeft":
        move(row, col - 1);
        break;
      case "ArrowDown":
        // Réserve : rester dans la colonne réserve même si l'étage suivant a moins de casiers
        move(row + 1, target.type === "reserve" ? Infinity : col);
        break;
      case "ArrowUp":
        move(row - 1, target.type === "reserve" ? Infinity : col);
        break;
      case "+":
      case "=":
        onStep?.(target, 1);
        break;
      case "-":
      case "_":
        onStep?.(target, -1);
        break;
      case "Enter":
      case " ":
        if (sameTarget(selected, target)) {
          if (target.type === "slot") onFill?.(target);
        } else {
          onSelect?.(target);
        }
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  // Totaux affichés dans le bandeau
  const inMachine = slots.reduce((total, slot) => total + Math.min(units[slot.code] ?? 0, slot.capacity), 0);
  const capacityTotal = slots.reduce((total, slot) => total + slot.capacity, 0);
  const reserveTotal = shelves.reduce((total, shelf) => total + (stock[shelf] ?? 0), 0);
  const toFill = slots.filter((slot) => (units[slot.code] ?? 0) < slot.capacity).length;

  const ready = width > 0 && height > 0 && shelves.length > 0;

  // ---------- Géométrie ----------
  const compact = width < 300;
  const frame = compact ? 5 : 8;
  const band = name ? (compact ? 16 : height > 420 ? 26 : 20) : frame;
  const pad = compact ? 4 : 6;
  const gap = width < 420 ? 4 : 6;
  const plate = compact ? 2 : 3;
  const maxCols = Math.max(1, ...order.map((row) => row.length - 1));
  const innerW = width - frame * 2;
  const innerH = height - band - frame;
  const reserveW = clamp(innerW * 0.17, compact ? 34 : 46, 92);
  const slotW = (innerW - pad * 2 - reserveW - gap * maxCols) / maxCols;
  const rowGap = gap + plate;
  const rowH = (innerH - pad * 2 - rowGap * (shelves.length - 1)) / shelves.length;
  const x0 = frame + pad;
  const y0 = band + pad;
  const reserveX = x0 + maxCols * (slotW + gap);
  const codeSize = clamp(rowH * 0.22, 9, 13);
  const countSize = clamp(rowH * 0.27, 11, 18);
  const headerH = countSize + 6;

  const renderSlot = (slot: Slot, x: number, y: number, row: number, col: number) => {
    const value = Math.min(units[slot.code] ?? 0, slot.capacity);
    const target: MachineTarget = { type: "slot", code: slot.code };
    const isSelected = sameTarget(selected, target);
    const empty = value === 0;
    const full = value >= slot.capacity;
    const fill = empty ? "#fef2f2" : full ? "#ffffff" : "#fffbeb";
    const stroke = isSelected ? SELECTED : empty ? "#ef4444" : full ? "#d1d5db" : "#f59e0b";

    // Emplacements de la spirale
    const tx = x + 5;
    const ty = y + headerH;
    const tw = slotW - 10;
    const th = rowH - headerH - 5;
    const color = KIND_FILL[slot.kind as keyof typeof KIND_FILL] ?? KIND_FILL.other;
    let track: React.ReactNode = null;
    if (th >= 2.5 && tw >= 10) {
      if (slot.capacity > 60 || th < 8) {
        // Jauge continue : très grande capacité ou casier trop bas pour des emplacements
        track = (
          <g>
            <rect x={tx} y={ty} width={tw} height={th} rx={Math.min(2, th / 2)} fill={MISSING} />
            <rect
              x={tx}
              y={ty}
              width={(tw * value) / slot.capacity}
              height={th}
              rx={Math.min(2, th / 2)}
              fill={color}
              className="motion-safe:transition-[width] motion-safe:duration-150"
            />
          </g>
        );
      } else {
        const grid = sliceGrid(slot.capacity, tw, th);
        const space = tw / grid.cols > 7 ? 2 : 1;
        const cw = (tw - space * (grid.cols - 1)) / grid.cols;
        const ch = (th - space * (grid.rows - 1)) / grid.rows;
        const roomy = cw >= 9 && ch >= 9;
        track = (
          <g>
            {Array.from({ length: slot.capacity }, (_, index) => {
              const r = Math.floor(index / grid.cols);
              const c = index % grid.cols;
              const present = index < value;
              return (
                <rect
                  key={index}
                  x={tx + c * (cw + space)}
                  y={ty + r * (ch + space)}
                  width={Math.max(cw, 0.5)}
                  height={Math.max(ch, 0.5)}
                  rx={Math.min(2, cw / 3)}
                  fill={present ? color : roomy ? "none" : MISSING}
                  stroke={present ? (slot.kind === "box" ? "#d97706" : "none") : roomy ? MISSING_STROKE : "none"}
                  strokeWidth={present || roomy ? 1 : 0}
                  strokeDasharray={!present && roomy ? "2 2" : undefined}
                  className="motion-safe:transition-colors motion-safe:duration-150"
                />
              );
            })}
          </g>
        );
      }
    }

    return (
      <g
        key={slot.code}
        ref={(element) => {
          if (element) cellRefs.current.set(keyOf(target), element);
        }}
        role={readOnly ? undefined : "button"}
        tabIndex={readOnly ? undefined : isSelected || (!selected && row === 0 && col === 0) ? 0 : -1}
        aria-pressed={readOnly ? undefined : isSelected}
        aria-label={`Casier ${slot.code}, ${slot.product}, ${value} sur ${slot.capacity}`}
        onClick={readOnly ? undefined : () => onSelect?.(target)}
        onFocus={readOnly || isSelected ? undefined : () => onSelect?.(target)}
        onKeyDown={readOnly ? undefined : (event) => onKeyDown(event, target, row, col)}
        className={cn("outline-none", !readOnly && "cursor-pointer [&:hover>rect.cell]:stroke-blue-400")}
      >
        <title>{`${slot.code} · ${slot.product} (${KIND_LABELS[slot.kind as keyof typeof KIND_LABELS] ?? "Autre"}) : ${value}/${slot.capacity}`}</title>
        <rect
          className="cell"
          x={x}
          y={y}
          width={slotW}
          height={rowH}
          rx={5}
          fill={fill}
          stroke={stroke}
          strokeWidth={isSelected ? 2.5 : 1.25}
        />
        <text x={x + 5} y={y + countSize + 1} fontSize={codeSize} fill="#4b5563" fontWeight={600}>
          {slot.code}
        </text>
        <text x={x + slotW - 5} y={y + countSize + 1} textAnchor="end" className="tabular-nums">
          <tspan fontSize={countSize} fontWeight={700} fill={empty ? "#b91c1c" : "#111827"}>
            {value}
          </tspan>
          <tspan fontSize={codeSize} fill="#6b7280">
            /{slot.capacity}
          </tspan>
        </text>
        {track}
      </g>
    );
  };

  const renderReserve = (shelf: number, y: number, row: number, col: number) => {
    const target: MachineTarget = { type: "reserve", shelf };
    const isSelected = sameTarget(selected, target);
    const value = stock[shelf] ?? 0;
    const label = reserveW >= 64 ? "Réserve" : "Rés.";
    const big = clamp(rowH * 0.34, 12, 22);
    return (
      <g
        key={`r-${shelf}`}
        ref={(element) => {
          if (element) cellRefs.current.set(keyOf(target), element);
        }}
        role={readOnly ? undefined : "button"}
        tabIndex={readOnly ? undefined : isSelected ? 0 : -1}
        aria-pressed={readOnly ? undefined : isSelected}
        aria-label={`Réserve de l'étage ${shelf} : ${value}`}
        onClick={readOnly ? undefined : () => onSelect?.(target)}
        onFocus={readOnly || isSelected ? undefined : () => onSelect?.(target)}
        onKeyDown={readOnly ? undefined : (event) => onKeyDown(event, target, row, col)}
        className={cn("outline-none", !readOnly && "cursor-pointer [&:hover>rect.cell]:stroke-blue-400")}
      >
        <title>{`Réserve de l'étage ${shelf} : ${value}`}</title>
        <rect
          className="cell"
          x={reserveX}
          y={y}
          width={reserveW}
          height={rowH}
          rx={5}
          fill="#ffffff"
          stroke={isSelected ? SELECTED : "#a5b4fc"}
          strokeWidth={isSelected ? 2.5 : 1.25}
          strokeDasharray={isSelected ? undefined : "4 3"}
        />
        {rowH >= big + codeSize + 6 ? (
          <>
            <text x={reserveX + reserveW / 2} y={y + codeSize + 3} fontSize={codeSize} fill="#4338ca" textAnchor="middle">
              {label}
            </text>
            <text
              x={reserveX + reserveW / 2}
              y={y + (rowH + codeSize + big) / 2}
              fontSize={big}
              fontWeight={700}
              fill="#111827"
              textAnchor="middle"
              className="tabular-nums"
            >
              {value}
            </text>
          </>
        ) : (
          <text
            x={reserveX + reserveW / 2}
            y={y + rowH / 2 + countSize / 3}
            fontSize={countSize}
            fontWeight={700}
            fill="#111827"
            textAnchor="middle"
            className="tabular-nums"
          >
            {value}
          </text>
        )}
      </g>
    );
  };

  return (
    <div ref={boxRef} className={cn("relative w-full select-none", className)} style={style}>
      {ready && slotW > 8 && rowH > 8 && (
        <svg
          width={width}
          height={height}
          viewBox={`0 0 ${width} ${height}`}
          role={readOnly ? "img" : "group"}
          aria-label={name ? `Machine ${name}` : "Machine"}
          className="block"
          fontFamily="inherit"
        >
          <rect x={0} y={0} width={width} height={height} rx={compact ? 10 : 16} fill={FRAME} />
          <rect x={frame} y={band} width={innerW} height={innerH} rx={compact ? 6 : 10} fill={INTERIOR} />
          {name && (
            <>
              <text
                x={frame + 6}
                y={band / 2 + (compact ? 3.5 : 4)}
                fontSize={compact ? 10 : 12}
                fontWeight={600}
                fill="#e0e7ff"
              >
                {width >= 360 || !compact ? name : ""}
              </text>
              <text
                x={width - frame - 6}
                y={band / 2 + (compact ? 3.5 : 4)}
                fontSize={compact ? 10 : 12}
                fill="#e0e7ff"
                textAnchor="end"
                className="tabular-nums"
              >
                <tspan fontWeight={700} fill="#ffffff">
                  {inMachine}
                </tspan>
                {`/${capacityTotal}${width >= 400 ? " en machine" : ""}`}
                {` · ${width >= 330 ? "réserve" : "rés."} `}
                <tspan fontWeight={700} fill="#ffffff">
                  {reserveTotal}
                </tspan>
                {width >= 560 && toFill > 0 && <tspan fill="#fcd34d">{` · ${toFill} à compléter`}</tspan>}
              </text>
            </>
          )}
          {/* Séparation casiers / réserves */}
          <line
            x1={reserveX - gap / 2}
            x2={reserveX - gap / 2}
            y1={band + pad}
            y2={band + innerH - pad}
            stroke={PLATE}
            strokeWidth={1}
          />
          {order.map((row, rowIndex) => {
            const shelf = shelves[rowIndex];
            const y = y0 + rowIndex * (rowH + rowGap);
            const shelfSlots = slots.filter((slot) => slot.shelf === shelf);
            return (
              <g key={shelf}>
                {/* Plateau de l'étage */}
                <rect
                  x={x0 - 2}
                  y={y + rowH + gap / 2}
                  width={reserveX - gap - x0 + 4}
                  height={plate}
                  rx={plate / 2}
                  fill={PLATE}
                />
                {shelfSlots.map((slot, col) => renderSlot(slot, x0 + col * (slotW + gap), y, rowIndex, col))}
                {renderReserve(shelf, y, rowIndex, row.length - 1)}
              </g>
            );
          })}
        </svg>
      )}
    </div>
  );
}
