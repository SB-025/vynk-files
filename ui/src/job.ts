import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

/** Which window this is: 0 for the first. Numbers of tabs and jobs are far apart, as the engine knows them only by number. */
export const label = getCurrentWindow().label;
export const base = (Number(label.split("-")[1]) || 0) * 1_000_000;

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
