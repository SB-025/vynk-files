import { t } from "./i18n";
import { colourName } from "./format";
import { useLayoutEffect, useRef } from "react";

/** Label, key, action. `null` is a line. */
export type Item = [string, string, () => unknown] | null;
export const colours = ["red", "orange", "yellow", "green", "blue", "purple"];

/** A menu at the pointer. `dots` adds a row of colours to it. */
export default function Popup({ at, list, close, dots }: { at: { x: number; y: number }; list: Item[]; close: () => void; dots?: (colour: string | null) => void }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current!;
    el.style.left = `${Math.max(4, Math.min(at.x, innerWidth - el.offsetWidth - 8))}px`;
    el.style.top = `${Math.max(4, Math.min(at.y, innerHeight - el.offsetHeight - 8))}px`;
    el.querySelector("button")?.focus();
  }, [at]);
  return (
    <div className="veil over" onMouseDown={close} onContextMenu={close}>
      <div
        className="menu"
        role="menu"
        ref={box}
        onMouseDown={(e) => e.stopPropagation()}
        onContextMenu={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "Escape") close();
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          const all = [...box.current!.querySelectorAll("button")];
          const i = all.indexOf(document.activeElement as HTMLButtonElement);
          all[(i + (e.key === "ArrowDown" ? 1 : -1) + all.length) % all.length].focus();
        }}
      >
        {list.map((item, i) =>
          item ? (
            <button key={item[0]} role="menuitem" onClick={() => (close(), item[2]())}>
              {item[0]}
              <kbd>{item[1]}</kbd>
            </button>
          ) : (
            <hr key={i} />
          ),
        )}
        {dots && (
          <>
            <hr />
            <div className="dots">
              {colours.map((c) => <button key={c} role="menuitem" className={`dot t-${c}`} aria-label={t("Tag: {0}", colourName(c))} title={t("Tag: {0}", colourName(c))} onClick={() => (close(), dots(c))} />)}
              <button role="menuitem" className="dot" aria-label={t("Remove the tag")} title={t("Remove the tag")} onClick={() => (close(), dots(null))}>×</button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
