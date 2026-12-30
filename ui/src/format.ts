import { locale, t, tn } from "./i18n";
const number = new Intl.NumberFormat(locale);
const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" });

export const count = (n: number) => number.format(n);
export const items = (n: number) => tn(n, "{0} item", "{0} items");

const units = ["KB", "MB", "GB", "TB", "PB"];
export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  let v = bytes;
  let u = -1;
  do {
    v /= 1024;
    u++;
  } while (v >= 999.5 && u < 4);
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${units[u]}`;
}

/** Some files carry no date at all, which Windows stores as the year 1601. */
export const when = (ms: number) => (ms < -11_000_000_000_000 ? "" : date.format(ms));

export function ext(name: string): string {
  const i = name.lastIndexOf(".");
  return i > 0 ? name.slice(i + 1).toLowerCase() : "";
}

/** Files that open like folders. */
export const isArchive = (name: string) => /.\.(zip|7z|rar|tar|tgz|tzst|tar\.(gz|zst))$/i.test(name);

export const BIN = "\\\\vynk.bin\\Recycle Bin";
/** On a server, in a cloud account, on a phone or in the Recycle Bin. */
export const isFar = (path: string) => /^\\\\vynk\.(remote|phone|bin)\\/i.test(path);
/** Not a plain folder on the disk. */
export const isPlace = (path: string) => isFar(path) || path.split("\\").some(isArchive);

const convertible: [RegExp, [string, string][]][] = [
  [/\.(png|jpe?g|jfif|gif|webp|bmp|tiff?|heic|heif|avif|ico|cr2|nef|arw|dng)$/i, [["jpg", t("JPG picture")], ["png", t("PNG picture")], ["tiff", t("TIFF picture")]]],
  [/\.(mp3|wav|flac|m4a|aac|wma)$/i, [["mp3", t("MP3 sound")], ["m4a", t("M4A sound")], ["wav", t("WAV sound")]]],
  [/\.(mp4|mov|mkv|avi|wmv|m4v|webm|3gp)$/i, [["mp4", t("MP4 film")], ["mp3", t("MP3, only the sound")]]],
];
/** What a file can be made into: ending and name. */
export const formsFor = (name: string) => (convertible.find(([e]) => e.test(name))?.[1] ?? []).filter(([to]) => !name.toLowerCase().endsWith(`.${to}`));

/** The archives that can be made: ending and name. */
export const archives: [string, string][] = [["zip", t("Zip: opens everywhere")], ["7z", t("7z: the smallest")], ["tar.zst", t("tar.zst: the quickest")], ["tar.gz", t("tar.gz: for Linux and Mac")], ["tar", t("tar: not made smaller")]];

const groupWords: Record<string, string> = {
  folders: t("Folders"), empty: t("Empty"), small: t("Small (under 1 MB)"), medium: t("Medium (1 to 128 MB)"), large: t("Large (128 MB to 1 GB)"), huge: t("Huge (over 1 GB)"), other: t("Other files"),
  later: t("In the future"), today: t("Today"), yesterday: t("Yesterday"), "this week": t("Earlier this week"), "last week": t("Last week"), "this month": t("Earlier this month"), "last month": t("Last month"), "this year": t("Earlier this year"), "long ago": t("Long ago"),
};
/** "Red" */
export const colourName = (c: string) => t(c[0].toUpperCase() + c.slice(1));
export const groupName = (word: string) => groupWords[word] ?? word;

/** Folders from the top down, each with its full path. */
export function crumbs(path: string): { name: string; path: string }[] {
  const share = path.startsWith("\\\\");
  const parts = path.split("\\").filter(Boolean);
  const top = share ? `\\\\${parts.slice(0, 2).join("\\")}` : `${parts[0]}\\`;
  const out = [{ name: top === BIN ? t("Recycle Bin") : isFar(path) ? parts[1] : share ? top : parts[0], path: top }];
  for (const name of parts.slice(share ? 2 : 1)) {
    const last = out[out.length - 1].path;
    out.push({ name, path: last.endsWith("\\") ? last + name : `${last}\\${name}` });
  }
  return out;
}

/** Search results have a place in a tab's history too: what was looked for, and in which folder ("" is the whole PC). */
export const searchPath = (base: string, text: string) => `search:${text}\n${base}`;
export function parseSearch(path: string): { text: string; base: string } | null {
  if (!path.startsWith("search:")) return null;
  const [text, base] = path.slice(7).split("\n");
  return { text, base };
}

/** The folder above, or "" (Home) at the top. Above search results is the folder that was searched. */
export function parent(path: string): string {
  const search = parseSearch(path);
  if (search) return search.base;
  const c = crumbs(path);
  return c.length > 1 ? c[c.length - 2].path : "";
}

export function title(path: string): string {
  const search = parseSearch(path);
  if (search?.text.startsWith("tag:")) return t("{0} tag", colourName(search.text.slice(4)));
  return search ? t("Search: {0}", search.text) : path ? crumbs(path).at(-1)!.name : t("Home");
}
export const join = (dir: string, name: string) => (dir.endsWith("\\") ? dir + name : `${dir}\\${name}`);
