import { t } from "./i18n";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Block } from "./api";
import { size } from "./format";

type Box = { x: number; y: number; w: number; h: number };
type Placed = Box & { block: Block; deep: number };

/** Fills a box with blocks whose areas are as their sizes, as near to squares as they can be (Bruls, Huizing, van Wijk). */
function place(blocks: Block[], whole: number, box: Box): [Block, Box][] {
  const out: [Block, Box][] = [];
  const scale = (box.w * box.h) / whole;
  let { x, y, w, h } = box;
  let i = 0;
  while (i < blocks.length && w > 1 && h > 1) {
    const side = Math.min(w, h);
    let sum = 0;
    let worst = Infinity;
    let n = i;
    // one more in this row for as long as that makes the blocks squarer
    while (n < blocks.length) {
      const s = sum + blocks[n].size * scale;
      const now = Math.max((side * side * blocks[i].size * scale) / (s * s), (s * s) / (side * side * blocks[n].size * scale));
      if (now > worst) break;
      worst = now;
      sum = s;
      n++;
    }
    const thick = sum / side;
    let at = 0;
    for (; i < n; i++) {
      const long = (blocks[i].size * scale) / thick;
      out.push([blocks[i], w <= h ? { x: x + at, y, w: long, h: thick } : { x, y: y + at, w: thick, h: long }]);
      at += long;
    }
    if (w <= h) (y += thick), (h -= thick);
    else (x += thick), (w -= thick);
  }
  return out;
}

const HEAD = 20;
function layout(top: Block, w: number, h: number): Placed[] {
  const all: Placed[] = [];
  const walk = (b: Block, box: Box, deep: number) => {
    for (const [block, p] of place(b.inside, b.size, box)) {
      if (p.w < 3 || p.h < 3) continue;
      all.push({ ...p, block, deep });
      if (block.inside.length && p.w > 24 && p.h > HEAD + 12) walk(block, { x: p.x + 3, y: p.y + HEAD, w: p.w - 6, h: p.h - HEAD - 3 }, deep + 1);
    }
  };
  walk(top, { x: 0, y: 0, w, h }, 0);
  return all;
}

/** A folder as a picture: the larger the block, the more space it takes. Folders open on a click. */
export default function TreeMap({ top, path, names, open, show }: { top: Block; path: string; names: Map<string, string>; open: (id: number) => void; show: (path: string) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [area, setArea] = useState({ w: 0, h: 0 });
  const [over, setOver] = useState<Block | null>(null);
  useLayoutEffect(() => {
    const el = box.current!;
    const watch = new ResizeObserver(() => setArea({ w: el.clientWidth, h: el.clientHeight }));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  const placed = useMemo(() => layout(top, area.w, area.h), [top, area]);
  const where = useMemo(() => {
    const at = new Map<number, string>();
    const walk = (b: Block, p: string) => {
      at.set(b.id, p);
      b.inside.forEach((x) => walk(x, p.endsWith("\\") ? p + x.name : `${p}\\${x.name}`));
    };
    walk(top, path);
    return at;
  }, [top, path]);
  const kinds = [...names].filter(([k]) => placed.some((p) => p.block.kind === k));
  const parentOf = (id: number) => where.get(id)!.replace(/\\[^\\]*$/, "").replace(/^(\w:)$/, "$1\\");
  return (
    <div className="mapped">
      <div className="map" ref={box} onMouseLeave={() => setOver(null)}>
        {placed.map(({ block: b, x, y, w, h, deep }) => (
          <button
            key={b.id}
            className={b.dir ? "block dir" : `block k-${b.kind}`}
            style={{ left: x, top: y, width: w - 2, height: h - 2, zIndex: deep }}
            aria-label={`${b.name}, ${size(b.size)}`}
            onMouseEnter={() => setOver(b)}
            onFocus={() => setOver(b)}
            onClick={() => (b.dir ? open(b.id) : show(parentOf(b.id)))}
          >
            {w > 46 && h > 17 && <span>{b.name}</span>}
          </button>
        ))}
      </div>
      <p className="about" aria-live="polite">{over ? <><b>{size(over.size)}</b> {where.get(over.id)}</> : t("Point at a block to see what it is. Click a folder to go into it.")}</p>
      <div className="legend">{kinds.map(([k, name]) => <span key={k} className={`k-${k}`}><em />{name}</span>)}</div>
    </div>
  );
}
