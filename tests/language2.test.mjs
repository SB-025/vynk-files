// A third of the other languages, one after another in one window.
import fs from "node:fs";
import { run } from "./lib.mjs";
import { others, speaker } from "./speak.mjs";

run("language2", (h) => {
  for (const n of ["a.txt", "b.txt", "c.pdf"]) fs.writeFileSync(`${h}/Documents/${n}`, n);
}, async (t) => {
  await t.open(`${t.home}/Documents`);
  const { look, speak } = speaker(t);
  for (const l of others.filter((_, i) => i % 3 === 1)) await look(l);
  await speak("en");
  t.ok("and back", await t.has("Recycle Bin"));
});
