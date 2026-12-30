import { invoke } from "@tauri-apps/api/core";

export type SortKey = "name" | "modified" | "type" | "size" | "match";
export type ViewSpec = { sort: SortKey; desc: boolean; filter: string; showHidden: boolean; group: GroupBy };
export type GroupBy = "none" | "name" | "modified" | "type" | "size";
export type Status = { tab: number; path: string; version: number; count: number; total: number; loading: boolean; error: string | null; limited: boolean; packed: string | null; far: string | null };
export type Row = { id: number; name: string; dir: boolean; size: number; modified: number; hidden: boolean; folder: string | null; note: string | null; tag: string | null };
export type Place = { kind: string; name: string; path: string };
export type Drive = Place & { free: number; total: number };
export type HomeInfo = { places: Place[]; drives: Drive[]; clouds: Place[]; discs: string[]; remotes: Place[] };
export type Wish = Record<"name" | "kind" | "host" | "port" | "user" | "password" | "key" | "keys" | "client" | "secret", string> & { tls: boolean };
export type Recent = { id: number; path: string; at: number };
export type Difference = "only" | "newer" | "older" | "differs" | "same";
export type Block = { id: number; name: string; dir: boolean; size: number; kind: string; inside: Block[] };
export type Rule = { base: string | null; start: number; find: string; replace: string; before: string; after: string; case: "" | "lower" | "upper" };
export type Plan = { old: string; new: string; problem: string | null };
export type Library = { settings: { smart: boolean; history: boolean }; doing: "" | "looking" | "reading" | "learning"; left: number; files: number; versions: number; stored: number; problem: string | null };
export type Version = { id: number; name: string; size: number; modified: number; current: boolean };
export type SpaceRow = { id: number; name: string; dir: boolean; size: number; files: number };
export type KindRow = { kind: string; size: number; files: number; types: { ending: string; size: number; files: number }[]; largest: { path: string; size: number }[] };
export type SpaceView = { path: string; size: number; files: number; parent: number | null; rows: SpaceRow[]; rest: number };
export type Twins = { size: number; files: { id: number; path: string; modified: number }[] };
/** What a file operation did. `lost` items replaced something or were deleted for good. */
export type Outcome = { done: boolean; undoable: number; lost: number; /** Asked to move, but only copied. */ kept: boolean };
/** A row's position and id. */
export type Found = [number, number] | null;

export type When = { what: "any" } | { what: "name" | "ending" | "kind"; value: string } | { what: "larger" | "smaller" | "older" | "newer"; value: number };
export type Then = { what: "move"; to: string; sub: string } | { what: "rename"; name: string } | { what: "recycle" };
export type FolderRule = { name: string; folder: string; auto: boolean; when: When[]; then: Then };
/** `to` is null for the Recycle Bin. */
export type RuleStep = { from: string; to: string | null; rule: number };

/** A PC with VynK Files; `address` only while it is there. */
export type NearbyState = { on: boolean; name: string; folder: string; address: string | null; devices: { id: string; name: string; paired: boolean; address: string | null }[] };
export type Question = { kind: "pair"; name: string; code: string } | { kind: "take"; name: string; files: number; bytes: number; first: string[] };

export const api = {
  nearby: () => invoke<NearbyState>("nearby"),
  setNearby: ({ on, name, folder }: NearbyState) => invoke<void>("set_nearby", { on, name, folder }),
  pair: (address: string, id: number) => invoke<boolean>("pair", { address, id }),
  forgetPc: (id: string) => invoke<void>("forget_pc", { id }),
  sendNear: (tab: number, ids: number[], to: string, id: number) => invoke<boolean>("send_near", { tab, ids, to, id }),
  answer: (id: number, yes: boolean) => invoke<void>("answer", { id, yes }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  rules: () => invoke<FolderRule[]>("rules"),
  setRules: (rules: FolderRule[]) => invoke<void>("set_rules", { rules }),
  planRules: () => invoke<{ steps: RuleStep[]; more: number }>("plan_rules"),
  applyRules: (id: number) => invoke<Outcome>("apply_rules", { id }),
  open: (tab: number, path: string, spec: ViewSpec) => invoke<Status>("open_folder", { tab, path, spec }),
  search: (tab: number, label: string, base: string, text: string, spec: ViewSpec) => invoke<Status>("search", { tab, label, base, text, spec }),
  stop: (tab: number) => invoke<void>("stop", { tab }),
  /** The folder meant by what was typed in the address bar, or null when it is only a word to look for. */
  resolve: (base: string, text: string) => invoke<string | null>("resolve", { base, text }),
  closeTab: (tab: number) => invoke<void>("close_tab", { tab }),
  refresh: (tab: number) => invoke<void>("refresh", { tab }),
  setView: (tab: number, spec: ViewSpec) => invoke<void>("set_view", { tab, spec }),
  rows: (tab: number, start: number, end: number) => invoke<{ version: number; start: number; rows: Row[] }>("rows", { tab, start, end }),
  groups: (tab: number) => invoke<{ version: number; groups: [number, string][] }>("groups", { tab }),
  range: (tab: number, a: number, b: number) => invoke<number[]>("range", { tab, a, b }),
  resync: (tab: number, ids: number[], focus: number | null) => invoke<{ ids: number[]; focus: number | null }>("resync", { tab, ids, focus }),
  locate: (tab: number, name: string) => invoke<Found>("locate", { tab, name }),
  findPrefix: (tab: number, text: string, from: number) => invoke<Found>("find_prefix", { tab, text, from }),
  home: () => invoke<HomeInfo>("home"),
  recent: () => invoke<Recent[]>("recent"),
  openRecent: (id: number) => invoke<string | null>("open_recent", { id }),
  openFile: (tab: number, id: number) => invoke<string | null>("open_file", { tab, id }),
  newFolder: (tab: number, job: number) => invoke<string>("new_folder", { tab, job }),
  rename: (tab: number, id: number, name: string, job: number) => invoke<Outcome>("rename", { tab, id, name, job }),
  recycle: (tab: number, ids: number[], job: number) => invoke<Outcome>("recycle", { tab, ids, job }),
  /** From the Recycle Bin; without ids, everything. */
  restore: (tab: number, ids: number[]) => invoke<Outcome>("restore", { tab, ids }),
  /** Deletes what is in the Recycle Bin for good; without ids, everything. False when it was stopped. */
  erase: (tab: number, ids: number[], id: number) => invoke<boolean>("erase", { tab, ids, id }),
  copy: (tab: number, ids: number[], kind: "copy" | "move") => invoke<void>("copy", { tab, ids, kind }),
  paste: (tab: number, job: number) => invoke<Outcome>("paste", { tab, job }),
  dropFiles: (tab: number, files: string[], folder: number | null, internal: boolean, job: number, to: string | null = null) => invoke<Outcome>("drop_files", { tab, files, folder, internal, job, to }),
  windowsMenu: (tab: number, ids: number[]) => invoke<void>("windows_menu", { tab, ids }),
  sendTo: (tab: number, ids: number[], to: number, kind: "copy" | "move", job: number) => invoke<Outcome>("send_to", { tab, ids, to, kind, job }),
  undo: (again = false) => invoke<string>("undo", { again }),
  planNames: (tab: number, ids: number[], rule: Rule) => invoke<Plan[]>("plan_names", { tab, ids, rule }),
  renameAll: (tab: number, ids: number[], rule: Rule) => invoke<Outcome>("rename_all", { tab, ids, rule }),
  quick: (text: string) => invoke<(Recent & { dir: boolean })[]>("quick", { text }),
  explain: (text: string) => invoke<string>("explain", { text }),
  library: () => invoke<Library>("library"),
  setLibrary: (settings: Library["settings"]) => invoke<Library>("set_library", { settings }),
  forgetVersions: () => invoke<Library>("forget_versions"),
  /** Without an id: the files that are gone from the open folder. */
  versions: (tab: number, id: number | null) => invoke<Version[]>("versions", { tab, id }),
  bringBack: (tab: number, version: number) => invoke<string>("bring_back", { tab, version }),
  cancel: (id: number) => invoke<void>("cancel", { id }),
  convert: (tab: number, ids: number[], to: string, id: number) => invoke<number | null>("convert", { tab, ids, to, id }),
  takesOver: (on: boolean | null = null) => invoke<boolean>("takes_over", { on }),
  startedWith: () => invoke<string | null>("started_with"),
  duplicate: (tab: number, ids: number[]) => invoke<Outcome>("duplicate", { tab, ids }),
  setTag: (tab: number, ids: number[], colour: string | null) => invoke<void>("set_tag", { tab, ids, colour }),
  compare: (tab: number, other: number) => invoke<[number, Difference][]>("compare", { tab, other }),
  details: (tab: number, id: number) => invoke<{ created: number | null; facts: [string, string][] }>("read_details", { tab, id }),
  folderSize: (tab: number, ids: number[], id: number) => invoke<{ size: number; files: number } | null>("folder_size", { tab, ids, id }),
  viewMap: (node: number) => invoke<Block | null>("view_map", { node }),
  fetch: (tab: number, ids: number[], look: boolean, id: number) => invoke<boolean>("fetch", { tab, ids, look, id }),
  unlock: (tab: number, id: number | null, password: string) => invoke<boolean>("unlock", { tab, id, password }),
  zip: (tab: number, ids: number[], unpack: boolean, id: number, kind = "zip") => invoke<string | null>("zip", { tab, ids, unpack, kind, id }),
  readSpace: (path: string, id: number) => invoke<SpaceView | null>("read_space", { path, id }),
  viewTypes: (node: number) => invoke<KindRow[] | null>("view_types", { node }),
  viewSpace: (node: number) => invoke<SpaceView | null>("view_space", { node }),
  findTwins: (path: string, id: number) => invoke<Twins[] | null>("find_twins", { path, id }),
  recycleTwins: (ids: number[]) => invoke<Outcome>("recycle_twins", { ids }),
  dropFound: () => invoke<void>("drop_found"),
  phones: () => invoke<Place[]>("phones"),
  eject: (drive: string) => invoke<void>("eject", { drive }),
  canConnect: () => invoke<boolean>("can_connect"),
  getHelper: (id: number) => invoke<boolean>("get_helper", { id }),
  probe: (host: string, port: string) => invoke<[string, string]>("probe", { host, port }),
  connect: (wish: Wish, id: number) => invoke<string | null>("connect", { wish, id }),
  disconnect: (name: string) => invoke<void>("disconnect", { name }),
  saveBack: (copy: number, id: number) => invoke<Outcome>("save_back", { copy, id }),
  newWindow: (tabs: string, at: [number, number] | null) => invoke<void>("new_window", { tabs, at }),
  handed: () => invoke<string | null>("handed"),
  quit: () => invoke<void>("quit"),
  previewText: (tab: number, id: number) => invoke<{ text: string; more: boolean } | null>("preview_text", { tab, id }),
  dragOut: (tab: number, ids: number[]) => invoke<void>("drag_out", { tab, ids }),
};

/** The address of a file's picture, its icon, or the file itself. Changes with the file, so nothing old is shown. */
export const fileUrl = (kind: "thumb" | "icon" | "file", tab: number, row: Row, size?: number) =>
  `http://vynk.localhost/${kind}/${tab}/${row.id}${size ? `/${size}` : ""}?${row.modified}-${row.size}`;
