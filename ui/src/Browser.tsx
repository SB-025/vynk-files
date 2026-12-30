import { rtl, t, told } from "./i18n";
import { useVirtualizer } from "@tanstack/react-virtual";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, ChevronRight, Columns2, Columns3, GitCompareArrows, Info, Eye, EyeOff, FolderPlus, LayoutGrid, List, RotateCw, Rows3, Search, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import type { Ask, Say, Tool, Work } from "./App";
import { api, type Difference, type GroupBy, type HomeInfo, type Outcome, type Row, type SortKey, type Status, type ViewSpec } from "./api";
import { archives, BIN, colourName, count, crumbs, ext, formsFor, groupName, isArchive, isFar, isPlace, items, join, parent, parseSearch, searchPath, size, title, when } from "./format";
import Home from "./Home";
import Rename from "./Rename";
import Details from "./Details";
import Column from "./Column";
import { dragging, report } from "./job";
import { Lines } from "./lines";
import { type Command, commandOf, keyOf, withKey } from "./keys";
import Password from "./Password";
import Popup, { type Item } from "./Popup";
import Preview, { Thumb } from "./Preview";
import SmartNotice from "./SmartNotice";
import Versions from "./Versions";

const ROW = 32;
const PAGE = 200;
/** A tile of the picture view. */
const TILE = { width: 132, height: 142 };
const EMPTY: Status = { tab: 0, path: "", version: 0, count: 0, total: 0, loading: false, error: null, limited: false, packed: null, far: null };

type Selection = { ids: Set<number>; anchor: number; focus: number; focusId: number | null };
const NONE: Selection = { ids: new Set(), anchor: 0, focus: 0, focusId: null };

const savedView = (): Pick<ViewSpec, "sort" | "desc" | "showHidden" | "group"> => {
  try {
    const v = JSON.parse(localStorage.getItem("view") ?? "");
    if (["name", "modified", "type", "size"].includes(v.sort)) return { sort: v.sort, desc: !!v.desc, showHidden: !!v.showHidden, group: ["name", "modified", "type", "size"].includes(v.group) ? v.group : "none" };
  } catch {
    // nothing saved yet
  }
  return { sort: "name", desc: false, showHidden: false, group: "none" };
};

type Props = {
  tab: number;
  /** Its tab is in front. */
  visible: boolean;
  /** It is the pane that keys act on. */
  active: boolean;
  other: { id: number; path: string } | null;
  path: string;
  canBack: boolean;
  canForward: boolean;
  home: HomeInfo;
  go: (tab: number, to: string | number) => void;
  openTab: (path?: string) => void;
  focusPane: () => void;
  split: () => void;
  /** Whether the two panes are being compared. */
  comparing: boolean;
  compare: () => void;
  say: Say;
  ask: Ask;
  isSaved: boolean;
  saveSearch: (name: string) => void;
  openSettings: () => void;
  favourites: string[];
  toggleFavourite: (path: string) => void;
  openTool: (tool: Tool) => void;
  work: Work;
};

export default function Browser({ tab, visible, active, other, path, canBack, canForward, home, go, openTab, focusPane, split, comparing, compare, say, ask, isSaved, saveSearch, openSettings, favourites, toggleFavourite, openTool, work }: Props) {
  const [status, setStatus] = useState<Status>(EMPTY);
  const search = useMemo(() => parseSearch(path), [path]);
  /** What is in the search box. In a folder it filters at once; Enter looks in subfolders too. */
  const [text, setText] = useState("");
  const [spec, setSpec] = useState<ViewSpec>(() => ({ ...savedView(), filter: "" }));
  const [renaming, setRenaming] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; row: Row | null } | null>(null);
  const [drop, setDrop] = useState<{ id: number | null; name: string } | null>(null);
  const [editingPath, setEditingPath] = useState(false);
  const [peek, setPeek] = useState(false);
  /** Whose earlier versions are shown; null stands for the files that are gone from this folder. */
  const [renames, setRenames] = useState<number[] | null>(null);
  /** An archive that needs a password; `done` hears whether it was given. */
  const [locked, setLocked] = useState<{ id: number | null; name: string; done: (open: boolean) => void } | null>(null);
  const [past, setPast] = useState<Row | null | undefined>(undefined);
  const [understood, setUnderstood] = useState("");
  const [look, setLook] = useState<"list" | "tiles" | "columns">(() => (["tiles", "columns"].includes(localStorage.getItem("layout") ?? "") ? (localStorage.getItem("layout") as "tiles") : "list"));
  const lookLike = (to: typeof look) => (localStorage.setItem("layout", to), setLook(to));
  const bin = path === BIN;
  const tiles = look === "tiles";
  const columns = look === "columns" && !search && !bin;
  const [groups, setGroups] = useState<[number, string][]>([]);
  /** A second menu: how to group, or what archive to make. */
  const [choice, setChoice] = useState<{ x: number; y: number; list: Item[] } | null>(null);
  const [width, setWidth] = useState(800);
  const [aside, setAside] = useState(() => localStorage.getItem("details") === "1");
  const [marks, setMarks] = useState<Map<number, Difference>>(new Map());
  const [otherVersion, setOtherVersion] = useState(0);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  // Kept in a ref, not in state: the next key or click must see it at once, before React has drawn anything.
  const selection = useRef<Selection>(NONE);
  const sel = selection.current;
  const setSel = useCallback((next: Selection | ((old: Selection) => Selection)) => {
    selection.current = typeof next === "function" ? next(selection.current) : next;
    redraw();
  }, []);
  /** Keys act strictly one after another: a quick Down, Delete must never delete the item before. */
  const keys = useRef<Promise<unknown>>(Promise.resolve());

  const scroller = useRef<HTMLDivElement>(null);
  const filterBox = useRef<HTMLInputElement>(null);
  /** The name to select once it shows up in the list, and whether to start renaming it. */
  const pending = useRef<{ name: string; rename?: boolean } | null>(null);
  const cache = useRef({ path: "", version: -1, rows: new Map<number, Row>(), asked: new Set<string>() });
  const cameFrom = useRef(path);
  /** The item to select in the folder that is opened next. */
  const arrive = useRef<string | null>(null);
  const typed = useRef({ text: "", at: 0 });
  // handlers registered once still have to see today's values
  const now = useRef({ status, spec, path });
  now.current = { status, spec, path };

  const accept = useCallback((s: Status) => setStatus((old) => (s.version > old.version ? s : old)), []);
  useEffect(() => {
    const off = listen<Status>("status", (e) => e.payload.tab === tab && accept(e.payload));
    return () => void off.then((f) => f());
  }, [tab, accept]);

  // ---------------------------------------------------------------- comparing with the other pane
  const otherId = comparing && path && !parseSearch(path) && other?.path && !parseSearch(other.path) ? other.id : null;
  useEffect(() => {
    if (otherId === null) return;
    const off = listen<Status>("status", (e) => e.payload.tab === otherId && !e.payload.loading && setOtherVersion(e.payload.version));
    return () => void off.then((f) => f());
  }, [otherId]);
  useEffect(() => {
    if (otherId === null) return setMarks(new Map());
    let gone = false;
    api.compare(tab, otherId).then((m) => gone || setMarks(new Map(m)), () => {});
    return () => void (gone = true);
  }, [tab, otherId, status.version, otherVersion, other?.path]);
  const differ = (how: Difference) => [...marks].filter((m) => m[1] === how).map((m) => m[0]);

  // ---------------------------------------------------------------- opening a folder
  useEffect(() => {
    const from = cameFrom.current;
    cameFrom.current = path;
    // going up selects the folder we came out of
    if (arrive.current) pending.current = { name: arrive.current };
    else if (from !== path && from && !parseSearch(from) && parent(from) === path && path) pending.current = { name: title(from) };
    else if (from !== path) pending.current = null;
    arrive.current = null;
    setSel(NONE);
    setRenaming(null);
    setMenu(null);
    setPeek(false);
    setPast(undefined);
    setRenames(null);
    setUnderstood("");
    setEditingPath(false);
    scroller.current?.scrollTo(0, 0);
    const search = parseSearch(path);
    setText(search?.text ?? "");
    if (!path) {
      if (from) api.stop(tab).catch(say);
      return;
    }
    const fresh: ViewSpec = { ...savedView(), filter: "", ...(search && { sort: "match", desc: false }), ...(path === BIN && { sort: "modified", desc: true }) };
    setSpec(fresh);
    if (search) {
      api.search(tab, path, search.base, search.text, fresh).then(accept, say);
      api.explain(search.text).then(setUnderstood, () => {});
    } else api.open(tab, path, fresh).then(accept, say);
  }, [tab, path, accept, say, setSel]);

  const changeView = (part: Partial<ViewSpec>) => {
    const next = { ...now.current.spec, ...part };
    setSpec(next);
    const saved = search || bin ? savedView() : next;
    localStorage.setItem("view", JSON.stringify({ sort: saved.sort, desc: saved.desc, showHidden: next.showHidden, group: next.group }));
    // hidden folders were not looked into, so this needs a new search
    if (search && part.showHidden !== undefined) api.search(tab, path, search.base, search.text, next).then(accept, say);
    else if (path) api.setView(tab, next).catch(say);
  };

  // ---------------------------------------------------------------- rows on screen
  const onScreen = status.path === path || !path ? status : { ...EMPTY, loading: true };
  const total = path ? onScreen.count : 0;
  /** Items beside each other: one in the list, several in the picture view. */
  const across = tiles ? Math.max(1, Math.floor((width - 16) / TILE.width)) : 1;
  const rowHeight = tiles ? TILE.height : ROW;
  const grouped = spec.group !== "none" && !!path;
  const lines = useMemo(() => new Lines(total, across, grouped ? groups : []), [total, across, grouped, groups]);
  const virtual = useVirtualizer({ count: lines.count, getScrollElement: () => scroller.current, estimateSize: (i) => ("name" in lines.at(i) ? ROW + 6 : rowHeight), overscan: tiles ? 2 : 12 });
  useLayoutEffect(() => virtual.measure(), [virtual, rowHeight, lines]);
  useEffect(() => {
    if (!grouped || status.path !== path) return setGroups((g) => (g.length ? [] : g));
    let stale = false;
    api.groups(tab).then((g) => stale || setGroups(g.groups), () => {});
    return () => void (stale = true);
  }, [tab, path, status.path, status.version, grouped, spec.group]);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const watch = new ResizeObserver(() => setWidth(el.clientWidth));
    watch.observe(el);
    return () => watch.disconnect();
  }, [path === ""]);
  const shown = virtual.getVirtualItems().filter((v) => v.index < lines.count).map((v) => ({ y: v.start, line: v.index, ...(lines.at(v.index) as { name?: string; from?: number; to?: number }) }));
  const first = shown.find((l) => l.from !== undefined)?.from ?? 0;
  const last = (shown.findLast((l) => l.to !== undefined)?.to ?? 0) - 1;

  if (cache.current.path !== status.path) cache.current = { path: status.path, version: -1, rows: new Map(), asked: new Set() };
  useEffect(() => {
    for (let p = Math.floor(first / PAGE); p <= Math.floor(last / PAGE); p++) {
      const key = `${status.version}/${p}`;
      const c = cache.current;
      if (c.asked.has(key)) continue;
      c.asked.add(key);
      api.rows(tab, p * PAGE, (p + 1) * PAGE).then((r) => {
        // the old rows stay on screen until the first new ones are here, so a refresh does not flicker
        if (cache.current !== c || r.version < c.version) return;
        if (r.version > c.version) {
          c.version = r.version;
          c.rows = new Map();
        }
        r.rows.forEach((row, k) => c.rows.set(r.start + k, row));
        redraw();
      }, say);
    }
  }, [tab, status.version, first, last, say]);

  // ---------------------------------------------------------------- selection
  const focusRow = useCallback((at: number) => virtual.scrollToIndex(lines.lineOf(at), { align: "auto" }), [virtual, lines]);

  const pickOnly = useCallback(
    (at: number, id: number) => {
      setSel({ ids: new Set([id]), anchor: at, focus: at, focusId: id });
      focusRow(at);
    },
    [focusRow, setSel],
  );

  // after every change of the list: forget what is gone, follow what moved, select what was just made
  useEffect(() => {
    let stale = false;
    const sel = selection.current;
    const want = pending.current;
    (async () => {
      if (want) {
        const found = await api.locate(tab, want.name);
        if (stale) return;
        if (found) {
          pending.current = null;
          pickOnly(...found);
          if (want.rename) setRenaming(found[1]);
          return;
        }
      }
      if (!sel.ids.size && sel.focusId === null) return;
      const r = await api.resync(tab, [...sel.ids], sel.focusId);
      if (stale) return;
      setSel((s) => {
        if (s !== sel) return s; // changed by hand meanwhile
        const focus = r.focus ?? Math.max(0, Math.min(s.focus, now.current.status.count - 1));
        return { ids: new Set(r.ids), anchor: focus, focus, focusId: r.focus === null ? null : s.focusId };
      });
    })().catch(() => {}); // the tab was closed
    return () => {
      stale = true;
    };
  }, [tab, status.version, pickOnly, setSel]);

  const extendTo = async (at: number, anchor = selection.current.anchor) => {
    const [ids, focused] = await Promise.all([api.range(tab, anchor, at), api.range(tab, at, at)]);
    setSel({ ids: new Set(ids), anchor, focus: at, focusId: focused[0] ?? null });
    focusRow(at);
  };
  const moveTo = async (at: number, extend: boolean) => {
    const n = now.current.status.count;
    if (!n) return;
    at = Math.max(0, Math.min(at, n - 1));
    if (extend) return extendTo(at);
    const [id] = await api.range(tab, at, at);
    if (id !== undefined) pickOnly(at, id);
  };
  const selectAll = async () => {
    const ids = await api.range(tab, 0, Math.max(0, now.current.status.count - 1));
    setSel((s) => ({ ...s, ids: new Set(ids) }));
  };

  // ---------------------------------------------------------------- actions
  const attempt = async (f: () => Promise<unknown>) => {
    try {
      await f();
    } catch (e) {
      say(e);
    }
  };
  /** Runs a file operation and offers to undo it, where that helps. */
  const operate = (f: () => Promise<Outcome>, what?: string) =>
    attempt(async () => {
      report(say, await f(), what);
    });
  const askPassword = (id: number | null, name: string) =>
    new Promise<boolean>((done) => setLocked({ id, name, done: (open) => (setLocked(null), done(open), scroller.current?.focus()) }));
  /** Runs `f`, and again once the password is given if it needs one. Null when it was cancelled. */
  const secured = async <T,>(id: number | null, name: string, f: () => Promise<T>): Promise<T | null> => {
    for (;;) {
      try {
        return await f();
      } catch (e) {
        if (e !== "password") throw e;
        if (!(await askPassword(id, name))) return null;
      }
    }
  };
  const packed = path === status.path ? status.packed : null;
  const far = path === status.path ? status.far : isFar(path) ? path : null;
  /** Not a folder on the disk: an archive, a connection or a phone. */
  const away = packed ?? far;
  /** Nothing in a RAR can be changed. */
  const fixed = !!packed && /\.rar$/i.test(packed);
  /** What isn't on the disk is brought there before it can be used. False when that was cancelled. */
  const fetched = async (ids: number[], look = false) => !away || !!(await secured(null, title(away), () => work(packed ? t("Unpacking") : t("Downloading"), (job) => api.fetch(tab, ids, look, job))));
  /** A change, with its progress where Windows doesn't show it. */
  const changing = <T,>(label: string, where: boolean, f: (job: number) => Promise<T>) => (where ? work(label, f) : f(0));
  const inArchive = packed ? t("Changing {0}", title(packed)) : t("Working");
  const chosen = () => [...selection.current.ids];
  const fullPath = (row: Row) => join(row.folder ?? path, row.name);
  const openRow = (row: Row) => {
    if (bin) return say(t("Restore it first, then it can be opened."));
    if (row.dir || (!away && isArchive(row.name))) return go(tab, fullPath(row));
    void attempt(async () => {
      if (!(await fetched([row.id], true))) return;
      const inner = await api.openFile(tab, row.id);
      if (inner) go(tab, inner);
    });
  };
  const rowOf = (id: number) => [...cache.current.rows.values()].find((r) => r.id === id);
  const makeZip = (unpack: boolean, kind = "zip") => {
    const ids = packed ? [] : chosen();
    const row = ids.length === 1 ? rowOf(ids[0]) : undefined;
    const from = packed ? title(packed) : (row?.name ?? "");
    return attempt(async () => {
      const name = await secured(row?.id ?? null, from, () => work(unpack ? t("Unpacking {0}", from) : t("Making a {0} file", kind), (job) => api.zip(tab, ids, unpack, job, kind)));
      if (!name) return say(t("Cancelled."));
      if (packed) go(tab, join(parent(packed), name));
      else if (now.current.path === path && !search) pending.current = { name };
      say(unpack ? t("Unpacked into \"{0}\".", name) : t("Made \"{0}\".", name), true);
    });
  };
  /** Kinds that everything chosen can be made into; asked for in a second menu. */
  const [forms, setForms] = useState<{ x: number; y: number; ids: number[]; list: [string, string][] } | null>(null);
  const convert = (ids: number[], to: string) =>
    attempt(async () => {
      const n = await work(t("Converting {0}", ids.length === 1 ? (rowOf(ids[0])?.name ?? "") : items(ids.length)), (job) => api.convert(tab, ids, to, job));
      say(n === null ? t("Cancelled. What was finished is kept.") : n === 1 ? t("Made a new file beside the original.") : t("Made {0} new files beside the originals.", count(n)), n !== null);
    });
  const act = {
    convert: () => {
      const ids = chosen();
      const name = rowOf(ids[0])?.name;
      if (name && menu) setForms({ x: menu.x, y: menu.y, ids, list: formsFor(name) });
    },
    open: () => {
      const ids = chosen();
      const row = ids.length === 1 ? rowOf(ids[0]) : undefined;
      if (row) openRow(row);
    },
    copy: () => chosen().length && attempt(async () => (await fetched(chosen())) && api.copy(tab, chosen(), "copy")),
    cut: () => chosen().length && attempt(() => api.copy(tab, chosen(), "move")),
    paste: () => operate(() => changing(packed ? inArchive : t("Copying"), true, (job) => api.paste(tab, job)), packed ? t("Added to the archive.") : undefined),
    duplicate: () => !search && chosen().length && operate(() => api.duplicate(tab, chosen()), t("Copied #.")),
    tag: (colour: string | null) =>
      chosen().length && attempt(async () => {
        await api.setTag(tab, chosen(), colour);
        if (search?.text.startsWith("tag:")) await act.refresh();
      }),
    restore: (all = false) => (all || chosen().length) && operate(() => api.restore(tab, all ? [] : chosen()), t("Restored #.")),
    erase: async (all = false) => {
      const ids = all ? [] : chosen();
      if (!all && !ids.length) return;
      const what = all ? t("everything in the Recycle Bin") : ids.length === 1 ? `“${rowOf(ids[0])?.name ?? "this"}”` : items(ids.length);
      if (!(await ask(t("Delete {0} for good?", what), t("This can’t be undone."), t("Delete for good")))) return;
      await attempt(async () => say((await work(t("Deleting for good"), (job) => api.erase(tab, ids, job))) ? t("Deleted for good.") : t("Stopped. What was deleted until then is gone.")));
    },
    recycle: async () => {
      const ids = chosen();
      if (!ids.length) return;
      if (bin) return act.erase();
      const what = ids.length === 1 ? `“${rowOf(ids[0])?.name ?? "this"}”` : items(ids.length);
      if (far && !(await ask(t("Delete {0}?", what), t("There is no Recycle Bin on {0}. This can’t be undone.", title(far)), t("Delete for good")))) return;
      await operate(() => changing(packed ? inArchive : t("Deleting"), !!away, (job) => api.recycle(tab, ids, job)), packed ? t("Deleted from the archive.") : t("Moved # to the Recycle Bin."));
    },
    copyOver: () => other && chosen().length && operate(async () => ((await fetched(chosen())) ? changing(t("Copying to {0}", title(other.path)), true, (job) => api.sendTo(tab, chosen(), other.id, "copy", job)) : { done: false, undoable: 0, lost: 0, kept: false }), isPlace(other.path) ? t("Copied to {0}.", title(other.path)) : t("Copied # to {0}.", title(other.path))),
    moveOver: () => other && chosen().length && operate(() => changing(t("Copying to {0}", title(other.path)), true, (job) => api.sendTo(tab, chosen(), other.id, "move", job)), t("Moved # to {0}.", title(other.path))),
    versions: () => {
      const row = chosen().length === 1 ? rowOf(chosen()[0]) : undefined;
      if (row && !row.dir) setPast(row);
    },
    deleted: () => setPast(null),
    favourite: () => {
      const row = chosen().length === 1 ? rowOf(chosen()[0]) : undefined;
      toggleFavourite(row ? fullPath(row) : path);
    },
    space: () => openTool({ kind: "space", path }),
    duplicates: () => openTool({ kind: "duplicates", path }),
    rules: () => openTool({ kind: "rules", path }),
    send: () => chosen().length && openTool({ kind: "send", path, parcel: { tab, ids: chosen(), name: rowOf(chosen()[0])?.name ?? "" } }),
    zip: () => makeZip(false),
    archive: () => {
      const at = menu;
      if (at) setChoice({ x: at.x, y: at.y, list: archives.map(([kind, name]) => [name, "", () => makeZip(false, kind)]) });
    },
    group: (x: number, y: number) =>
      setChoice({ x, y, list: ([["none", t("No groups")], ["name", t("By name")], ["modified", bin ? t("By day deleted") : t("By date")], ["type", t("By type")], ["size", t("By size")]] as [GroupBy, string][]).map(([by, name]) => [name, spec.group === by ? "✓" : "", () => changeView({ group: by })]) }),
    unzip: () => makeZip(true),
    preview: async () => {
      const id = selection.current.focusId;
      if (!peek && id !== null && away && !bin && (rowOf(id)?.dir || !(await fetched([id], true)))) return;
      setPeek((on) => !on && id !== null);
    },
    rename: () => (bin ? say(t("Restore it first, then it can be renamed.")) : chosen().length === 1 ? setRenaming(chosen()[0]) : chosen().length > 1 && (away ? say(t("Here, items are renamed one at a time.")) : setRenames(chosen()))),
    location: () => {
      const row = chosen().length === 1 ? rowOf(chosen()[0]) : undefined;
      if (!row?.folder) return;
      arrive.current = row.name;
      go(tab, row.folder);
    },
    newFolder: () =>
      !search && !bin && attempt(async () => {
        const name = await changing(inArchive, !!away, (job) => api.newFolder(tab, job));
        const found = await api.locate(tab, name);
        if (found) {
          pickOnly(...found);
          setRenaming(found[1]);
        } else pending.current = { name, rename: true };
      }),
    refresh: () => attempt(async () => (search ? accept(await api.search(tab, path, search.base, search.text, now.current.spec)) : api.refresh(tab))),
    windowsMenu: () => chosen().length && attempt(() => api.windowsMenu(tab, chosen())),
  };
  const showAside = () => {
    localStorage.setItem("details", aside ? "0" : "1");
    setAside(!aside);
  };
  /** A path or a folder's name opens it. Anything else is looked for here and in subfolders, or on the whole PC from Home. */
  const submitAddress = (text: string) =>
    attempt(async () => {
      const word = text.toLowerCase();
      const base = search ? search.base : path;
      if (far && !(await api.resolve(base, text))) return say(t("Searching in subfolders works only on this PC. Here you can filter the open folder."));
      const place = base ? undefined : [...home.places, ...home.drives].find((p) => p.name.toLowerCase() === word);
      const to = place?.path ?? (await api.resolve(base, text));
      go(tab, to ?? searchPath(base, text));
    });
  const searchDeep = () => text.trim() && !far && go(tab, searchPath(search ? search.base : path, text.trim()));
  const finishRename = (row: Row, name: string | null) => {
    setRenaming(null);
    scroller.current?.focus();
    if (name === null || name === row.name) return;
    void attempt(async () => {
      const r = await changing(inArchive, !!away, (job) => api.rename(tab, row.id, name, job));
      if (!(r.undoable || (far && r.done)) || search) return;
      const found = await api.locate(tab, name);
      if (found) pickOnly(...found);
      else pending.current = { name };
    });
  };

  // ---------------------------------------------------------------- keyboard
  const onKey = (e: KeyboardEvent) => {
    const typing = e.target instanceof HTMLInputElement;
    const k = rtl && e.key === "ArrowLeft" ? "ArrowRight" : rtl && e.key === "ArrowRight" ? "ArrowLeft" : e.key;
    const page = Math.max(1, Math.floor((scroller.current?.clientHeight ?? 0) / rowHeight) - (tiles ? 0 : 2)) * across;
    const does = (f: () => unknown) => {
      e.preventDefault();
      f();
    };
    if (forms || choice) return;
    if (menu) {
      if (k === "Escape") does(() => setMenu(null));
      return;
    }
    if (renames || locked) return;
    if (past !== undefined) {
      if (k === "Escape") does(() => setPast(undefined));
      return;
    }
    if (peek && k === "Escape") return does(() => setPeek(false));
    const what = commandOf(e);
    // in a text box, keys without Ctrl or Alt belong to it
    if (what && (!typing || e.ctrlKey || e.altKey || /^F\d/.test(k))) {
      if (what === "address") return does(() => setEditingPath(true));
      if (what === "search") return does(() => filterBox.current?.select());
      if (what === "refresh") return does(act.refresh);
      if (what === "back") return does(() => go(tab, -1));
      if (what === "forward") return does(() => go(tab, 1));
      if (what === "home") return does(() => go(tab, ""));
      if (what === "up") return does(() => path && go(tab, parent(path)));
      if (what === "details") return does(showAside);
    }
    // on Home, typing starts a search
    if (!path && !typing && !e.ctrlKey && !e.altKey && !e.metaKey && k.length === 1 && k !== " ") return filterBox.current?.focus();
    if (typing || !path) return;
    const queue = (f: () => unknown) => does(() => (keys.current = keys.current.then(() => attempt(async () => f()))));
    // a focused button keeps Enter and Space for itself
    if (e.target instanceof HTMLButtonElement && (k === "Enter" || k === " ")) return;
    const does2: Partial<Record<Command, () => void>> = {
      newFolder: () => does(act.newFolder),
      selectAll: () => queue(selectAll),
      copy: () => queue(() => void act.copy()),
      cut: () => queue(() => void act.cut()),
      paste: () => does(act.paste),
      duplicate: () => queue(() => void act.duplicate()),
      preview: () => queue(() => act.preview()),
      open: () => queue(() => void act.open()),
      rename: () => queue(() => void act.rename()),
      recycle: () => queue(() => void act.recycle()),
      list: () => does(() => lookLike("list")),
      tiles: () => does(() => lookLike("tiles")),
      columns: () => does(() => lookLike("columns")),
      hidden: () => does(() => changeView({ showHidden: !now.current.spec.showHidden })),
    };
    const run = what && does2[what];
    if (run) return run();
    if (e.ctrlKey || e.altKey || e.metaKey) return;
    const focused = () => (selection.current.focusId === null ? -1 : selection.current.focus);
    const extend = e.shiftKey;
    const to = (where: (at: number) => number) => queue(() => moveTo(where(focused()), extend));
    if (k === "ArrowDown") return to((at) => (at < 0 ? 0 : lines.beside(at, 1)));
    if (k === "ArrowUp") return to((at) => (at < 0 ? 0 : lines.beside(at, -1)));
    if (tiles && k === "ArrowRight") return to((at) => at + 1);
    if (tiles && k === "ArrowLeft") return to((at) => at - 1);
    if (columns && k === "ArrowRight") return queue(() => {
      const row = selection.current.focusId === null ? undefined : rowOf(selection.current.focusId);
      if (row?.dir) go(tab, fullPath(row));
    });
    if (columns && k === "ArrowLeft") return does(() => crumbs(path).length > 1 && go(tab, parent(path)));
    if (k === "PageDown") return to((at) => at + page);
    if (k === "PageUp") return to((at) => at - page);
    if (k === "Home") return to(() => 0);
    if (k === "End") return to(() => now.current.status.count - 1);
    if (k === "Escape") return does(() => setSel((s) => ({ ...s, ids: new Set() })));
    if (k.length === 1 && k !== " ") {
      const t = typed.current;
      const fresh = e.timeStamp - t.at > 900;
      typed.current = { text: fresh ? k : t.text + k, at: e.timeStamp };
      // the first letter moves on to the next match, further letters narrow it down
      const { text } = typed.current;
      queue(async () => {
        const at = focused();
        const found = await api.findPrefix(tab, text, Math.max(0, fresh ? at + 1 : at));
        if (found) pickOnly(...found);
      });
    }
  };
  const keyRef = useRef(onKey);
  keyRef.current = onKey;
  useEffect(() => {
    if (!active) return;
    const f = (e: KeyboardEvent) => keyRef.current(e);
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [active]);

  // ---------------------------------------------------------------- mouse and dragging
  const press = (e: React.MouseEvent, at: number, row: Row) => {
    if (renaming === row.id) return;
    focusPane();
    scroller.current?.focus();
    const was = sel.ids.has(row.id);
    if (e.button === 2) {
      if (!was) pickOnly(at, row.id);
      return;
    }
    if (e.button === 1) {
      e.preventDefault();
      if (row.dir && !bin) openTab(fullPath(row));
      return;
    }
    if (e.shiftKey) return void attempt(() => extendTo(at));
    if (e.ctrlKey) {
      const ids = new Set(sel.ids);
      if (!ids.delete(row.id)) ids.add(row.id);
      return setSel({ ids, anchor: at, focus: at, focusId: row.id });
    }
    if (!was) pickOnly(at, row.id);
    const ids = was ? [...sel.ids] : [row.id];
    const { clientX: x, clientY: y } = e;
    const stop = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    const up = () => {
      stop();
      // a plain click on one of several selected items selects just that one
      if (was) pickOnly(at, row.id);
    };
    const move = (m: MouseEvent) => {
      if (Math.hypot(m.clientX - x, m.clientY - y) < 6) return;
      stop();
      if (bin) return;
      if (!away) dragging.from = tab; // from elsewhere it is always a copy
      void attempt(async () => (await fetched(ids)) && api.dragOut(tab, ids)).then(() => setTimeout(() => (dragging.from = null), 300));
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const dropped = useRef((_files: string[], _folder: number | null) => {});
  dropped.current = (files, folder) => {
    void operate(() => changing(packed ? inArchive : t("Copying"), true, (job) => api.dropFiles(tab, files, folder, dragging.from !== null, job)), packed ? t("Added to the archive.") : undefined);
  };
  useEffect(() => {
    if (!visible || !path) return;
    const under = (p: { x: number; y: number }) => {
      const el = document.elementFromPoint(p.x / devicePixelRatio, p.y / devicePixelRatio);
      if (!el || !scroller.current?.contains(el)) return null;
      const row = el.closest<HTMLElement>("[data-folder]");
      const id = row ? Number(row.dataset.folder) : null;
      if (id !== null && dragging.from === tab && selection.current.ids.has(id)) return null;
      return { id, name: row?.dataset.name ?? title(path) };
    };
    const off = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === "leave") return setDrop(null);
      const target = under(p.position);
      if (p.type !== "drop") return setDrop((d) => (d?.id === target?.id && d?.name === target?.name ? d : target));
      setDrop(null);
      if (target && p.paths.length) dropped.current(p.paths, target.id);
    });
    return () => void off.then((f) => f());
  }, [visible, tab, path, say]);

  useEffect(() => {
    if (active && !editingPath && renaming === null) scroller.current?.focus();
  }, [active, path, editingPath, renaming]);

  // an archive whose names are secret too asks at once
  const secret = onScreen.error === "password";
  useEffect(() => {
    if (secret && packed && active) void askPassword(null, title(packed));
  }, [secret, packed]);

  // while the next row is still on its way, the last one stays
  const lastPeeked = useRef<Row | undefined>(undefined);
  const peeked = sel.focusId === null ? undefined : (rowOf(sel.focusId) ?? lastPeeked.current);
  lastPeeked.current = peeked;

  const clearSearch = () => {
    setText("");
    if (search) go(tab, search.base);
    else if (path) changeView({ filter: "" });
  };
  // in the middle of Home, and in the toolbar everywhere else
  const searchBox = (
    <label className="filter">
      <Search size={15} />
      <input
        ref={filterBox}
        value={text}
        placeholder={(search ? search.base : path) ? t("Search this folder") : path ? t("Search this PC") : t("Search this PC: a name, or what it’s about")}
        aria-label={t("Search")}
        spellCheck={false}
        onChange={(e) => {
          setText(e.target.value);
          if (path && !search) changeView({ filter: e.target.value });
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            e.stopPropagation();
            return searchDeep();
          }
          if (e.key === "Escape") clearSearch();
          if (path && (e.key === "Escape" || e.key === "ArrowDown")) {
            e.preventDefault();
            e.stopPropagation();
            scroller.current?.focus();
            if (e.key !== "Escape") void attempt(() => moveTo(0, false));
          }
        }}
      />
      {text && <button aria-label={t("Clear search")} onClick={clearSearch}><X size={14} /></button>}
    </label>
  );
  /** Folders beside the open one, in the view with columns: the way here, and what is in the chosen folder. */
  const chosenRow = sel.ids.size === 1 ? rowOf([...sel.ids][0]) : undefined;
  const ahead = columns && !far && chosenRow?.dir ? fullPath(chosenRow) : null;
  const strip = useRef<HTMLDivElement>(null);
  useEffect(() => void (columns && strip.current?.scrollTo({ left: (rtl ? -1 : 1) * strip.current.scrollWidth })), [columns, path, ahead]);
  const stepTo = useCallback((folder: string, item: string | null) => {
    arrive.current = item;
    if (folder !== now.current.path) go(tab, folder);
  }, [go, tab]);
  const headers: [SortKey, string][] = [["name", t("Name")], ["modified", bin ? t("Deleted") : t("Modified")], ["type", t("Type")], ["size", t("Size")]];

  return (
    <section className={`browser${other ? " half" : ""}${active ? " active" : ""}`} aria-hidden={!visible} onMouseDownCapture={focusPane}>
      <div className="toolbar">
        <button className="icon" aria-label={t("Back")} title={withKey(t("Back"), "back")} disabled={!canBack} onClick={() => go(tab, -1)}><ArrowLeft size={17} /></button>
        <button className="icon" aria-label={t("Forward")} title={withKey(t("Forward"), "forward")} disabled={!canForward} onClick={() => go(tab, 1)}><ArrowRight size={17} /></button>
        <button className="icon" aria-label={t("Up")} title={withKey(t("Up"), "up")} disabled={!path} onClick={() => go(tab, parent(path))}><ArrowUp size={17} /></button>
        <button className="icon" aria-label={t("Refresh")} title={withKey(t("Refresh"), "refresh")} disabled={!path} onClick={act.refresh}><RotateCw size={15} /></button>
        <AddressBar path={path} editing={editingPath} setEditing={setEditingPath} go={(p) => go(tab, p)} submit={submitAddress} />
        {path && searchBox}
        {path && (
          <>
            <button className="icon" aria-label={t("New folder")} disabled={!!search || fixed || bin} title={withKey(t("New folder"), "newFolder")} onClick={act.newFolder}><FolderPlus size={17} /></button>
            <button className="icon" aria-label={t("Show hidden items")} aria-pressed={spec.showHidden} title={spec.showHidden ? t("Hide hidden items") : t("Show hidden items")} onClick={() => changeView({ showHidden: !spec.showHidden })}>
              {spec.showHidden ? <Eye size={17} /> : <EyeOff size={17} />}
            </button>
            <button
              className="icon"
              aria-label={tiles ? t("Show as a list") : t("Show as pictures")}
              title={tiles ? t("Show as a list") : t("Show as pictures")}
              onClick={() => lookLike(tiles ? "list" : "tiles")}
            >
              {tiles ? <List size={17} /> : <LayoutGrid size={17} />}
            </button>
            <button className="icon" aria-label={t("Show in columns")} aria-pressed={look === "columns"} title={look === "columns" ? t("Show as a list") : t("Show in columns")} onClick={() => lookLike(look === "columns" ? "list" : "columns")}><Columns3 size={17} /></button>
            <button className="icon" aria-label={t("Group")} aria-pressed={grouped} title={t("Group the items")} onClick={(e) => act.group(e.currentTarget.getBoundingClientRect().left, e.currentTarget.getBoundingClientRect().bottom + 4)}><Rows3 size={17} /></button>
            <button className="icon" aria-label={t("Details")} aria-pressed={aside} title={withKey(aside ? t("Hide details") : t("Show details"), "details")} onClick={showAside}><Info size={17} /></button>
          </>
        )}
        {other && <button className="icon" aria-label={t("Compare the panes")} aria-pressed={comparing} title={withKey(comparing ? t("Stop comparing") : t("Compare the two folders"), "compare")} onClick={compare}><GitCompareArrows size={17} /></button>}
        <button className="icon" aria-label={t("Two panes")} aria-pressed={!!other} title={withKey(other ? t("Close the other pane") : t("Two panes side by side"), "panes")} onClick={split}><Columns2 size={17} /></button>
      </div>

      {!path ? (
        <Home home={home} text={text} favourites={favourites} say={say} search={searchBox} go={(p) => go(tab, p)} notice={<SmartNotice visible={visible} say={say} />} />
      ) : (
        <>
          {packed && !secret && (
            <div className="deeper">
              <span>{t("You’re looking inside {0}.", title(packed))}</span>
              <button onClick={act.unzip}>{t("Unpack all")}</button>
            </div>
          )}
          {bin && total > 0 && (
            <div className="deeper">
              <span>{t("What you deleted stays here until you empty the Recycle Bin.")}</span>
              <button onClick={() => void act.restore(true)}>{t("Restore everything")}</button>
              <button onClick={() => void act.erase(true)}>{t("Empty the Recycle Bin…")}</button>
            </div>
          )}
          {spec.filter && (
            <div className="deeper">{t("Showing matches in this folder only.")}{!far && <button onClick={searchDeep}>{t("Search subfolders too (Enter)")}</button>}
            </div>
          )}
          {search && (
            <div className="deeper">
              {understood && <span>{understood}</span>}
              {isSaved ? <span>{t("Saved as a smart folder")}</span> : <button onClick={() => saveSearch(search.text)}>{t("Save as a smart folder")}</button>}
            </div>
          )}
          {search && <SmartNotice visible={visible} say={say} finished={act.refresh} />}
          {otherId !== null && (
            <div className="deeper" title={t("Files are compared by name, size and date. For folders only the name counts.")}>
              <span>
                {differ("only").length + differ("newer").length + differ("older").length + differ("differs").length === 0
                  ? t("Everything here is in {0} too.", title(other!.path))
                  : ([["only", t("{0} only here")], ["newer", t("{0} newer here")], ["older", t("{0} older here")], ["differs", t("{0} different")]] as const).filter(([k]) => differ(k).length).map(([k, words]) => t(words, count(differ(k).length))).join(", ") + "."}
              </span>
              {differ("only").length + differ("newer").length > 0 && <button onClick={() => (setSel((s) => ({ ...s, ids: new Set([...differ("only"), ...differ("newer")]) })), scroller.current?.focus())}>{t("Select what {0} lacks", title(other!.path))}</button>}
            </div>
          )}
          <div className={columns ? "beside columns" : "beside"} ref={strip}>
          {columns && crumbs(path).slice(0, -1).map((c, i) => <Column key={c.path} path={c.path} spec={spec} child={crumbs(path)[i + 1].name} open={stepTo} />)}
          <div className="listing">
          <div className={search || bin ? "cols found head" : "cols head"}>
            {headers.map(([key, name]) => (search || bin) && key === "type" ? <span key={key} className="type">{bin ? t("Was in") : t("Location")}</span> : (
              <button key={key} className={key} onClick={() => changeView({ sort: key, desc: spec.sort === key ? !spec.desc : key === "modified" || key === "size" })}>
                {name}
                {spec.sort === key && (spec.desc ? <ArrowDown size={13} /> : <ArrowUp size={13} />)}
              </button>
            ))}
          </div>
          <div
            ref={scroller}
            className={drop && drop.id === null ? "list target" : "list"}
            tabIndex={0}
            role="listbox"
            aria-label={t("Files in {0}", title(path))}
            aria-multiselectable
            onMouseDown={(e) => e.target === e.currentTarget && e.nativeEvent.offsetX < e.currentTarget.clientWidth && setSel((s) => ({ ...s, ids: new Set() }))}
            onContextMenu={(e) => {
              const id = Number((e.target as HTMLElement).closest<HTMLElement>("[data-id]")?.dataset.id ?? 0);
              if (!id) setSel((s) => ({ ...s, ids: new Set() }));
              setMenu({ x: e.clientX, y: e.clientY, row: (id && rowOf(id)) || null });
            }}
          >
            <div className="rows" style={{ height: virtual.getTotalSize() }}>
              {shown.filter((l) => l.name !== undefined).map((l) => (
                <h2 key={`g${l.line}`} className="slot group" style={{ transform: `translateY(${l.y}px)` }}>{groupName(l.name!)}</h2>
              ))}
              {shown.flatMap((l) => Array.from({ length: (l.to ?? 0) - (l.from ?? 0) }, (_, k) => ({ at: l.from! + k, k, y: l.y }))).map(({ at, k, y }) => {
                const row = cache.current.rows.get(at);
                return (
                  <div key={at} className={tiles ? "slot tile" : "slot"} style={{ transform: `translate(${tiles ? (8 + k * TILE.width) * (rtl ? -1 : 1) : 0}px, ${y}px)` }}>
                    {row && (
                      <div
                        className={`cols row${search || bin ? " found" : ""}${sel.ids.has(row.id) ? " sel" : ""}${sel.focusId === row.id ? " focus" : ""}${row.hidden ? " dim" : ""}${drop?.id === row.id ? " target" : ""}`}
                        role="option"
                        aria-selected={sel.ids.has(row.id)}
                        title={bin ? join(row.note ?? "", row.name) : row.folder ? fullPath(row) + (row.note ? `\n${row.note}` : "") : row.name}
                        data-id={row.id}
                        data-name={row.name}
                        data-folder={row.dir ? row.id : undefined}
                        onMouseDown={(e) => press(e, at, row)}
                        onDoubleClick={() => renaming !== row.id && openRow(row)}
                      >
                        <span className="name">
                          <Thumb plain={!!away && !bin} tab={tab} row={row} px={tiles ? 88 : 20} />
                          {renaming === row.id ? <RenameBox row={row} done={(n) => finishRename(row, n)} /> : <span>{row.name}</span>}
                          {row.tag && <i className={`dot t-${row.tag}`} title={t("Tagged {0}", colourName(row.tag))} />}
                          {marks.has(row.id) && marks.get(row.id) !== "same" && <em className={`mark m-${marks.get(row.id)}`}>{{ only: t("only here"), newer: t("newer"), older: t("older"), differs: t("different"), same: "" }[marks.get(row.id)!]}</em>}
                          {row.note && !tiles && !bin && renaming !== row.id && <small>{row.note}</small>}
                        </span>
                        <span className="modified">{when(row.modified)}</span>
                        <span className="type">{bin ? row.note : row.folder ?? (row.dir ? t("Folder") : ext(row.name).toUpperCase() || t("File"))}</span>
                        <span className="size">{row.dir ? "" : size(row.size)}</span>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
            {!onScreen.loading && total === 0 && (
              <div className="empty">
                {secret && packed ? (
                  <>
                    <p>{t("This archive has a password.")}</p>
                    <button onClick={() => void askPassword(null, title(packed))}>{t("Enter the password")}</button>
                  </>
                ) : onScreen.error ? (
                  <>
                    <p>{told(onScreen.error)}</p>
                    <button onClick={act.refresh}>{t("Try again")}</button>
                  </>
                ) : search ? (
                  <p>{search.base ? t("Nothing called “{0}” was found in this folder or its subfolders.", search.text) : t("Nothing called “{0}” was found on this PC.", search.text)}{!spec.showHidden && <>{" "}{t("Hidden items weren’t searched.")}</>}</p>
                ) : spec.filter ? (
                  <p>{t("Nothing in this folder matches “{0}”.", spec.filter)}</p>
                ) : onScreen.total ? (
                  <p>{t("Everything in this folder is hidden.")}</p>
                ) : (
                  <p>{bin ? t("The Recycle Bin is empty.") : t("This folder is empty.")}</p>
                )}
              </div>
            )}
          </div>
          </div>
          {ahead && <Column path={ahead} spec={spec} open={stepTo} />}
          {aside && <Details tab={tab} row={peeked} ids={[...sel.ids]} packed={!!away} />}
          </div>
          <footer>
            <span>{search ? onScreen.loading ? t("Searching… {0} found", count(total)) : t("{0} found", count(total) + (onScreen.limited ? "+" : "")) : onScreen.loading ? t("Reading… {0}", count(onScreen.count)) : items(total)}</span>
            {sel.ids.size > 0 && <span>{t("{0} selected", count(sel.ids.size))}</span>}
            {drop && <span className="hint">{dragging.from !== null ? t("Move to {0} (hold Ctrl to copy)", drop.name) : t("Copy to {0} (hold Shift to move)", drop.name)}</span>}
          </footer>
        </>
      )}
      {peek && peeked && <Preview tab={tab} row={peeked} close={() => setPeek(false)} open={() => openRow(peeked)} />}
      {locked && <Password name={locked.name} done={locked.done} tries={(word) => api.unlock(tab, locked.id, word)} />}
      {renames && (
        <Rename
          tab={tab}
          ids={renames}
          close={() => (setRenames(null), scroller.current?.focus())}
          say={say}
          run={(rule) => {
            setRenames(null);
            scroller.current?.focus();
            void operate(() => api.renameAll(tab, renames, rule), t("Renamed #."));
          }}
        />
      )}
      {past !== undefined && <Versions tab={tab} row={past} close={() => setPast(undefined)} say={say} openSettings={openSettings} done={(name) => (pending.current = { name })} />}
      {forms && <Popup at={forms} close={() => setForms(null)} list={forms.list.map(([to, name]) => [t("Make a {0}", name), "", () => convert(forms.ids, to)])} />}
      {choice && <Popup at={choice} close={() => setChoice(null)} list={choice.list} />}
      {menu && <Menu at={menu} bin={bin} packed={!!packed} far={!!far} fixed={fixed} otherAway={!!other && isPlace(other.path)} starred={favourites.includes(menu.row ? fullPath(menu.row) : path)} searching={!!search} other={other?.path ? title(other.path) : ""} close={() => setMenu(null)} act={act} many={sel.ids.size > 1} openTab={() => menu.row && openTab(fullPath(menu.row))} />}
    </section>
  );
}

/** Whether the focus went elsewhere in the app. When the user only switches to another window, a box stays open as it is:
 *  a half-typed name must not be saved. */
const leftFor = (e: React.FocusEvent) => document.activeElement !== e.target;

function AddressBar({ path, editing, setEditing, go, submit }: { path: string; editing: boolean; setEditing: (on: boolean) => void; go: (path: string) => void; submit: (text: string) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const search = parseSearch(path);
  const base = search ? search.base : path;
  // a long path shows its end: the folder we are in
  useLayoutEffect(() => {
    if (box.current) box.current.scrollLeft = (rtl ? -1 : 1) * box.current.scrollWidth;
  }, [path, editing]);
  if (editing)
    return (
      <input
        className="address"
        aria-label={t("Folder path")}
        autoFocus
        defaultValue={search ? search.text : path}
        spellCheck={false}
        onFocus={(e) => e.target.select()}
        onBlur={(e) => leftFor(e) && setEditing(false)}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== "Escape") return;
          e.stopPropagation();
          const text = e.currentTarget.value.trim();
          setEditing(false);
          if (e.key === "Enter" && text) submit(text);
        }}
      />
    );
  return (
    <div className="address" ref={box} onClick={(e) => e.target === e.currentTarget && setEditing(true)} title={path ? t("Click the empty part to type a folder name or path") : undefined}>
      <button onClick={() => go("")}>{t("Home")}</button>
      {base &&
        crumbs(base).map((c) => (
          <span key={c.path}>
            <ChevronRight size={14} />
            <button data-drop={c.path} onClick={() => go(c.path)}>{c.name}</button>
          </span>
        ))}
      {search && (
        <span>
          <ChevronRight size={14} />
          <b>{t("Results for “{0}”", search.text)}</b>
        </span>
      )}
    </div>
  );
}

function RenameBox({ row, done }: { row: Row; done: (name: string | null) => void }) {
  const over = useRef(false);
  const finish = (name: string | null) => {
    if (over.current) return; // Enter also takes the focus away
    over.current = true;
    done(name);
  };
  return (
    <input
      className="rename"
      aria-label={t("New name")}
      autoFocus
      defaultValue={row.name}
      spellCheck={false}
      onFocus={(e) => {
        const dot = row.name.lastIndexOf(".");
        e.target.setSelectionRange(0, !row.dir && dot > 0 ? dot : row.name.length);
      }}
      onMouseDown={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onBlur={(e) => leftFor(e) && finish(e.target.value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(e.currentTarget.value);
        if (e.key === "Escape") finish(null);
      }}
    />
  );
}

type Actions = Record<"open" | "copy" | "cut" | "paste" | "recycle" | "rename" | "newFolder" | "refresh" | "windowsMenu" | "location" | "copyOver" | "moveOver" | "preview" | "versions" | "deleted" | "favourite" | "space" | "duplicates" | "zip" | "unzip" | "duplicate" | "convert" | "archive" | "restore" | "erase" | "rules" | "send", () => unknown> & { group: (x: number, y: number) => unknown; tag: (colour: string | null) => unknown };

function Menu({ at, bin, packed, far, fixed, otherAway, starred, searching, other, close, act, many, openTab }: { bin: boolean; packed: boolean; far: boolean; fixed: boolean; otherAway: boolean; starred: boolean; searching: boolean; other: string; at: { x: number; y: number; row: Row | null }; close: () => void; act: Actions; many: boolean; openTab: () => void }) {
  const list = useMemo<Item[]>(() => {
    const star: [string, string, () => unknown] = [starred ? t("Remove from favourites") : t("Add to favourites"), "", act.favourite];
    if (bin)
      return at.row
        ? [[t("Restore"), "", act.restore], ...(many ? [] : [[t("Preview"), keyOf("preview"), act.preview] as [string, string, () => unknown]]), null, [t("Delete for good…"), keyOf("recycle"), act.erase]]
        : [[t("Group…"), "", () => act.group(at.x, at.y)], [t("Refresh"), keyOf("refresh"), act.refresh]];
    if (!at.row && searching) return [[t("Refresh"), keyOf("refresh"), act.refresh]];
    if ((packed || far) && at.row)
      return [
        ...(many ? [] : [[t("Open"), keyOf("open"), act.open] as [string, string, () => unknown]]),
        ...(at.row.dir || many ? [] : [[t("Preview"), keyOf("preview"), act.preview] as [string, string, () => unknown]]),
        ...(at.row.folder && !many ? [[t("Open file location"), "", act.location] as [string, string, () => unknown]] : []),
        [t("Copy"), keyOf("copy"), act.copy],
        ...(other ? [[t("Copy to {0}", other), t("Other pane"), act.copyOver] as [string, string, () => unknown]] : []),
        ...(fixed || searching ? [] : [null, ...(many ? [] : [[t("Rename"), keyOf("rename"), act.rename] as [string, string, () => unknown]]), [far ? t("Delete for good…") : t("Delete from the archive"), keyOf("recycle"), act.recycle] as [string, string, () => unknown]]),
      ];
    if (packed || far)
      return [
        ...(fixed ? [] : [[t("Paste"), keyOf("paste"), act.paste] as [string, string, () => unknown], [t("New folder"), keyOf("newFolder"), act.newFolder] as [string, string, () => unknown], null]),
        ...(packed ? [[t("Unpack all"), "", act.unzip] as [string, string, () => unknown]] : []),
        [t("Refresh"), keyOf("refresh"), act.refresh],
        ...(far ? [star] : []),
      ];
    if (!at.row)
      return [
        [t("Paste"), keyOf("paste"), act.paste],
        null,
        [t("New folder"), keyOf("newFolder"), act.newFolder],
        [t("Refresh"), keyOf("refresh"), act.refresh],
        [t("Group…"), "", () => act.group(at.x, at.y)],
        null,
        star,
        [t("Deleted files…"), "", act.deleted],
        [t("What takes up space here…"), "", act.space],
        [t("Find duplicates here…"), "", act.duplicates],
        [t("Rules for this folder…"), "", act.rules],
      ];
    return [
      ...(many ? [] : [[t("Open"), keyOf("open"), act.open] as [string, string, () => unknown], [t("Preview"), keyOf("preview"), act.preview] as [string, string, () => unknown]]),
      ...(at.row.dir && !many ? [[t("Open in new tab"), t("Middle click"), openTab] as [string, string, () => unknown]] : []),
      ...(at.row.folder && !many ? [[t("Open file location"), "", act.location] as [string, string, () => unknown]] : []),
      ...(many ? [] : [null]),
      [t("Cut"), keyOf("cut"), act.cut],
      [t("Copy"), keyOf("copy"), act.copy],
      ...(searching ? [] : [[t("Make a copy here"), keyOf("duplicate"), act.duplicate] as [string, string, () => unknown]]),
      ...(other ? ([[t("Copy to {0}", other), t("Other pane"), act.copyOver], ...(otherAway ? [] : [[t("Move to {0}", other), t("Other pane"), act.moveOver]])] as [string, string, () => unknown][]) : []),
      [many ? t("Rename these…") : t("Rename"), keyOf("rename"), act.rename],
      [t("Move to Recycle Bin"), keyOf("recycle"), act.recycle],
      null,
      ...(at.row.dir && !many ? [star] : []),
      ...(!many && isArchive(at.row.name) && !at.row.dir ? [[t("Unpack here"), "", act.unzip] as [string, string, () => unknown]] : [[t("Make a zip file"), "", act.zip], [t("Make another archive…"), "", act.archive]] as [string, string, () => unknown][]),
      ...(!at.row.dir && formsFor(at.row.name).length ? [[t("Convert…"), "", act.convert] as [string, string, () => unknown]] : []),
      [t("Send to another PC…"), "", act.send],
      ...(at.row.dir || many ? [] : [[t("Previous versions…"), "", act.versions] as [string, string, () => unknown]]),
      null,
      [t("More options…"), "", act.windowsMenu],
    ];
    // made once, when the menu opens
  }, []);
  return <Popup at={at} list={list} close={close} dots={at.row && !packed && !far && !bin ? act.tag : undefined} />;
}
