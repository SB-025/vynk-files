import { useEffect, useRef, useState } from "react";
import { keepsTabs, setKeepsTabs, type Say } from "./App";
import { api, type Library } from "./api";
import { count, size } from "./format";
import { setShowsRecent, showsRecent } from "./Home";
import { Heading } from "./Letters";
import { applyMotion, applyTheme, savedMotion, savedTheme, type Theme } from "./theme";

const doing = { "": "", looking: "Looking through your folders…", reading: "Reading files", learning: "Learning what files are about" };

export default function Settings({ close, say, openKeys }: { close: () => void; say: Say; openKeys: () => void }) {
  const [lib, setLib] = useState<Library | null>(null);
  const [theme, setTheme] = useState(savedTheme);
  const [motion, setMotion] = useState(savedMotion);
  const [recent, setRecent] = useState(showsRecent);
  const [tabs, setTabs] = useState(keepsTabs);
  const [takes, setTakes] = useState(false);
  useEffect(() => void api.takesOver().then(setTakes, () => {}), []);
  const [asking, setAsking] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.focus();
    const load = () => api.library().then(setLib, say);
    void load();
    const timer = setInterval(load, 1000);
    return () => clearInterval(timer);
  }, [say]);
  const set = (part: Partial<Library["settings"]>) => lib && api.setLibrary({ ...lib.settings, ...part }).then(setLib, say);
  const on = lib?.settings;

  return (
    <div className="veil peek" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="dialog" role="dialog" aria-label="Settings" tabIndex={-1} ref={box} onKeyDown={(e) => e.key === "Escape" && close()}>
        <Heading text="Settings" />
        <div className="switch">
          <b>Appearance</b>
          <select aria-label="Appearance" value={theme} onChange={(e) => (setTheme(e.target.value as Theme), applyTheme(e.target.value as Theme))}>
            <option value="dark">Black and orange</option>
            <option value="light">Light and orange</option>
            <option value="system">Same as Windows</option>
          </select>
        </div>
        <label className="switch">
          <b>Animated text</b>
          <input type="checkbox" checked={motion} onChange={(e) => (setMotion(e.target.checked), applyMotion(e.target.checked))} />
          <p>Headings move when they appear. This also stays off when animation effects are off in Windows.</p>
        </label>
        <label className="switch">
          <b>Recent files in search</b>
          <input type="checkbox" checked={recent} onChange={(e) => (setRecent(e.target.checked), setShowsRecent(e.target.checked))} />
          <p>When you click the search box on Home, shows the files you opened last and what is new in your folders.</p>
        </label>
        <label className="switch">
          <b>Open the last tabs again</b>
          <input type="checkbox" checked={tabs} onChange={(e) => (setTabs(e.target.checked), setKeepsTabs(e.target.checked))} />
          <p>VynK Files starts with the tabs that were open when you closed it. Pinned tabs always come back.</p>
        </label>
        <label className="switch">
          <b>Open folders with VynK Files</b>
          <input type="checkbox" checked={takes} onChange={(e) => void api.takesOver(e.target.checked).then(setTakes, say)} />
          <p>Folders on the desktop and Windows key + E open here instead of in File Explorer. Turn it off at any time to go back.</p>
        </label>
        <div className="switch">
          <b>Keyboard shortcuts</b>
          <button className="plain" onClick={openKeys}>Change…</button>
          <p>See all of them, and choose your own keys.</p>
        </div>
        <p>The two features below look after Desktop, Documents, Downloads, Pictures, Music and Videos. What they store stays on this PC.</p>
        <label className="switch">
          <b>Smart search</b>
          <input type="checkbox" checked={!!on?.smart} disabled={!lib} onChange={(e) => void set({ smart: e.target.checked })} />
          <p>Finds documents and pictures by the words in them, and by what they are about. The first time, it downloads a 23 MB language model. Turning it off deletes everything it has stored about your files.</p>
          {on?.smart && <p>{count(lib!.files)} files can be searched.</p>}
        </label>
        <label className="switch">
          <b>File history</b>
          <input type="checkbox" checked={!!on?.history} disabled={!lib} onChange={(e) => void set({ history: e.target.checked })} />
          <p>Keeps earlier versions of your documents while VynK Files is open, up to 50 of each file and 5 GB in all. To get one back, right-click a file and choose Previous versions. It is no backup: it won't survive a broken drive.</p>
        </label>
        {lib && lib.versions > 0 && (
          <p>
            {count(lib.versions)} versions take up {size(lib.stored)}.{" "}
            {asking ? (
              <>
                Delete them all? This can't be undone.{" "}
                <button className="link bad" onClick={() => void api.forgetVersions().then(setLib, say).finally(() => setAsking(false))}>Delete all versions</button>{" "}
                <button className="link" onClick={() => setAsking(false)}>Keep them</button>
              </>
            ) : (
              <button className="link" onClick={() => setAsking(true)}>Delete them…</button>
            )}
          </p>
        )}
        {lib?.doing && <p role="status">{doing[lib.doing]}{lib.left > 0 && `: ${count(lib.left)} to go`}</p>}
        {lib?.problem && <p className="bad">{lib.problem}</p>}
        <div className="end">
          <button className="plain" onClick={close}>Close</button>
        </div>
      </div>
    </div>
  );
}
