/** The languages. English is in the code itself; the others are found by the English text in languages/*.json. */
export const languages: Record<string, string> = {
  en: "English", ar: "العربية", de: "Deutsch", es: "Español", fr: "Français", hi: "हिन्दी", it: "Italiano", ja: "日本語", pt: "Português (Brasil)", ru: "Русский", zh: "简体中文",
};
const files = import.meta.glob<Record<string, string>>("./languages/*.json", { import: "default" });

/** What the user chose; "" is the language of Windows. */
export const savedLanguage = () => localStorage.getItem("language") ?? "";
const own = navigator.language.split("-")[0];
export const language = [savedLanguage(), own].find((l) => l in languages) ?? "en";
/** For dates and numbers: as Windows has them, unless another language was chosen. */
export const locale = language === own ? undefined : language;

export const rtl = language === "ar";

let words: Record<string, string> = {};
/** Before anything is drawn: texts are looked up while the other modules load. */
export async function loadLanguage() {
  const r = document.documentElement;
  r.lang = language;
  r.dir = rtl ? "rtl" : "ltr";
  if (language !== "en") words = await files[`./languages/${language}.json`]();
}
/** Starts the window again in another language; its tabs come back. */
export function setLanguage(to: string) {
  localStorage.setItem("language", to);
  location.reload();
}

type Part = string | number | null | undefined | false;
const fill = (text: string, parts: Part[]) => (parts.length ? text.replace(/\{(\d)\}/g, (_, i) => String(parts[i] || (parts[i] === 0 ? 0 : ""))) : text);

/** A text in the user's language, with {0}, {1}… filled in. */
export const t = (text: string, ...parts: Part[]) => fill(words[text] ?? text, parts);

const rules = new Intl.PluralRules(language);
const numbers = new Intl.NumberFormat(locale);
const forms = ["zero", "one", "two", "few", "many", "other"].filter((f) => (rules.resolvedOptions().pluralCategories as string[]).includes(f));
/** The same for a number of things. A translation has all forms its language needs, with | between them. */
export function tn(n: number, one: string, many: string) {
  const all = words[many]?.split("|");
  return fill(all ? (all[forms.indexOf(rules.select(n))] ?? all.at(-1)!) : n === 1 ? one : many, [numbers.format(n)]);
}

let shapes: [RegExp, string][] | undefined;
/** What the engine says, which is always English: found by its shape. */
export function told(what: unknown): string {
  const text = String(what);
  if (language === "en") return text;
  if (words[text]) return words[text];
  const some = /^(\d+) items?$/.exec(text);
  if (some) return tn(Number(some[1]), "{0} item", "{0} items");
  // the longest first: it says the most
  shapes ??= Object.keys(words).filter((k) => /\{\d\}/.test(k) && /[a-z]{2}/.test(k)).sort((a, b) => b.length - a.length)
    .map((k) => [new RegExp(`^${k.replace(/[.*+?^$()|[\]\\]/g, "\\$&").replace(/\{\d\}/g, "([^]+?)")}$`), k]);
  for (const [shape, k] of shapes) {
    const m = shape.exec(text);
    if (m) return fill(words[k].split("|").at(-1)!, m.slice(1).map((p) => (/^\d+ items?$|\.$/.test(p) ? told(p) : p)));
  }
  return text;
}
