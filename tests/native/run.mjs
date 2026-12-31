// All suites of the new window, a few at a time: npm run test:native
import { spawn } from "node:child_process";
import fs from "node:fs";
const only = process.argv.slice(2);
const suites = fs.readdirSync(new URL(".", import.meta.url)).filter((f) => f.endsWith(".test.mjs") && (!only.length || only.some((o) => f.startsWith(o))));
let bad = 0;
// there is only one clipboard: the suites that use it go one after another
const clip = suites.filter((f) => /ctrl-[cxv]"/.test(fs.readFileSync(new URL(f, import.meta.url), "utf8")));
const rest = suites.filter((f) => !clip.includes(f));
const next = async (list) => {
  for (let f; (f = list.shift()); ) if (await new Promise((r) => spawn(process.execPath, [`tests/native/${f}`], { stdio: "inherit" }).on("exit", r))) bad++;
};
await Promise.all([next(clip), next(rest), next(rest), next(rest)]);
process.exit(bad ? 1 : 0);
