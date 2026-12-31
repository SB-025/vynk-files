import { randomBytes } from "node:crypto";
import fs from "node:fs";
import { run } from "./lib.mjs";

await run("pause", (h) => {
  const part = randomBytes(16 << 20); // nothing to make smaller, so it takes a while
  const f = fs.openSync(`${h}/Documents/big.bin`, "w");
  for (let i = 0; i < 100; i++) fs.writeSync(f, part);
  fs.closeSync(f);
}, async (t) => {
  const { home, ok, until, open, menu, press, has, wait, shot, toast } = t;
  const docs = `${home}\\Documents`;
  /** How much the archive has grown to, under whichever name it is being written. */
  const size = () => fs.readdirSync(docs).filter((f) => f !== "big.bin").reduce((n, f) => n + fs.statSync(`${docs}/${f}`, { throwIfNoEntry: false })?.size, 0);
  await open(docs);
  await menu("big.bin", "Make a zip file");
  await press("Pause");
  ok("says that it is paused", await until(() => has("Continue")));
  await wait(400);
  const before = size();
  await wait(1200);
  ok("nothing happens meanwhile", size() === before && before > 0, `${before} ${size()}`);
  await shot("paused");
  await press("Continue");
  ok("goes on", await until(() => size() > before));
  await press("Pause");
  await until(() => has("Continue"));
  await press("Cancel");
  ok("a paused one can be cancelled", (await until(() => size() === 0)) && (await t.gone("Cancel")), `${size()} ${await toast()}`);
});
