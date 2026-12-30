import { Folder, FolderOpen } from "lucide-react";
import { useRef, useState } from "react";
import type { Say } from "./App";
import { api, type HomeInfo, type Recent } from "./api";
import { parent, size, title, when } from "./format";
import { FileIcon, PlaceIcon } from "./icons";
import { Heading } from "./Letters";

export const showsRecent = () => localStorage.getItem("recent") !== "off";
export const setShowsRecent = (on: boolean) => localStorage.setItem("recent", on ? "on" : "off");

/** The search box, with the files used last below it while it is in use. Typing narrows them down. */
function Finder({ search, text, go, say }: { search: React.ReactNode; text: string; go: (path: string) => void; say: Say }) {
  const [files, setFiles] = useState<Recent[]>([]);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const show = () => {
    if (open || !showsRecent()) return;
    setOpen(true);
    void api.recent().then(setFiles, () => {}); // searching works without them
  };
  const word = text.trim().toLowerCase();
  const shown = open ? files.filter((f) => title(f.path).toLowerCase().includes(word)) : [];
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      setOpen(false);
      box.current?.querySelector("input")?.focus();
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const all = [...box.current!.querySelectorAll<HTMLElement>("input, .recent > button:first-child")];
    const at = all.findIndex((x) => x === document.activeElement || x.parentElement!.contains(document.activeElement));
    all[at + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
    e.preventDefault();
  };
  return (
    <div className="finder" ref={box} onFocus={(e) => e.target instanceof HTMLInputElement && show()} onMouseDown={show} onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)} onKeyDown={keys}>
      {search}
      {shown.length > 0 && (
        <div className="recents">
          <Heading text="Recent files" />
          {shown.map((f) => (
            <div key={f.id} className="recent">
              <button title={`Open ${f.path}`} onClick={() => (setOpen(false), void api.openRecent(f.id).catch(say))}>
                <FileIcon name={title(f.path)} dir={false} size={22} />
                <span>
                  {title(f.path)}
                  <small>{title(parent(f.path))} · {when(f.at)}</small>
                </span>
              </button>
              <button className="icon" aria-label={`Show ${title(f.path)} in its folder`} title="Show in its folder" onClick={() => go(parent(f.path))}><FolderOpen size={16} /></button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

type Props = { home: HomeInfo; text: string; search: React.ReactNode; notice: React.ReactNode; favourites: string[]; go: (path: string) => void; say: Say };

export default function Home({ home, text, search, notice, favourites, go, say }: Props) {
  return (
    <div className="home">
      <Finder search={search} text={text} go={go} say={say} />
      {notice}
      <Heading text="Favourites" />
      {favourites.length ? (
        <div className="cards">
          {favourites.map((p) => (
            <button key={p} title={p} onClick={() => go(p)}>
              <Folder size={22} />
              <span>{title(p)}</span>
            </button>
          ))}
        </div>
      ) : (
        <p className="tip">Right-click a folder you use a lot and choose “Add to favourites”. It will be here and in the sidebar.</p>
      )}
      <Heading text="Folders" />
      <div className="cards">
        {home.places.map((p) => (
          <button key={p.path} onClick={() => go(p.path)}>
            <PlaceIcon kind={p.kind} size={22} />
            <span>{p.name}</span>
          </button>
        ))}
      </div>
      <Heading text="Drives" />
      <div className="cards">
        {home.drives.map((d) => (
          <button key={d.path} onClick={() => go(d.path)}>
            <PlaceIcon kind={d.kind} size={22} />
            <span>
              {d.name}
              {d.total > 0 && (
                <>
                  <i className="bar"><b style={{ width: `${100 - (d.free / d.total) * 100}%` }} className={d.free / d.total < 0.1 ? "full" : ""} /></i>
                  <small>{size(d.free)} free of {size(d.total)}</small>
                </>
              )}
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}
