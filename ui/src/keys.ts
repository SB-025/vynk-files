import { t } from "./i18n";
/** The keyboard shortcuts: what there is, which keys it has at first, and which the user chose. */
const commands = {
  newTab: ["New tab", "Ctrl+T"],
  closeTab: ["Close the tab", "Ctrl+W"],
  reopenTab: ["Reopen the closed tab", "Ctrl+Shift+T"],
  nextTab: ["Next tab", "Ctrl+Tab"],
  lastTab: ["Tab before", "Ctrl+Shift+Tab"],
  panes: ["Two panes side by side", "Ctrl+\\"],
  otherPane: ["Go to the other pane", "F6"],
  compare: ["Compare the two panes", "Shift+F2"],
  undo: ["Undo", "Ctrl+Z"],
  redo: ["Redo", "Ctrl+Y", "Ctrl+Shift+Z"],
  settings: ["Settings", "Ctrl+,"],
  back: ["Back", "Alt+Left"],
  forward: ["Forward", "Alt+Right"],
  up: ["Folder above", "Alt+Up", "Backspace"],
  home: ["Home", "Alt+Home"],
  address: ["Type a folder or path", "Ctrl+L"],
  search: ["Search", "Ctrl+F"],
  refresh: ["Refresh", "F5"],
  open: ["Open", "Enter"],
  preview: ["Preview", "Space"],
  details: ["Show or hide details", "Alt+P"],
  newFolder: ["New folder", "Ctrl+Shift+N"],
  rename: ["Rename", "F2"],
  copy: ["Copy", "Ctrl+C"],
  cut: ["Cut", "Ctrl+X"],
  paste: ["Paste", "Ctrl+V"],
  duplicate: ["Make a copy here", "Ctrl+D"],
  recycle: ["Move to Recycle Bin", "Delete"],
  selectAll: ["Select everything", "Ctrl+A"],
  list: ["Show as a list", "Ctrl+1"],
  tiles: ["Show as pictures", "Ctrl+2"],
  columns: ["Show in columns", "Ctrl+3"],
  hidden: ["Show or hide hidden items", "Ctrl+H"],
} satisfies Record<string, [string, ...string[]]>;

export type Command = keyof typeof commands;
export const all = Object.keys(commands) as Command[];
export const nameOf = (c: Command) => t(commands[c][0]);

type Chosen = Partial<Record<Command, string[]>>;
const read = (): Chosen => {
  try {
    const v = JSON.parse(localStorage.getItem("keys") ?? "");
    return Object.fromEntries(Object.entries(v).filter(([c, k]) => c in commands && Array.isArray(k) && k.every((x) => typeof x === "string")));
  } catch {
    return {}; // nothing was changed
  }
};
let chosen = read();
// changed in another window
window.addEventListener("storage", (e) => e.key === "keys" && (chosen = read()));
const save = (next: Chosen) => {
  chosen = next;
  localStorage.setItem("keys", JSON.stringify(next));
};

export const keysOf = (c: Command): string[] => chosen[c] ?? commands[c].slice(1);
/** The first key of a command, to show beside its name. */
export const keyOf = (c: Command) => keysOf(c)[0] ?? "";
/** "New tab (Ctrl+T)" */
export const withKey = (text: string, c: Command) => (keyOf(c) ? `${text} (${keyOf(c)})` : text);

const named: Record<string, string> = { " ": "Space", ArrowLeft: "Left", ArrowRight: "Right", ArrowUp: "Up", ArrowDown: "Down" };
/** The keys that are down, such as "Ctrl+Shift+N"; empty while only Ctrl, Alt or Shift is. */
export function pressed(e: KeyboardEvent | React.KeyboardEvent): string {
  const { key, code } = "nativeEvent" in e ? e.nativeEvent : e;
  if (["Control", "Shift", "Alt", "AltGraph", "Meta", "Dead", "Process", "Unidentified"].includes(key) || e.metaKey) return "";
  let k = named[key] ?? key;
  if (/^Digit\d$/.test(code) && (e.ctrlKey || e.altKey)) k = code[5];
  // on a keyboard with other letters, what is on the same place
  else if (k.length === 1 && k > "~" && /^Key[A-Z]$/.test(code)) k = code[3];
  if (k.length === 1) k = k.toUpperCase();
  return `${e.ctrlKey ? "Ctrl+" : ""}${e.altKey ? "Alt+" : ""}${e.shiftKey ? "Shift+" : ""}${k}`;
}

export function commandOf(e: KeyboardEvent): Command | null {
  const k = pressed(e);
  return k ? (all.find((c) => keysOf(c).includes(k)) ?? null) : null;
}

/** Why these keys can't be a shortcut. */
export function unfit(keys: string): string | null {
  const last = keys.split("+").at(-1) || "+";
  if (/^(Shift\+)?(Up|Down|Left|Right|Home|End|PageUp|PageDown|Tab|Escape)$/.test(keys)) return t("These keys move around in the list.");
  if (!/^(Ctrl|Alt)\+/.test(keys) && last.length === 1) return t("Letters alone find a file by its name. Add Ctrl or Alt.");
  if (keys === "Alt+F4") return t("Alt+F4 closes the window.");
  return null;
}

/** Gives a command other keys. Whoever had them loses them, and is returned. */
export function choose(c: Command, keys: string): Command | null {
  const before = all.find((x) => x !== c && keysOf(x).includes(keys)) ?? null;
  save({ ...chosen, ...(before && { [before]: keysOf(before).filter((k) => k !== keys) }), [c]: [keys] });
  return before;
}
export const clear = (c: Command) => save({ ...chosen, [c]: [] });
export const reset = () => save({});
export const changed = () => Object.keys(chosen).length > 0;
