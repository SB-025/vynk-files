import { ArrowUp } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Say } from "./App";
import { api, type Drive, type Twins } from "./api";
import { count, parent, size, title, when } from "./format";
import { FileIcon } from "./icons";
import { nextJob, useStep } from "./job";

type Props = { path: string; close: () => void; say: Say; go: (path: string) => void };

function Sheet({ name, close, children }: { name: string; close: () => void; children: React.ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.focus();
    return () => void api.dropFound();
  }, []);
  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="dialog wide" role="dialog" aria-label={name} tabIndex={-1} ref={box} onKeyDown={(e) => e.key === "Escape" && close()}>
        <h1>{name}</h1>
        {children}
        <div className="end">
          <button className="plain" onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}

/** Runs a job for as long as the window is open: again when `key` changes, and stopped when it closes. */
function useJob<T>(key: string, f: (job: number) => Promise<T>, say: Say): [T | undefined, number, (v: T) => void] {
  const [job, setJob] = useState(0);
  const [value, setValue] = useState<T>();
  useEffect(() => {
    const id = nextJob();
    let gone = false;
    setJob(id);
    setValue(undefined);
    f(id).then((v) => gone || setValue(() => v), (e) => gone || say(e));
    return () => {
      gone = true;
      void api.cancel(id);
    };
  }, [key]);
  return [value, job, setValue];
}

export function Space({ path, drives, close, say, go }: Props & { drives: Drive[] }) {
  const [base, setBase] = useState(path);
  const [view, job, setView] = useJob(base, (id) => (base ? api.readSpace(base, id) : Promise.resolve(null)), say);
  const step = useStep(job);
  const open = (id: number) => api.viewSpace(id).then((v) => v && setView(v), say);
  const top = view?.rows[0]?.size ?? 1;
  return (
    <Sheet name="What takes up space" close={close}>
      <div className="trail">
        <select aria-label="Where" value={base} onChange={(e) => setBase(e.target.value)}>
          {!drives.some((d) => d.path === base) && <option value={base}>{title(base)}</option>}
          {drives.map((d) => <option key={d.path} value={d.path}>{d.name}</option>)}
        </select>
        {view && (
          <>
            <button className="icon" aria-label="Up" title="Up" disabled={view.parent === null} onClick={() => view.parent !== null && void open(view.parent)}><ArrowUp size={16} /></button>
            <span title={view.path}>{view.path}</span>
            <b>{size(view.size)}</b>
            <button className="link" onClick={() => go(view.path)}>Open folder</button>
          </>
        )}
      </div>
      <div className="scroll">
        {!view ? (
          <p role="status">Adding up sizes… {step && `${count(step.done)} files so far`}</p>
        ) : (
          <>
            {view.rows.map((r) => {
              const inner = (
                <>
                  <FileIcon name={r.name} dir={r.dir} />
                  <span title={r.name}>{r.name}{r.dir && <small> {count(r.files)} {r.files === 1 ? "file" : "files"}</small>}</span>
                  <i><b style={{ width: `${(r.size / top) * 100}%` }} /></i>
                  <span>{size(r.size)}</span>
                </>
              );
              return r.dir ? (
                <button key={r.id} className="usage" onClick={() => void open(r.id)}>{inner}</button>
              ) : (
                <button key={r.id} className="usage" title="Show in its folder" onClick={() => go(view.path)}>{inner}</button>
              );
            })}
            {view.rest > 0 && <div className="usage"><span /><span>Smaller files</span><i><b style={{ width: `${Math.min(100, (view.rest / top) * 100)}%` }} /></i><span>{size(view.rest)}</span></div>}
            {view.size === 0 && <p>Nothing here takes up space, or VynK Files isn't allowed to look inside.</p>}
          </>
        )}
      </div>
    </Sheet>
  );
}

export function Duplicates({ path, close, say, go }: Props) {
  const [groups, job, setGroups] = useJob(path, (id) => api.findTwins(path, id), say);
  const step = useStep(job);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const toggle = (g: Twins, id: number) => {
    const next = new Set(picked);
    if (!next.delete(id)) next.add(id);
    if (g.files.every((f) => next.has(f.id))) return say("One copy of each file has to stay.");
    setPicked(next);
  };
  const freed = groups?.reduce((n, g) => n + g.size * g.files.filter((f) => picked.has(f.id)).length, 0) ?? 0;
  const wasted = groups?.reduce((n, g) => n + g.size * (g.files.length - 1), 0) ?? 0;
  const recycle = async () => {
    setBusy(true);
    try {
      const r = await api.recycleTwins([...picked]);
      if (r.done) {
        setGroups(groups!.map((g) => ({ ...g, files: g.files.filter((f) => !picked.has(f.id)) })).filter((g) => g.files.length > 1));
        setPicked(new Set());
        say(`Moved ${count(r.undoable)} ${r.undoable === 1 ? "copy" : "copies"} to the Recycle Bin.`, true);
      }
    } catch (e) {
      say(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet name={path ? `Duplicate files in ${title(path)}` : "Duplicate files"} close={close}>
      {!groups ? (
        <div className="scroll">
          <p role="status">Comparing files… {step && `${count(step.done)} looked at`}</p>
        </div>
      ) : !groups.length ? (
        <div className="scroll"><p>No duplicates here.</p></div>
      ) : (
        <>
          <p>
            These files have exactly the same content. Extra copies take up {size(wasted)}. Tick the ones you don't need; one of each always stays.
            {!path && " Looked in Desktop, Documents, Downloads, Pictures, Music and Videos."}
          </p>
          <div className="trail">
            <button className="link" onClick={() => setPicked(new Set(groups.flatMap((g) => g.files.slice(1).map((f) => f.id))))}>Tick all but the oldest</button>
            <button className="link" onClick={() => setPicked(new Set())}>Untick all</button>
            <span />
            <button className="go" disabled={!picked.size || busy} onClick={() => void recycle()}>{picked.size ? `Move ${count(picked.size)} to Recycle Bin (${size(freed)})` : "Move to Recycle Bin"}</button>
          </div>
          <div className="scroll">
            {groups.map((g) => (
              <div key={g.files[0].id} className="twins">
                <div><b>{title(g.files[0].path)}</b><span>{g.files.length} × {size(g.size)}</span></div>
                {g.files.map((f) => (
                  <label key={f.id} className={picked.has(f.id) ? "gone" : ""}>
                    <input type="checkbox" checked={picked.has(f.id)} onChange={() => toggle(g, f.id)} />
                    <span title={f.path}>{f.path}</span>
                    <small>{when(f.modified)}</small>
                    <button className="link" onClick={(e) => (e.preventDefault(), go(parent(f.path)))}>Open folder</button>
                  </label>
                ))}
              </div>
            ))}
          </div>
        </>
      )}
    </Sheet>
  );
}
