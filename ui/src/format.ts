const number = new Intl.NumberFormat();
const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

export const count = (n: number) => number.format(n);
export const items = (n: number) => `${count(n)} ${n === 1 ? "item" : "items"}`;

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  let v = bytes;
  let u = -1;
  do {
    v /= 1024;
    u++;
  } while (v >= 999.5 && u < 4);
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${["KB", "MB", "GB", "TB", "PB"][u]}`;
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
  [/\.(png|jpe?g|jfif|gif|webp|bmp|tiff?|heic|heif|avif|ico|cr2|nef|arw|dng)$/i, [["jpg", "JPG picture"], ["png", "PNG picture"], ["tiff", "TIFF picture"]]],
  [/\.(mp3|wav|flac|m4a|aac|wma)$/i, [["mp3", "MP3 sound"], ["m4a", "M4A sound"], ["wav", "WAV sound"]]],
  [/\.(mp4|mov|mkv|avi|wmv|m4v|webm|3gp)$/i, [["mp4", "MP4 film"], ["mp3", "MP3, only the sound"]]],
];
/** What a file can be made into: ending and name. */
export const formsFor = (name: string) => (convertible.find(([e]) => e.test(name))?.[1] ?? []).filter(([to]) => !name.toLowerCase().endsWith(`.${to}`));

/** The archives that can be made: ending and name. */
export const archives: [string, string][] = [["zip", "Zip: opens everywhere"], ["7z", "7z: the smallest"], ["tar.zst", "tar.zst: the quickest"], ["tar.gz", "tar.gz: for Linux and Mac"], ["tar", "tar: not made smaller"]];

const groupWords: Record<string, string> = {
  folders: "Folders", empty: "Empty", small: "Small (under 1 MB)", medium: "Medium (1 to 128 MB)", large: "Large (128 MB to 1 GB)", huge: "Huge (over 1 GB)", other: "Other files",
  later: "In the future", today: "Today", yesterday: "Yesterday", "this week": "Earlier this week", "last week": "Last week", "this month": "Earlier this month", "last month": "Last month", "this year": "Earlier this year", "long ago": "Long ago",
};
export const groupName = (word: string) => groupWords[word] ?? word;

/** Folders from the top down, each with its full path. */
export function crumbs(path: string): { name: string; path: string }[] {
  const share = path.startsWith("\\\\");
  const parts = path.split("\\").filter(Boolean);
  const top = share ? `\\\\${parts.slice(0, 2).join("\\")}` : `${parts[0]}\\`;
  const out = [{ name: isFar(path) ? parts[1] : share ? top : parts[0], path: top }];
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
  if (search?.text.startsWith("tag:")) return `${search.text[4].toUpperCase()}${search.text.slice(5)} tag`;
  return search ? `Search: ${search.text}` : path ? crumbs(path).at(-1)!.name : "Home";
}
export const join = (dir: string, name: string) => (dir.endsWith("\\") ? dir + name : `${dir}\\${name}`);
