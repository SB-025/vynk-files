// Every text of the program has to be in every language, with the same gaps to fill in and all its plurals.
// Those it can't see in the code are in `extra.txt`, those of the engine in `engine.txt`.
// `node tests/languages.mjs list` prints the texts, those with plurals with a * before them.
import fs from "node:fs";

const dir = "app/languages";
const sources = (d) => fs.readdirSync(d).filter((f) => f.endsWith(".rs")).map((f) => fs.readFileSync(`${d}/${f}`, "utf8").split("#[cfg(test)]")[0]).join("\n");
const [app, engineCode] = [sources("app/src"), sources("crates/vynk-core/src")];
const texts = new Set();
const plural = new Set();
const plain = (s) => s.replace(/\\u\{(\w+)\}/g, (_, h) => String.fromCodePoint(parseInt(h, 16))).replace(/\\n/g, "\n").replace(/\\(["\\'])/g, "$1");
/** The texts between a bracket and the one that closes it. */
function inside(code, from) {
  const out = [];
  let deep = 1;
  let i = from;
  for (; deep && i < code.length; i++) {
    if (code[i] === '"') {
      const start = ++i;
      while (code[i] !== '"') i += code[i] === "\\" ? 2 : 1;
      out.push(plain(code.slice(start, i)));
    } else if (code[i] === "'" && code[i + 2] === "'") i += 2;
    else if ("([".includes(code[i])) deep++;
    else if (")]".includes(code[i])) deep--;
  }
  return out;
}
const like = (s) => /\p{L}/u.test(s) && !/^[a-z0-9]+$/.test(s); // "older" and such name things in the code
// what is looked up, also by way of a function that does it
for (const m of app.matchAll(/(?<![\w.])(t|tf|title2|head|letters)\(/g)) for (const s of inside(app, m.index + m[0].length)) if (like(s)) texts.add(s);
for (const m of app.matchAll(/(?<![\w.])tn\(/g)) {
  const all = inside(app, m.index + m[0].length).filter(like);
  if (all.length === 2) texts.add(all[1]), plural.add(all[1]);
}
for (const m of app.matchAll(/\.with_key\(|\bpart\(|\btick\(|self\.ways\(|self\.item\(|\bplain\("[\w-]+", "/g)) for (const s of inside(app, m.index + m[0].replace(/\(.*/, "(").length)) if (like(s) && s.length > 2) texts.add(s);
for (const m of app.matchAll(/const (?:KINDS|RULE_KINDS|CONDITIONS|SUBS|COMMANDS)[^=]*= \[/g)) for (const s of inside(app, m.index + m[0].length)) if (like(s)) texts.add(s);
for (const s of [...texts]) if (/^(\{[^}]*\}|[^\p{L}])*$/u.test(s) || /^[a-z]+([A-Z-][a-z]*)+$|^tar\.\w+$|^\{year\}/.test(s)) texts.delete(s); // names of things and patterns
for (const s of texts) if (s.startsWith("… Only")) texts.delete(s);

let bad = 0;
const wrong = (...w) => (bad++, console.log("FAIL", ...w));
// what is listed has to be in the code as well
const flat = (s) => plain(s).replace(/\{[\w:.]*\}/g, "{}");
for (const c of ["Red", "Orange", "Yellow", "Green", "Blue", "Purple"]) texts.add(c); // made from the names of the tags
const code = flat(app + engineCode);
for (const f of ["engine.txt", "extra.txt"]) for (const s of fs.readFileSync(`${dir}/${f}`, "utf8").split(/\r?\n/).filter(Boolean)) {
  if (!code.includes(flat(s))) wrong("not in the code any more:", s);
  texts.add(plain(s));
}
if (process.argv[2] === "list") {
  console.log([...texts].map((s) => (plural.has(s) ? "*" : "") + JSON.stringify(s).slice(1, -1)).join("\n"));
  process.exit(bad ? 1 : 0);
}
const gaps = (s) => (s.match(/\{\w+\}|#/g) ?? []).sort().join();
const files = fs.readdirSync(dir).filter((f) => f.endsWith(".json"));
for (const f of files) {
  const l = f.slice(0, -5);
  const words = JSON.parse(fs.readFileSync(`${dir}/${f}`, "utf8"));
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
