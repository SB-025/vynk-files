import { t, told } from "./i18n";
import { useEffect, useRef, useState } from "react";
import type { Say } from "./App";
import { api, type Library } from "./api";
import { count } from "./format";

/** Says when a search can't see inside files: smart search is off, or still reading them. `finished` runs when reading ends. */
export default function SmartNotice({ visible, say, finished }: { visible: boolean; say: Say; finished?: () => unknown }) {
  const [lib, setLib] = useState<Library | null>(null);
  const done = useRef(finished);
  done.current = finished;
  const wasBusy = useRef(false);
  useEffect(() => {
    if (!visible) return;
    const load = () => api.library().then(setLib, () => {}); // without a library, names can still be searched
    void load();
    const timer = setInterval(load, 1500);
    return () => clearInterval(timer);
  }, [visible]);
  const busy = !!lib?.settings.smart && !!lib.doing;
  useEffect(() => {
    if (wasBusy.current && !busy) done.current?.();
    wasBusy.current = busy;
  }, [busy]);

  if (!lib) return null;
  if (!lib.settings.smart)
    return (
      <div className="notice">
        <span>
          <b>{t("Only file names are searched.")}</b>{" "}{t("Turn on smart search to find documents, photos and scans by what's in them. It downloads 23 MB once, and your files stay on this PC.")}</span>
        <button
          className="go"
          onClick={() => {
            wasBusy.current = true;
            void api.setLibrary({ ...lib.settings, smart: true }).then((l) => setLib({ ...l, doing: l.doing || "looking" }), say);
          }}
        >{t("Turn on")}</button>
      </div>
    );
  if (busy)
    return (
      <div className="notice" role="status">
        <span>
          <b>{lib.doing === "learning" ? t("Learning what your files are about") : t("Reading your files")}{lib.left > 0 && t(": {0} to go", count(lib.left))}.</b>{" "}{t("Searches may miss some until this is done.")}</span>
      </div>
    );
  return lib.problem ? <div className="notice"><span>{told(lib.problem)}</span></div> : null;
}
