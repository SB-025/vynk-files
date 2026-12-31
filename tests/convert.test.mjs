import fs from "node:fs";
import { run } from "./lib.mjs";

run("convert", (h) => {
  fs.writeFileSync(`${h}/Music/song.txt`, "la");
  fs.mkdirSync(`${h}/OneDrive`);
  fs.writeFileSync(`${h}/OneDrive/shared.txt`, "x");
  fs.writeFileSync(`${h}/Pictures/a.png`, Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"));
  fs.writeFileSync(`${h}/Pictures/bad.png`, "nonsense");
}, async (t) => {
  const { home, ok, until, list, toast, open, menu, press, entry, key, texts } = t;
  ok("starts with the folder it was given", await list("song.txt"), (await texts("tab")).join());
  await open(`${home}\\Pictures`);
  await menu("a.png", "Convert…");
  await press("Make a JPG picture");
  ok("makes a jpg", (await list("a.jpg", "a.png", "bad.png")) && fs.readFileSync(`${home}/Pictures/a.jpg`)[0] === 0xff, await toast());
  await press("Undo");
  ok("undo takes it away", await list("a.png", "bad.png"));
  await menu("bad.png", "Convert…");
  await press("Make a JPG picture");
  ok("says when it can't", (await until(async () => /couldn't be converted/.test(await toast()))) && (await list("a.png", "bad.png")), await toast());
  await entry("OneDrive");
  ok("cloud folder", await list("shared.txt"));
  await key("ctrl-,");
  await press("Open folders with VynK Files");
  ok("doesn't take over while only tried out", await until(async () => /only once VynK Files is installed/.test((await texts("status")).join())), (await texts("status")).join());
}, (h) => [`${h}\\Music`]);
