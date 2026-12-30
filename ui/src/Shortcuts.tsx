import { t } from "./i18n";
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
    setNote(before ? t("{0} was “{1}” until now.", keys, nameOf(before)) : "");
    setWaiting(null);
  };
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="dialog wide" role="dialog" aria-label={t("Keyboard shortcuts")} tabIndex={-1} ref={box} onKeyDown={key}>
        <Heading text={t("Keyboard shortcuts")} />
        <p>{t("Click one, then press the new keys.")}</p>
        <div className="scroll">
          {all.map((c) => (
            <div key={c} className="shortcut">
              <span>{nameOf(c)}</span>
              <button className={waiting === c ? "plain on" : "plain"} aria-label={t("Keys for {0}", nameOf(c))} onClick={() => (setNote(""), setWaiting(c))} onBlur={() => setWaiting((w) => (w === c ? null : w))}>
                {waiting === c ? t("Press the keys…") : keysOf(c).join(` ${t("or")} `) || t("None")}
              </button>
              <button className="icon" aria-label={t("No keys for {0}", nameOf(c))} title={t("No keys for this")} disabled={!keysOf(c).length} onClick={() => (clear(c), redraw(), box.current?.focus())}><X size={14} /></button>
            </div>
          ))}
        </div>
        <div className="end">
          <span role="status">{note}</span>
          <button className="plain" disabled={!changed()} onClick={() => (reset(), setNote(""), redraw(), box.current?.focus())}>{t("All as at first")}</button>
          <button className="plain" onClick={close}>{t("Close")}</button>
        </div>
      </div>
    </div>
  );
}
