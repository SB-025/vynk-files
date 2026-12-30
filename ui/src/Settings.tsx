import { languages, savedLanguage, setLanguage, t, told } from "./i18n";
import { useEffect, useRef, useState } from "react";
import { keepsTabs, setKeepsTabs, type Say } from "./App";
import { api, type Library } from "./api";
import { count, size } from "./format";
import { setShowsRecent, showsRecent } from "./Home";
import { Heading } from "./Letters";
import { applyMotion, applyTheme, savedMotion, savedTheme, type Theme } from "./theme";

const doing = { "": "", looking: t("Looking through your folders…"), reading: t("Reading files"), learning: t("Learning what files are about") };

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
      <div className="dialog" role="dialog" aria-label={t("Settings")} tabIndex={-1} ref={box} onKeyDown={(e) => e.key === "Escape" && close()}>
        <Heading text={t("Settings")} />
        <div className="switch">
          <b>{t("Appearance")}</b>
          <select aria-label={t("Appearance")} value={theme} onChange={(e) => (setTheme(e.target.value as Theme), applyTheme(e.target.value as Theme))}>
            <option value="dark">{t("Black and orange")}</option>
            <option value="light">{t("Light and orange")}</option>
            <option value="system">{t("Same as Windows")}</option>
          </select>
        </div>
        <div className="switch">
          <b>{t("Language")}</b>
          <select aria-label={t("Language")} value={savedLanguage()} onChange={(e) => setLanguage(e.target.value)}>
            <option value="">{t("Same as Windows")}</option>
            {Object.entries(languages).map(([l, name]) => <option key={l} value={l}>{name}</option>)}
          </select>
        </div>
        <label className="switch">
          <b>{t("Animated text")}</b>
          <input type="checkbox" checked={motion} onChange={(e) => (setMotion(e.target.checked), applyMotion(e.target.checked))} />
          <p>{t("Headings move when they appear. This also stays off when animation effects are off in Windows.")}</p>
        </label>
        <label className="switch">
          <b>{t("Recent files in search")}</b>
          <input type="checkbox" checked={recent} onChange={(e) => (setRecent(e.target.checked), setShowsRecent(e.target.checked))} />
          <p>{t("When you click the search box on Home, shows the files you opened last and what is new in your folders.")}</p>
        </label>
        <label className="switch">
          <b>{t("Open the last tabs again")}</b>
          <input type="checkbox" checked={tabs} onChange={(e) => (setTabs(e.target.checked), setKeepsTabs(e.target.checked))} />
          <p>{t("VynK Files starts with the tabs that were open when you closed it. Pinned tabs always come back.")}</p>
        </label>
        <label className="switch">
          <b>{t("Open folders with VynK Files")}</b>
          <input type="checkbox" checked={takes} onChange={(e) => void api.takesOver(e.target.checked).then(setTakes, say)} />
          <p>{t("Folders on the desktop and Windows key + E open here instead of in File Explorer. Turn it off at any time to go back.")}</p>
        </label>
        <div className="switch">
          <b>{t("Keyboard shortcuts")}</b>
          <button className="plain" onClick={openKeys}>{t("Change…")}</button>
          <p>{t("See all of them, and choose your own keys.")}</p>
        </div>
        <p>{t("The two features below look after Desktop, Documents, Downloads, Pictures, Music and Videos. What they store stays on this PC.")}</p>
        <label className="switch">
          <b>{t("Smart search")}</b>
          <input type="checkbox" checked={!!on?.smart} disabled={!lib} onChange={(e) => void set({ smart: e.target.checked })} />
          <p>{t("Finds documents and pictures by the words in them, and by what they are about. The first time, it downloads a 23 MB language model. Turning it off deletes everything it has stored about your files.")}</p>
          {on?.smart && <p>{t("{0} files can be searched.", count(lib!.files))}</p>}
        </label>
        <label className="switch">
          <b>{t("File history")}</b>
          <input type="checkbox" checked={!!on?.history} disabled={!lib} onChange={(e) => void set({ history: e.target.checked })} />
          <p>{t("Keeps earlier versions of your documents while VynK Files is open, up to 50 of each file and 5 GB in all. To get one back, right-click a file and choose Previous versions. It is no backup: it won't survive a broken drive.")}</p>
        </label>
        {lib && lib.versions > 0 && (
          <p>{t("{0} versions take up {1}.", count(lib.versions), size(lib.stored))}{" "}{asking ? (
              <>{t("Delete them all? This can't be undone.")}{" "}<button className="link bad" onClick={() => void api.forgetVersions().then(setLib, say).finally(() => setAsking(false))}>{t("Delete all versions")}</button>{" "}
                <button className="link" onClick={() => setAsking(false)}>{t("Keep them")}</button>
              </>
            ) : (
              <button className="link" onClick={() => setAsking(true)}>{t("Delete them…")}</button>
            )}
          </p>
        )}
        {lib?.doing && <p role="status">{doing[lib.doing]}{lib.left > 0 && t(": {0} to go", count(lib.left))}</p>}
        {lib?.problem && <p className="bad">{told(lib.problem)}</p>}
        <div className="end">
          <button className="plain" onClick={close}>{t("Close")}</button>
        </div>
      </div>
    </div>
  );
}
