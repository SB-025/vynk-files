import { Folder, FolderOpen } from "lucide-react";
import { useEffect, useState } from "react";
import type { Say } from "./App";
import { api, type HomeInfo, type Recent } from "./api";
import { parent, size, title, when } from "./format";
import { FileIcon, PlaceIcon } from "./icons";
import { Heading } from "./Letters";

export const showsRecent = () => localStorage.getItem("recent") !== "off";
/** Told to Home when the setting changes behind the Settings window. */
export const setShowsRecent = (on: boolean) => {
  localStorage.setItem("recent", on ? "on" : "off");
  window.dispatchEvent(new Event("recent"));
};

function RecentFiles({ visible, go, say }: { visible: boolean; go: (path: string) => void; say: Say }) {
  const [files, setFiles] = useState<Recent[]>([]);
  useEffect(() => {
    if (!visible) return;
    let gone = false;
    const load = () => (showsRecent() ? api.recent().then((f) => gone || setFiles(f), () => {}) : setFiles([])); // Home is of use without them
    void load();
    // something may have been opened or downloaded in the meantime
    window.addEventListener("focus", load);
    window.addEventListener("recent", load);
    return () => {
      gone = true;
      window.removeEventListener("focus", load);
      window.removeEventListener("recent", load);
    };
  }, [visible]);
  if (!files.length) return null;
  return (
    <>
      <Heading text="Recent files" />
      <div className="recents">
        {files.map((f) => (
          <div key={f.id} className="recent">
            <button title={`Open ${f.path}`} onClick={() => void api.openRecent(f.id).catch(say)}>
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
    </>
  );
}

type Props = { home: HomeInfo; visible: boolean; search: React.ReactNode; notice: React.ReactNode; favourites: string[]; go: (path: string) => void; say: Say };

export default function Home({ home, visible, search, notice, favourites, go, say }: Props) {
  return (
    <div className="home">
      {search}
      {notice}
      <RecentFiles visible={visible} go={go} say={say} />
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
