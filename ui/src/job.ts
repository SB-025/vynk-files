import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

let last = 0;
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
