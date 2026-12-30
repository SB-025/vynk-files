import { useEffect, useReducer, useRef, useState } from "react";
import { X } from "lucide-react";
import { all, changed, choose, clear, type Command, keysOf, nameOf, pressed, reset, unfit } from "./keys";
import { Heading } from "./Letters";

/** Which keys do what, and a way to change it: click one, then press the new keys. */
export default function Shortcuts({ close }: { close: () => void }) {
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const [waiting, setWaiting] = useState<Command | null>(null);
  const [note, setNote] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => box.current?.focus(), []);
  const key = (e: React.KeyboardEvent) => {
    if (!waiting) return void (e.key === "Escape" && close());
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") return setWaiting(null);
    const keys = pressed(e);
    if (!keys) return;
    const why = unfit(keys);
    if (why) return setNote(why);
    const before = choose(waiting, keys);
    setNote(before ? `${keys} was “${nameOf(before)}” until now.` : "");
    setWaiting(null);
  };
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="dialog wide" role="dialog" aria-label="Keyboard shortcuts" tabIndex={-1} ref={box} onKeyDown={key}>
        <Heading text="Keyboard shortcuts" />
        <p>Click one, then press the new keys.</p>
        <div className="scroll">
          {all.map((c) => (
            <div key={c} className="shortcut">
              <span>{nameOf(c)}</span>
              <button className={waiting === c ? "plain on" : "plain"} aria-label={`Keys for ${nameOf(c)}`} onClick={() => (setNote(""), setWaiting(c))} onBlur={() => setWaiting((w) => (w === c ? null : w))}>
                {waiting === c ? "Press the keys…" : keysOf(c).join(" or ") || "None"}
              </button>
              <button className="icon" aria-label={`No keys for ${nameOf(c)}`} title="No keys for this" disabled={!keysOf(c).length} onClick={() => (clear(c), redraw(), box.current?.focus())}><X size={14} /></button>
            </div>
          ))}
        </div>
        <div className="end">
          <span role="status">{note}</span>
          <button className="plain" disabled={!changed()} onClick={() => (reset(), setNote(""), redraw(), box.current?.focus())}>All as at first</button>
          <button className="plain" onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
