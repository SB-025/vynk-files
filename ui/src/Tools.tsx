import { t, tn } from "./i18n";
import { ArrowUp, ChevronRight } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Say } from "./App";
import { api, type Drive, type Block, type KindRow, type Twins } from "./api";
import { count, parent, size, title, when } from "./format";
import { FileIcon } from "./icons";
import { Heading } from "./Letters";
import { nextJob, useStep } from "./job";
import TreeMap from "./TreeMap";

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
        <Heading text={name} />
        {children}
        <div className="end">
          <button className="plain" onClick={close}>{t("Close")}</button>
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

const kinds: [string, string][] = [
  ["video", t("Videos")],
  ["picture", t("Pictures")],
  ["music", t("Music and sound")],
  ["document", t("Documents")],
  ["archive", t("Zip files and disc images")],
  ["code", t("Code and web files")],
  ["data", t("App and game data")],
  ["app", t("Apps and Windows files")],
  ["other", t("Everything else")],
];
const kindName = new Map(kinds);
const share = (part: number, all: number) => {
  const p = (part / all) * 100;
  return p < 1 ? "under 1%" : `${Math.round(p)}%`;
};
const files = (n: number) => tn(n, "{0} file", "{0} files");

/** Which sorts of files fill a folder: one bar for all of it, and a row for each that opens. */
function Types({ rows, go }: { rows: KindRow[]; go: (path: string) => void }) {
  const [open, setOpen] = useState("");
  const [over, setOver] = useState("");
  const all = rows.reduce((n, r) => n + r.size, 0);
  // always in the same order, so a colour and its place mean the same in every folder
  const parts = kinds.flatMap(([k]) => rows.filter((r) => r.kind === k));
  const toggle = (k: string) => setOpen(open === k ? "" : k);
  return (
    <>
      <div className={over ? "share over" : "share"} aria-hidden onMouseLeave={() => setOver("")}>
        {parts.map((r) => (
          <i key={r.kind} className={`k-${r.kind}${over === r.kind ? " on" : ""}`} style={{ flexGrow: r.size / all }} title={`${kindName.get(r.kind)}: ${size(r.size)}, ${share(r.size, all)}`} onMouseEnter={() => setOver(r.kind)} onClick={() => toggle(r.kind)} />
        ))}
      </div>
      {rows.map((r) => (
        <div key={r.kind} className={`k-${r.kind}`}>
          <button className={over === r.kind ? "usage kind on" : "usage kind"} aria-expanded={open === r.kind} onMouseEnter={() => setOver(r.kind)} onMouseLeave={() => setOver("")} onClick={() => toggle(r.kind)}>
            <ChevronRight size={16} />
            <span><em />{kindName.get(r.kind)} <small>{files(r.files)}</small></span>
            <span>{share(r.size, all)}</span>
            <span>{size(r.size)}</span>
          </button>
          {open === r.kind && (
            <div className="inside">
              {r.types.map((y) => (
                <div key={y.ending} className="usage">
                  <span />
                  <span>{y.ending ? `.${y.ending}` : t("No file type")} <small>{files(y.files)}</small></span>
                  <i><b style={{ width: `${(y.size / r.size) * 100}%` }} /></i>
                  <span>{size(y.size)}</span>
                </div>
              ))}
              {r.largest.length > 0 && <h2>{t("Largest files")}</h2>}
              {r.largest.map((f) => (
                <button key={f.path} className="usage large" title={t("{0}\nShow in its folder", f.path)} onClick={() => go(parent(f.path))}>
                  <FileIcon name={title(f.path)} dir={false} />
                  <span>{title(f.path)} <small>{parent(f.path)}</small></span>
                  <span>{size(f.size)}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      ))}
    </>
  );
}

export function Space({ path, drives, close, say, go }: Props & { drives: Drive[] }) {
  const [base, setBase] = useState(path);
  const [view, job, setView] = useJob(base, (id) => (base ? api.readSpace(base, id) : Promise.resolve(null)), say);
  const step = useStep(job);
  const [node, setNode] = useState(0);
  const [look, setLook] = useState<"folders" | "types" | "map">("folders");
  const [map, setMap] = useState<Block | null>(null);
  const byType = look === "types";
  const [types, setTypes] = useState<KindRow[] | null>(null);
  const open = (id: number) => api.viewSpace(id).then((v) => v && (setNode(id), setView(v)), say);
  useEffect(() => {
    setTypes(null);
    if (!byType || !view) return;
    let gone = false;
    api.viewTypes(node).then((t) => gone || setTypes(t), (e) => gone || say(e));
    return () => void (gone = true);
  }, [byType, view]);
  useEffect(() => {
    setMap(null);
    if (look !== "map" || !view) return;
    let gone = false;
    api.viewMap(node).then((m) => gone || setMap(m), (e) => gone || say(e));
    return () => void (gone = true);
  }, [look, view]);
  const top = view?.rows[0]?.size ?? 1;
  return (
    <Sheet name={t("What takes up space")} close={close}>
      <div className="trail">
        <select aria-label={t("Where")} value={base} onChange={(e) => (setNode(0), setBase(e.target.value))}>
          {!drives.some((d) => d.path === base) && <option value={base}>{title(base)}</option>}
          {drives.map((d) => <option key={d.path} value={d.path}>{d.name}</option>)}
        </select>
        {view && (
          <>
            <button className="icon" aria-label={t("Up")} title={t("Up")} disabled={view.parent === null} onClick={() => view.parent !== null && void open(view.parent)}><ArrowUp size={16} /></button>
            <span title={view.path}>{view.path}</span>
            <b>{size(view.size)}</b>
            <button className="link" onClick={() => go(view.path)}>{t("Open folder")}</button>
          </>
        )}
      </div>
      <div className="tabs2" role="tablist">
        <button role="tab" aria-selected={look === "folders"} onClick={() => setLook("folders")}>{t("Folders")}</button>
        <button role="tab" aria-selected={byType} onClick={() => setLook("types")}>{t("File types")}</button>
        <button role="tab" aria-selected={look === "map"} onClick={() => setLook("map")}>{t("Map")}</button>
      </div>
      <div className="scroll">
        {!view ? (
          <p role="status">{t("Adding up sizes… {0}", step && t("{0} files so far", count(step.done)))}</p>
        ) : look === "map" && view.size > 0 ? (
          map && <TreeMap top={map} path={view.path} names={kindName} open={open} show={go} />
        ) : byType && view.size > 0 ? (
          types && <Types key={view.path} rows={types} go={go} />
        ) : (
          <>
            {view.rows.map((r) => {
              const inner = (
                <>
                  <FileIcon name={r.name} dir={r.dir} />
                  <span title={r.name}>{r.name}{r.dir && <small> {files(r.files)}</small>}</span>
                  <i><b style={{ width: `${(r.size / top) * 100}%` }} /></i>
                  <span>{size(r.size)}</span>
                </>
              );
              return r.dir ? (
                <button key={r.id} className="usage" onClick={() => void open(r.id)}>{inner}</button>
              ) : (
                <button key={r.id} className="usage" title={t("Show in its folder")} onClick={() => go(view.path)}>{inner}</button>
              );
            })}
            {view.rest > 0 && <div className="usage"><span /><span>{t("Smaller files")}</span><i><b style={{ width: `${Math.min(100, (view.rest / top) * 100)}%` }} /></i><span>{size(view.rest)}</span></div>}
            {view.size === 0 && <p>{t("Nothing here takes up space, or VynK Files isn't allowed to look inside.")}</p>}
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
    if (g.files.every((f) => next.has(f.id))) return say(t("One copy of each file has to stay."));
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
        say(tn(r.undoable, "Moved {0} copy to the Recycle Bin.", "Moved {0} copies to the Recycle Bin."), true);
      }
    } catch (e) {
      say(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet name={path ? t("Duplicate files in {0}", title(path)) : t("Duplicate files")} close={close}>
      {!groups ? (
        <div className="scroll">
          <p role="status">{t("Comparing files… {0}", step && t("{0} looked at", count(step.done)))}</p>
        </div>
      ) : !groups.length ? (
        <div className="scroll"><p>{t("No duplicates here.")}</p></div>
      ) : (
        <>
          <p>{t("These files have exactly the same content. Extra copies take up {0}. Tick the ones you don't need; one of each always stays.", size(wasted))}{!path && <>{" "}{t("Looked in Desktop, Documents, Downloads, Pictures, Music and Videos.")}</>}
          </p>
          <div className="trail">
            <button className="link" onClick={() => setPicked(new Set(groups.flatMap((g) => g.files.slice(1).map((f) => f.id))))}>{t("Tick all but the oldest")}</button>
            <button className="link" onClick={() => setPicked(new Set())}>{t("Untick all")}</button>
            <span />
            <button className="go" disabled={!picked.size || busy} onClick={() => void recycle()}>{picked.size ? t("Move {0} to Recycle Bin ({1})", count(picked.size), size(freed)) : t("Move to Recycle Bin")}</button>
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
                    <button className="link" onClick={(e) => (e.preventDefault(), go(parent(f.path)))}>{t("Open folder")}</button>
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
