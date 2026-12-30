import { useEffect, useRef, useState } from "react";
import type { Say } from "./App";
import { api, type Row, type Version } from "./api";
import { size, when } from "./format";

/** Earlier versions of a file, or without one, the files that are gone from the open folder. */
export default function Versions({ tab, row, close, say, openSettings, done }: { tab: number; row: Row | null; close: () => void; say: Say; openSettings: () => void; done: (name: string) => void }) {
  const [list, setList] = useState<Version[]>();
  const [on, setOn] = useState(true);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.focus();
    api.versions(tab, row?.id ?? null).then(setList, say);
    api.library().then((l) => setOn(l.settings.history), () => {});
  }, [tab, row, say]);
  const back = async (v: Version) => {
    close();
    try {
      const name = await api.bringBack(tab, v.id);
      done(name);
      say(row ? `Saved as "${name}". Your current file is unchanged.` : `Brought back "${name}".`);
    } catch (e) {
      say(e);
    }
  };
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="dialog" role="dialog" aria-label={row ? "Previous versions" : "Deleted files"} tabIndex={-1} ref={box}>
        <h1>{row ? `Previous versions of ${row.name}` : "Deleted files from this folder"}</h1>
        {list?.length ? (
          <ul>
            {list.map((v) => (
              <li key={v.id}>
                <span title={v.name}>{row ? when(v.modified) : v.name}</span>
                <small>{row ? size(v.size) : when(v.modified)}</small>
                {v.current ? <small>Current</small> : <button className="plain" onClick={() => void back(v)}>{row ? "Save a copy" : "Bring back"}</button>}
              </li>
            ))}
          </ul>
        ) : (
          list && <p>{row ? "No versions of this file have been kept yet." : "File history knows of no deleted files here. Look in the Recycle Bin too."}</p>
        )}
        {!on && (
          <p>
            File history is off, so changes aren't being kept. <button className="link" onClick={() => (close(), openSettings())}>Open settings</button>
          </p>
        )}
        <div className="end">
          <button className="plain" onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
