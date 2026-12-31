// Every text of the interface has to be in every language, with the same gaps to fill in and all its plurals.
// `node tests/languages.mjs list` prints the texts.
import fs from "node:fs";

const dir = "ui/src";
const str = String.raw`"((?:[^"\\]|\\.)*)"`;
const texts = new Set();
const plural = new Set();
const add = (s) => texts.add(JSON.parse(`"${s}"`));
for (const f of fs.readdirSync(dir).filter((f) => /\.tsx?$/.test(f) && f !== "i18n.ts")) {
  const code = fs.readFileSync(`${dir}/${f}`, "utf8");
  for (const m of code.matchAll(new RegExp(String.raw`\bt\(${str}`, "g"))) add(m[1]);
  for (const m of code.matchAll(new RegExp(String.raw`\btn\([^"]*${str}, ${str}`, "g"))) add(m[2]), plural.add(JSON.parse(`"${m[2]}"`));
  if (f === "keys.ts") for (const m of code.matchAll(new RegExp(String.raw`^  \w+: \[${str}`, "gm"))) add(m[1]);
}
for (const s of ["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "Title", "Artist", "Album", "Length", "Dimensions", "Taken", "Camera", "Pages", "Author"]) texts.add(s);
// what the engine says has to be in its code as well
const engine = fs.readFileSync(`${dir}/languages/engine.txt`, "utf8").split(/\r?\n/).filter(Boolean);
const flat = (s) => s.replace(/\\"/g, '"').replace(/\{[\w:.]*\}/g, "{}");
const rust = flat(["crates/vynk-core/src", "src-tauri/src"].flatMap((d) => fs.readdirSync(d).filter((f) => f.endsWith(".rs")).map((f) => fs.readFileSync(`${d}/${f}`, "utf8"))).join("\n"));
let bad = 0;
const wrong = (...w) => (bad++, console.log("FAIL", ...w));
for (const s of engine) {
  if (!rust.includes(flat(s))) wrong("not in the engine:", s);
  texts.add(s);
}
if (process.argv[2] === "list") {
  console.log([...texts].map((s) => (plural.has(s) ? "*" : "") + JSON.stringify(s).slice(1, -1)).join("\n"));
  process.exit(bad ? 1 : 0);
}
const gaps = (s) => (s.match(/\{\w+\}|#/g) ?? []).sort().join();
const files = fs.readdirSync(`${dir}/languages`).filter((f) => f.endsWith(".json"));
for (const f of files) {
  const l = f.slice(0, -5);
  const words = JSON.parse(fs.readFileSync(`${dir}/languages/${f}`, "utf8"));
  const forms = new Intl.PluralRules(l).resolvedOptions().pluralCategories.length;
  // this one has only what is written in another way
  if (l !== "en-US") for (const s of texts) if (!words[s]) wrong(l, "lacks:", s);
  for (const [s, w] of Object.entries(words)) {
    if (!texts.has(s)) wrong(l, "has too much:", s);
    const all = w.split("|");
    if (all.length !== (plural.has(s) ? forms : 1)) wrong(l, `needs ${plural.has(s) ? forms : 1} forms:`, s, "=", w);
    // "one file" may do without the number
    if (all.some((x) => gaps(x) !== gaps(s)) && !(plural.has(s) && gaps(all.at(-1)) === gaps(s))) wrong(l, "other gaps:", s, "=", w);
  }
}
console.log(`[languages] ${bad ? `${bad} FAILED` : `ALL PASSED: ${texts.size} texts in ${files.length + 1} languages`}`);
process.exit(bad ? 1 : 0);
