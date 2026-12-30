// All suites, four at a time so that a small PC keeps its breath: npm run test:ui
import { spawn } from "node:child_process";
import fs from "node:fs";
const suites = fs.readdirSync(new URL(".", import.meta.url)).filter((f) => f.endsWith(".test.mjs"));
let bad = 0;
// there is only one clipboard: the suites that use it go one after another
const clip = suites.filter((f) => /Control\+[cxv]"/.test(fs.readFileSync(new URL(f, import.meta.url), "utf8")));
const rest = suites.filter((f) => !clip.includes(f));
const next = async (list) => {
  for (let f; (f = list.shift()); ) if (await new Promise((r) => spawn(process.execPath, [`tests/ui/${f}`], { stdio: "inherit" }).on("exit", r))) bad++;
};
await Promise.all([next(clip), next(rest), next(rest), next(rest)]);
process.exit(bad ? 1 : 0);
