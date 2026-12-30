import { t } from "./i18n";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import type { Say } from "./App";
import type { Outcome } from "./api";
import { items } from "./format";

/** Which window this is: 0 for the first. Numbers of tabs and jobs are far apart, as the engine knows them only by number. */
export const label = getCurrentWindow().label;
export const base = (Number(label.split("-")[1]) || 0) * 1_000_000;

/** The pane whose files are being dragged: a drop back into this window moves instead of copies. */
export const dragging = { from: null as number | null };

/** Says what a file operation did, and offers to undo it where that helps. `#` in `what` stands for the items. */
export function report(say: Say, r: Outcome, what?: string) {
  if (r.kept) return say(t("Copied. The originals are still where they were."), r.undoable > 0);
  if (r.lost) say(t("{0} can't be undone: replaced a file, joined a folder or deleted for good.", items(r.lost)));
  else if (what && r.undoable) say(what.replace("#", items(r.undoable)), true);
}

let last = base;
export const nextJob = () => ++last;

/** How far a job is. `total` is 0 when that is not known. */
export function useStep(job: number) {
  const [step, setStep] = useState<{ job: number; done: number; total: number } | null>(null);
  useEffect(() => {
    const off = listen<{ job: number; done: number; total: number }>("step", (e) => e.payload.job === job && setStep(e.payload));
    return () => void off.then((f) => f());
  }, [job]);
  return step?.job === job ? step : null;
}
