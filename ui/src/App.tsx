import { t, tn, told } from "./i18n";
import { ArrowDownWideNarrow, ChartPie, CirclePlus, Copy, Folder, Home as HomeIcon, Pin, MonitorSmartphone, Plus, Settings as Cog, Sparkles, Trash2, X } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, type HomeInfo, type Place, type Question } from "./api";
import Browser from "./Browser";
import Connect from "./Connect";
import { BIN, isPlace, items, size, parseSearch, searchPath, title } from "./format";
import { PlaceIcon } from "./icons";
import { commandOf, keyOf, withKey } from "./keys";
import Shortcuts from "./Shortcuts";
import Nearby, { type Parcel } from "./Nearby";
import Rules from "./Rules";
import Popup, { colours } from "./Popup";
import Settings from "./Settings";
import { Heading } from "./Letters";
import { Duplicates, Space } from "./Tools";
import { base, dragging, label, nextJob, report, useStep } from "./job";

/** `history` holds folder paths; "" is Home. The engine knows a pane by its id. */
type Pane = { id: number; history: string[]; at: number };
/** One pane, or two side by side. `focus` is the one that keys and the sidebar act on. */
type Tab = { id: number; panes: Pane[]; focus: number; pinned?: boolean; comparing?: boolean };
type State = { tabs: Tab[]; active: number };
/** Asks before something that can't be taken back. */
export type Ask = (title: string, text: string, yes: string) => Promise<boolean>;
export type Say = (what: unknown, undo?: boolean) => void;

/** Smart folders: searches with a name. */
type Smart = { name: string; path: string };
const savedSmart = (): Smart[] => {
  try {
    const list = JSON.parse(localStorage.getItem("smart") ?? "");
    if (Array.isArray(list)) return list;
  } catch {
    // the first start
  }
  return [["pdfs this month", t("PDFs this month")], ["photos this month", t("Photos this month")], ["files over 500 mb", t("Files over 500 MB")]].map(([text, name]) => ({ name, path: searchPath("", text) }));
};

/** Folders the user wants at hand. */
const savedFavourites = (): string[] => {
  try {
    const list = JSON.parse(localStorage.getItem("favourites") ?? "");
    if (Array.isArray(list)) return list;
  } catch {
    // none yet
  }
  return [];
};
export type Tool = { kind: "space" | "duplicates" | "rules" | "send"; path: string; parcel?: Parcel };
/** Shows long work with its progress and a way to stop it. */
export type Work = <T>(label: string, f: (job: number) => Promise<T>) => Promise<T>;

let nextId = base + 1;
const newPane = (path = ""): Pane => ({ id: nextId++, history: [path], at: 0 });
const newTab = (path = ""): Tab => ({ id: nextId++, panes: [newPane(path)], focus: 0 });
const pathOf = (p: Pane) => p.history[p.at];

/** Tabs as they are kept for the next start. A search isn't run again: its folder is opened. */
type Kept = { paths: string[]; pinned?: boolean };
const keep = (t: Tab): Kept => ({ paths: t.panes.map((p) => parseSearch(pathOf(p))?.base ?? pathOf(p)), pinned: t.pinned });
const back = (k: Kept): Tab => ({ ...newTab(), panes: k.paths.slice(0, 2).map((p) => newPane(p)), pinned: k.pinned });
export const keepsTabs = () => localStorage.getItem("keep-tabs") !== "no";
export const setKeepsTabs = (on: boolean) => localStorage.setItem("keep-tabs", on ? "yes" : "no");
/** For the next start, and for this window when it only loads again. */
const keepTabs = (list: string) => {
  sessionStorage.setItem("tabs", list);
  if (base === 0) localStorage.setItem("tabs", list);
};
const firstTabs = (given: string | null): State => {
  const here = sessionStorage.getItem("tabs");
  if (here) {
    const { tabs, active } = JSON.parse(here) as { tabs: Kept[]; active: number };
    const list = tabs.map(back);
    return { tabs: list, active: (list[active] ?? list[0]).id };
  }
  if (given) {
    const list = (JSON.parse(given) as Kept[]).map(back);
    return { tabs: list, active: list[0].id };
  }
  try {
    const { tabs, active } = JSON.parse(localStorage.getItem("tabs") ?? "") as { tabs: Kept[]; active: number };
    // pinned ones always come back
    const list = tabs.filter((t) => t.paths?.length && t.paths.every((p) => typeof p === "string") && (t.pinned || keepsTabs())).map(back);
    if (list.length) return { tabs: list, active: (keepsTabs() ? (list[active] ?? list[0]) : list[0]).id };
  } catch {
    // the first start
  }
  const t = newTab();
  return { tabs: [t], active: t.id };
};

export default function App({ given }: { given: string | null }) {
  const [{ tabs, active }, setState] = useState<State>(() => firstTabs(given));
  // only the first window is there again at the next start
  useEffect(() => void (keepTabs(JSON.stringify({ tabs: tabs.map(keep), active: tabs.findIndex((t) => t.id === active) }))), [tabs, active]);
  const closed = useRef<Kept[]>([]);
  const [tabMenu, setTabMenu] = useState<{ x: number; y: number; tab: Tab } | null>(null);
  const dragged = useRef<number | null>(null);
  const [home, setHome] = useState<HomeInfo>({ places: [], drives: [], clouds: [], discs: [], remotes: [] });
  const [toast, setToast] = useState<{ text: string; undo?: boolean } | null>(null);
  const toastTimer = useRef(0);
  const [settings, setSettings] = useState(false);
  const [keys, setKeys] = useState(false);
  const [tool, setTool] = useState<Tool | null>(null);
  const [work, setWork] = useState<{ job: number; label: string }[]>([]);
  const [closing, setClosing] = useState(false);
  const [phones, setPhones] = useState<Place[]>([]);
  const [connecting, setConnecting] = useState(false);
  const [question, setQuestion] = useState<{ title: string; text: string; yes: string; answer: (yes: boolean) => void } | null>(null);
  const ask = useCallback<Ask>((title, text, yes) => new Promise((done) => setQuestion({ title, text, yes, answer: (y) => (setQuestion(null), done(y)) })), []);
  /** Copies of files from elsewhere that were saved in another program. */
  const [copies, setCopies] = useState<[number, string, string][]>([]);
  useEffect(() => {
    const off = listen<{ window: string; what: [number, string, string] }>("copy-saved", ({ payload: p }) => p.window === label && setCopies((c) => [...c.filter((x) => x[0] !== p.what[0]), p.what]));
    return () => void off.then((f) => f());
  }, []);
  /** What another PC wants to know. */
  const [asked, setAsked] = useState<{ id: number; question: Question }[]>([]);
  const answer = (id: number, yes: boolean) => (setAsked((l) => l.filter((q) => q.id !== id)), void api.answer(id, yes));
  const busyDialog = asked.length > 0 || settings || keys || !!tool || closing || connecting || !!question;
  const runWork = useCallback<Work>(async (label, f) => {
    const job = nextJob();
    setWork((w) => [...w, { job, label }]);
    try {
      return await f(job);
    } finally {
      setWork((w) => w.filter((x) => x.job !== job));
    }
  }, []);
  useEffect(() => {
    const off = listen("still-busy", () => setClosing(true));
    return () => void off.then((f) => f());
  }, []);
  useEffect(() => {
    const mine = <T,>(event: string, f: (what: T) => void) => listen<{ window: string; what: T }>(event, ({ payload: p }) => p.window === label && f(p.what));
    const all = [
      mine<{ id: number; question: Question }>("nearby-asks", (q) => setAsked((l) => [...l, q])),
      mine<[number, string]>("nearby-arriving", ([job, from]) => setWork((w) => [...w, { job, label: t("Receiving from {0}", from) }])),
      mine<{ from: string; items: number; folder: string | null; problem: string | null }>("nearby-arrived", (a) => say(a.problem ?? t("{0} from {1} arrived in {2}.", items(a.items), a.from, title(a.folder ?? "")), !a.problem)),
      listen<number>("nearby-over", ({ payload: id }) => (setAsked((l) => l.filter((q) => q.id !== id)), setWork((w) => w.filter((x) => x.job !== id)))),
    ];
    return () => all.forEach((off) => void off.then((f) => f()));
  }, []);
  useEffect(() => {
    const off = listen<{ window: string; what: number }>("rules-ran", ({ payload: p }) => p.window === label && say(t("Your folder rules sorted {0}.", items(p.what)), true));
    return () => void off.then((f) => f());
  }, []);
  const [favourites, setFavourites] = useState(savedFavourites);
  const toggleFavourite = useCallback((path: string) => {
    setFavourites((old) => {
      const list = old.includes(path) ? old.filter((p) => p !== path) : [...old, path];
      localStorage.setItem("favourites", JSON.stringify(list));
      return list;
    });
  }, []);
  const [smart, setSmart] = useState(savedSmart);
  // the same in every window
  useEffect(() => {
    const changed = (e: StorageEvent) => {
      if (e.key === "favourites") setFavourites(savedFavourites());
      if (e.key === "smart") setSmart(savedSmart());
    };
    window.addEventListener("storage", changed);
    return () => window.removeEventListener("storage", changed);
  }, []);
  const keepSmart = useCallback((list: Smart[]) => {
    localStorage.setItem("smart", JSON.stringify(list));
    setSmart(list);
  }, []);

  const say = useCallback<Say>((what, undo) => {
    setToast({ text: told(what), undo });
    clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 7000);
  }, []);
  const undo = useCallback(() => void api.undo().then(say, say), [say]);

  const redo = useCallback(() => void api.undo(true).then(say, say), [say]);

  const loadHome = useCallback(() => {
    void api.home().then(setHome, say);
    void api.phones().then(setPhones, () => {}); // none, then
  }, [say]);
  useEffect(() => {
    loadHome();
    // a USB stick may have come or gone while another window was in front
    window.addEventListener("focus", loadHome);
    return () => window.removeEventListener("focus", loadHome);
  }, [loadHome]);

  const change = useCallback((id: number, f: (t: Tab) => Tab) => setState((s) => ({ ...s, tabs: s.tabs.map((t) => (t.id === id ? f(t) : t)) })), []);
  const go = useCallback((pane: number, to: string | number) => {
    const move = (p: Pane): Pane => {
      if (p.id !== pane) return p;
      if (typeof to === "number") return { ...p, at: Math.min(Math.max(p.at + to, 0), p.history.length - 1) };
      if (pathOf(p) === to) return p;
      return { ...p, history: [...p.history.slice(0, p.at + 1), to], at: p.at + 1 };
    };
    setState((s) => ({ ...s, tabs: s.tabs.map((t) => (t.panes.some((p) => p.id === pane) ? { ...t, panes: t.panes.map(move) } : t)) }));
  }, []);
  const openTab = useCallback((path = "") => {
    const t = newTab(path);
    setState((s) => ({ tabs: [...s.tabs, t], active: t.id }));
  }, []);
  // folders that Windows wants opened, now or while running
  useEffect(() => {
    api.startedWith().then((p) => p && openTab(p), say);
    const off = listen<{ window: string; what: string }>("open-folder", (e) => e.payload.window === label && openTab(e.payload.what));
    return () => void off.then((f) => f());
  }, [openTab, say]);
  const closeTab = useCallback(
    (tab: Tab) => {
      closed.current.push(keep(tab));
      tab.panes.forEach((p) => void api.closeTab(p.id));
      setState((s) => {
        const at = s.tabs.findIndex((t) => t.id === tab.id);
        let rest = s.tabs.filter((t) => t.id !== tab.id);
        if (!rest.length) rest = [newTab()];
        return { tabs: rest, active: s.active === tab.id ? rest[Math.min(at, rest.length - 1)].id : s.active };
      });
    },
    [],
  );
  /** A tab goes on in a window of its own. */
  const pullOut = (tab: Tab, at: [number, number] | null) =>
    void api.newWindow(JSON.stringify([keep(tab)]), at).then(() => (closeTab(tab), closed.current.pop()), say);
  const add = (t: Tab) => setState((s) => ({ tabs: [...s.tabs, t], active: t.id }));
  const reopen = () => {
    const last = closed.current.pop();
    if (last) add(back(last));
  };
  /** Pinned tabs stand first. */
  const pin = (tab: Tab) =>
    setState((s) => {
      const tabs = s.tabs.map((t) => (t.id === tab.id ? { ...t, pinned: !t.pinned } : t));
      return { ...s, tabs: [...tabs.filter((t) => t.pinned), ...tabs.filter((t) => !t.pinned)] };
    });
  /** A dragged tab changes places with those it passes, but pinned ones stay among themselves. */
  const passes = (over: Tab) =>
    setState((s) => {
      const from = s.tabs.findIndex((t) => t.id === dragged.current);
      const to = s.tabs.findIndex((t) => t.id === over.id);
      if (from < 0 || to < 0 || from === to || !s.tabs[from].pinned !== !s.tabs[to].pinned) return s;
      const tabs = [...s.tabs];
      tabs.splice(to, 0, ...tabs.splice(from, 1));
      return { ...s, tabs };
    });
  /** Opens a second pane on the same folder, or closes the one that is not in use. */
  const split = useCallback(
    (tab: Tab) => {
      const [here, other] = [tab.panes[tab.focus], tab.panes[1 - tab.focus]];
      if (other) void api.closeTab(other.id);
      const second = newPane(pathOf(here));
      change(tab.id, (t) => (other ? { ...t, panes: [here], focus: 0, comparing: false } : { ...t, panes: [here, second], focus: 1 }));
    },
    [change],
  );

  const saveBack = async ([copy, name, place]: [number, string, string]) => {
    setCopies((c) => c.filter((x) => x[0] !== copy));
    try {
      const r = await runWork(t("Saving {0}", name), (job) => api.saveBack(copy, job));
      if (r.done) say(place === "archive" ? t("\"{0}\" is saved in the archive.", name) : t("\"{0}\" is saved.", name), r.undoable > 0);
    } catch (e) {
      say(e);
      setCopies((c) => [...c, [copy, name, place]]);
    }
  };
  /** Away from places that are no longer there. */
  const leave = (top: string) => tabs.forEach((t) => t.panes.forEach((p) => `${pathOf(p)}\\`.startsWith(top.endsWith("\\") ? top : `${top}\\`) && go(p.id, "")));
  const eject = (drive: string) => (leave(drive), void api.eject(drive).then(loadHome, say));
  const disconnect = async (c: Place) => {
    if (!(await ask(t("Remove {0}?", c.name), t("VynK Files forgets this connection and its password. Nothing on the server or in the account is deleted."), t("Remove")))) return;
    leave(c.path);
    void api.disconnect(c.name).then(loadHome, say);
  };

  const here = tabs.find((t) => t.id === active)!;
  const pane = here.panes[here.focus];
  const herePath = pathOf(pane);

  const onKey = (e: KeyboardEvent) => {
    if (busyDialog || tabMenu) return;
    const typing = e.target instanceof HTMLInputElement;
    const turn = (by: number) =>
      setState((s) => {
        const at = s.tabs.findIndex((t) => t.id === s.active);
        return { ...s, active: s.tabs[(at + by + s.tabs.length) % s.tabs.length].id };
      });
    const does: Partial<Record<NonNullable<ReturnType<typeof commandOf>>, () => unknown>> = {
      newTab: () => openTab(),
      reopenTab: reopen,
      closeTab: () => closeTab(here),
      nextTab: () => turn(1),
      lastTab: () => turn(-1),
      panes: () => split(here),
      settings: () => setSettings(true),
      ...(here.panes[1] && {
        compare: () => change(active, (t) => ({ ...t, comparing: !t.comparing })),
        otherPane: () => change(active, (t) => ({ ...t, focus: 1 - t.focus })),
      }),
      ...(!typing && { undo: () => e.repeat || undo(), redo: () => e.repeat || redo() }),
    };
    const what = commandOf(e);
    const act = what && does[what];
    if (act) act();
    // the web view's own shortcuts have no place in a file manager
    else if (!e.ctrlKey || e.altKey || !["r", "p", "g", "j", "h", "+", "-", "0"].includes(e.key.toLowerCase())) return;
    e.preventDefault();
  };
  const dropRef = useRef((_id: number, _at: [number, number]) => {});
  dropRef.current = (id, at) => {
    const tab = tabs.find((t) => t.id === id);
    if (tab && tabs.length > 1) pullOut(tab, at);
  };
  const keyRef = useRef(onKey);
  keyRef.current = onKey;
  useEffect(() => {
    const key = (e: KeyboardEvent) => keyRef.current(e);
    // a tab let go outside the window gets a window of its own; the mouse is followed there while its button is down
    const drop = (e: MouseEvent) => {
      const out = e.clientX < 0 || e.clientY < 0 || e.clientX > innerWidth || e.clientY > innerHeight;
      if (dragged.current !== null && out) dropRef.current(dragged.current, [Math.max(0, e.screenX - 120), Math.max(0, e.screenY - 16)]);
      dragged.current = null;
    };
    window.addEventListener("mouseup", drop);
    const menu = (e: MouseEvent) => {
      if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
    };
    window.addEventListener("keydown", key);
    window.addEventListener("contextmenu", menu);
    return () => {
      window.removeEventListener("mouseup", drop);
      window.removeEventListener("keydown", key);
      window.removeEventListener("contextmenu", menu);
    };
  }, []);

  // ---------------------------------------------------------------- files dropped on the sidebar, a tab or another folder that shows
  const [hint, setHint] = useState("");
  const dropped = useRef((_files: string[], _to: string) => {});
  dropped.current = (files, to) => {
    const what = to === BIN ? t("Moved # to the Recycle Bin.") : dragging.from === null ? t("Copied # into {0}.", title(to)) : t("Put # into {0}.", title(to));
    void runWork(to === BIN ? t("Deleting") : t("Copying to {0}", title(to)), (job) => api.dropFiles(pane.id, files, null, dragging.from !== null, job, to)).then((r) => report(say, r, what), say);
  };
  useEffect(() => {
    let [lit, timer]: [Element | null, number] = [null, 0];
    const light = (el: Element | null) => {
      if (el === lit) return;
      lit?.classList.remove("target");
      clearTimeout(timer);
      lit = el;
      el?.classList.add("target");
      const to = (el as HTMLElement | null)?.dataset.drop;
      setHint(!to ? "" : to === BIN ? t("Move to the Recycle Bin") : dragging.from !== null ? t("Move to {0} (hold Ctrl to copy)", title(to)) : t("Copy to {0} (hold Shift to move)", title(to)));
      // staying on a tab brings it to the front
      const tab = Number((el as HTMLElement | null)?.dataset.tab ?? 0);
      if (tab) timer = window.setTimeout(() => setState((s) => ({ ...s, active: tab })), 700);
    };
    const off = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === "leave") return light(null);
      const el = document.elementFromPoint(p.position.x / devicePixelRatio, p.position.y / devicePixelRatio)?.closest<HTMLElement>("[data-drop]") ?? null;
      light(p.type === "drop" ? null : el);
      if (p.type === "drop" && el?.dataset.drop && p.paths.length) dropped.current(p.paths, el.dataset.drop);
    });
    return () => (light(null), void off.then((f) => f()));
  }, []);
  /** Where files let go here are put. Not on Home, and not in a search. */
  const takes = (path: string) => (parseSearch(path) ? "" : path);

  const side = (path: string, name: string, icon: React.ReactNode) => (
    <button
      key={path}
      className={herePath === path ? "side on" : "side"}
      title={path === BIN ? name : path || name}
      data-drop={takes(path) || undefined}
      onClick={() => go(pane.id, path)}
      onAuxClick={(e) => e.button === 1 && openTab(path)}
    >
      {icon}
      <span>{name}</span>
    </button>
  );
  const tabTitle = (t: Tab) => t.panes.map((p) => title(pathOf(p))).join(" | ");
  const tabHint = (tab: Tab) => tab.panes.map((p) => (parseSearch(pathOf(p)) ? title(pathOf(p)) : pathOf(p) || t("Home"))).join("\n");

  return (
    <div className="app">
      <div className="tabs" role="tablist">
        {tabs.map((one) => (
          <div
            key={one.id}
            role="tab"
            aria-selected={one.id === active}
            className={`tab${one.id === active ? " on" : ""}${one.pinned ? " pinned" : ""}`}
            title={tabHint(one)}
            data-tab={one.id}
            data-drop={takes(pathOf(one.panes[one.focus]))}
            onMouseDown={(e) => {
              if (e.button !== 0) return;
              dragged.current = one.id;
              setState((s) => ({ ...s, active: one.id }));
            }}
            onMouseEnter={(e) => (e.buttons === 1 ? passes(one) : (dragged.current = null))}
            onContextMenu={(e) => setTabMenu({ x: e.clientX, y: e.clientY, tab: one })}
            onAuxClick={(e) => e.button === 1 && !one.pinned && closeTab(one)}
          >
            <span>{tabTitle(one)}</span>
            {one.pinned ? (
              <button aria-label={t("Unpin tab")} title={t("Unpin")} onMouseDown={(e) => e.stopPropagation()} onClick={() => pin(one)}>
                <Pin size={13} />
              </button>
            ) : (
              <button aria-label={t("Close tab")} onMouseDown={(e) => e.stopPropagation()} onClick={() => closeTab(one)}>
                <X size={14} />
              </button>
            )}
          </div>
        ))}
        <button className="icon" aria-label={t("New tab")} title={withKey(t("New tab"), "newTab")} onClick={() => openTab()}>
          <Plus size={16} />
        </button>
      </div>
      <nav className="sidebar" aria-label={t("Places")}>
        {side("", t("Home"), <HomeIcon size={17} />)}
        {favourites.length > 0 && <h2>{t("Favourites")}</h2>}
        {favourites.map((p) => (
          <div key={p} className="smart">
            {side(p, title(p), <Folder size={17} />)}
            <button aria-label={t("Remove {0} from favourites", title(p))} title={t("Remove from favourites. The folder isn't deleted.")} onClick={() => toggleFavourite(p)}>
              <X size={14} />
            </button>
          </div>
        ))}
        <h2>{t("Folders")}</h2>
        {home.places.map((p) => side(p.path, t(p.name), <PlaceIcon kind={p.kind} />))}
        {side(BIN, t("Recycle Bin"), <Trash2 size={17} />)}
        <h2>{t("Drives")}</h2>
        {home.drives.map((d) =>
          home.discs.includes(d.path) ? (
            <div key={d.path} className="smart">
              {side(d.path, d.name, <PlaceIcon kind={d.kind} />)}
              <button aria-label={t("Eject {0}", d.name)} title={t("Eject. The disc image file stays.")} onClick={() => eject(d.path)}>
                <X size={14} />
              </button>
            </div>
          ) : (
            side(d.path, d.name, <PlaceIcon kind={d.kind} />)
          ),
        )}
        {phones.length > 0 && <h2>{t("Phones")}</h2>}
        {phones.map((p) => side(p.path, p.name, <PlaceIcon kind={p.kind} />))}
        <h2>{t("Cloud and servers")}</h2>
        {home.clouds.map((c) => side(c.path, c.name, <PlaceIcon kind={c.kind} />))}
        {home.remotes.map((c) => (
          <div key={c.path} className="smart">
            {side(c.path, c.name, <PlaceIcon kind={c.kind} />)}
            <button aria-label={t("Remove the connection {0}", c.name)} title={t("Remove this connection. Nothing there is deleted.")} onClick={() => void disconnect(c)}>
              <X size={14} />
            </button>
          </div>
        ))}
        <button className="side" onClick={() => setConnecting(true)}>
          <CirclePlus size={17} />
          <span>{t("Add…")}</span>
        </button>
        {smart.length > 0 && <h2>{t("Smart folders")}</h2>}
        {smart.map((f) => (
          <div key={f.path} className="smart">
            {side(f.path, f.name, <Sparkles size={17} />)}
            <button aria-label={t("Remove {0}", f.name)} title={t("Remove from this list. No files are deleted.")} onClick={() => keepSmart(smart.filter((x) => x !== f))}>
              <X size={14} />
            </button>
          </div>
        ))}
        <h2>{t("Tags")}</h2>
        <div className="dots">
          {colours.map((c) => (
            <button key={c} className={`dot t-${c}${herePath === searchPath("", `tag:${c}`) ? " on" : ""}`} aria-label={t("Everything tagged {0}", c)} title={t("Everything tagged {0}", c)} onClick={() => go(pane.id, searchPath("", `tag:${c}`))} />
          ))}
        </div>
        <h2>{t("Tools")}</h2>
        <button className="side" onClick={() => setTool({ kind: "space", path: home.drives[0]?.path ?? "" })}>
          <ChartPie size={17} />
          <span>{t("Disk space")}</span>
        </button>
        <button className="side" onClick={() => setTool({ kind: "duplicates", path: "" })}>
          <Copy size={17} />
          <span>{t("Duplicate files")}</span>
        </button>
        <button className="side" onClick={() => setTool({ kind: "rules", path: herePath && !parseSearch(herePath) && !isPlace(herePath) ? herePath : (home.places.find((p) => p.kind === "downloads")?.path ?? "") })}>
          <ArrowDownWideNarrow size={17} />
          <span>{t("Folder rules")}</span>
        </button>
        <button className="side" onClick={() => setTool({ kind: "send", path: "" })}>
          <MonitorSmartphone size={17} />
          <span>{t("Other PCs")}</span>
        </button>
        <button className="side foot" onClick={() => setSettings(true)}>
          <Cog size={17} />
          <span>{t("Settings")}</span>
        </button>
      </nav>
      <main>
        {tabs.map((t) => (
          <div key={t.id} className="panes" style={{ visibility: t.id === active ? "visible" : "hidden" }}>
            {t.panes.map((p, i) => (
              <Browser
                key={p.id}
                tab={p.id}
                visible={t.id === active}
                active={t.id === active && i === t.focus && !busyDialog}
                other={t.panes[1 - i] ? { id: t.panes[1 - i].id, path: pathOf(t.panes[1 - i]) } : null}
                path={pathOf(p)}
                canBack={p.at > 0}
                canForward={p.at < p.history.length - 1}
                home={home}
                go={go}
                openTab={openTab}
                focusPane={() => t.focus !== i && change(t.id, (x) => ({ ...x, focus: i }))}
                split={() => split({ ...t, focus: i })}
                comparing={!!t.comparing && !!t.panes[1]}
                compare={() => change(t.id, (x) => ({ ...x, comparing: !x.comparing }))}
                say={say}
                ask={ask}
                isSaved={smart.some((f) => f.path === pathOf(p))}
                saveSearch={(name) => keepSmart([...smart, { name, path: pathOf(p) }])}
                openSettings={() => setSettings(true)}
                favourites={favourites}
                toggleFavourite={toggleFavourite}
                openTool={setTool}
                work={runWork}
              />
            ))}
          </div>
        ))}
      </main>
      {tabMenu && (
        <Popup
          at={tabMenu}
          close={() => setTabMenu(null)}
          list={[
            [tabMenu.tab.pinned ? t("Unpin") : t("Pin"), "", () => pin(tabMenu.tab)],
            [t("Open another like this"), "", () => add({ ...back(keep(tabMenu.tab)), pinned: false })],
            ...(tabs.length > 1 ? [[t("Move to a new window"), "", () => pullOut(tabMenu.tab, null)] as [string, string, () => unknown]] : []),
            [t("Reopen closed tab"), keyOf("reopenTab"), reopen],
            null,
            [t("Close"), keyOf("closeTab"), () => closeTab(tabMenu.tab)],
            [t("Close the others"), "", () => tabs.filter((t) => t.id !== tabMenu.tab.id && !t.pinned).forEach(closeTab)],
          ]}
        />
      )}
      {settings && <Settings close={() => setSettings(false)} say={say} openKeys={() => (setSettings(false), setKeys(true))} />}
      {keys && <Shortcuts close={() => setKeys(false)} />}
      {tool?.kind === "rules" && <Rules folder={tool.path} close={() => setTool(null)} say={say} work={runWork} />}
      {tool?.kind === "space" && <Space path={tool.path} drives={home.drives} close={() => setTool(null)} say={say} go={(p) => (setTool(null), go(pane.id, p))} />}
      {tool?.kind === "duplicates" && <Duplicates path={tool.path} close={() => setTool(null)} say={say} go={(p) => (setTool(null), go(pane.id, p))} />}
      {connecting && <Connect close={() => setConnecting(false)} work={runWork} done={(p) => (setConnecting(false), loadHome(), go(pane.id, p))} />}
      {tool?.kind === "send" && <Nearby parcel={tool.parcel} close={() => setTool(null)} say={say} work={runWork} />}
      {asked.slice(0, 1).map(({ id, question: q }) => (
        <div key={id} className="veil peek" onKeyDown={(e) => e.key === "Escape" && answer(id, false)}>
          <div className="dialog" role="alertdialog" aria-label={q.kind === "pair" ? t("Pair") : t("Take files")}>
            {q.kind === "pair" ? (
              <>
                <Heading text={t("Pair with {0}?", q.name)} />
                <p>{t("Both PCs must show this code. Say yes only if they are the same.")}</p>
                <p className="code">{q.code}</p>
              </>
            ) : (
              <>
                <Heading text={t("{0} is sending you something", q.name)} />
                <p>{tn(q.files, "{0} file", "{0} files")}, {size(q.bytes)}: {q.first.join(", ")}</p>
              </>
            )}
            <div className="end">
              <button className="plain" autoFocus onClick={() => answer(id, false)}>{t("No")}</button>
              <button className="go" onClick={() => answer(id, true)}>{q.kind === "pair" ? t("The codes are the same") : t("Take it")}</button>
            </div>
          </div>
        </div>
      ))}
      {question && (
        <div className="veil peek" onKeyDown={(e) => e.key === "Escape" && question.answer(false)}>
          <div className="dialog" role="alertdialog" aria-label={question.title}>
            <Heading text={question.title} />
            <p>{question.text}</p>
            <div className="end">
              <button className="plain" autoFocus onClick={() => question.answer(false)}>{t("Cancel")}</button>
              <button className="plain bad" onClick={() => question.answer(true)}>{question.yes}</button>
            </div>
          </div>
        </div>
      )}
      {copies.length > 0 && (
        <div className="copies" role="status">
          {copies.map((c) => (
            <div key={c[0]}>
              <span>{t("You changed “{0}”.", c[1])}</span>
              <button className="go" onClick={() => void saveBack(c)}>{c[2] === "archive" ? t("Save it in the archive") : t("Save it back")}</button>
              <button className="plain" onClick={() => setCopies((l) => l.filter((x) => x !== c))}>{t("Not now")}</button>
            </div>
          ))}
        </div>
      )}
      {closing && (
        <div className="veil peek">
          <div className="dialog" role="alertdialog" aria-label={t("Still working")}>
            <Heading text={t("Still working on your files")} />
            <p>{t("If VynK Files closes now, a copy or move stops halfway and files may be incomplete.")}</p>
            <div className="end">
              <button className="plain bad" onClick={() => void api.quit()}>{t("Close anyway")}</button>
              <button className="plain" autoFocus onClick={() => setClosing(false)}>{t("Keep working")}</button>
            </div>
          </div>
        </div>
      )}
      {hint && <div className="drophint" role="status">{hint}</div>}
      {work.length > 0 && (
        <div className="works">
          {work.map((w) => <Progress key={w.job} {...w} />)}
        </div>
      )}
      {toast && (
        <div className="toast" role="alert">
          {toast.text}
          {toast.undo && <button className="undo" onClick={undo}>{t("Undo")}</button>}
          <button aria-label={t("Dismiss")} onClick={() => setToast(null)}>
            <X size={15} />
          </button>
        </div>
      )}
    </div>
  );
}

function Progress({ job, label }: { job: number; label: string }) {
  const step = useStep(job);
  const [stopping, setStopping] = useState(false);
  // Windows shows this one itself
  if (step && step.done > 1e19) return null;
  return (
    <div className="work" role="status">
      <span>{stopping ? t("Stopping…") : label}</span>
      <progress max={step?.total || undefined} value={step?.total ? step.done : undefined} />
      <button className="link" disabled={stopping} onClick={() => (setStopping(true), void api.cancel(job))}>{t("Cancel")}</button>
    </div>
  );
}
