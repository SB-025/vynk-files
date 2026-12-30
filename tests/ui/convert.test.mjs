import fs from "node:fs";
import { run } from "./lib.mjs";

run("convert", 9358, (h) => {
  fs.writeFileSync(`${h}/Music/song.txt`, "la");
  fs.mkdirSync(`${h}/OneDrive`);
  fs.writeFileSync(`${h}/OneDrive/shared.txt`, "x");
  fs.writeFileSync(`${h}/Pictures/a.png`, Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"));
  fs.writeFileSync(`${h}/Pictures/bad.png`, "nonsense");
}, async ({ p, home, ok, until, names, toast, open, menu }) => {
  const list = async (...n) => until(async () => (await names()).join() === n.join());
  ok("starts with the folder it was given", await list("song.txt"), (await p.locator(".tab").allInnerTexts()).join());
  await open(`${home}/Pictures`);
  await menu("a.png", "Convert…");
  await p.locator(".menu").getByText("Make a JPG picture").click();
  ok("makes a jpg", await list("a.jpg", "a.png", "bad.png") && fs.readFileSync(`${home}/Pictures/a.jpg`)[0] === 0xff, await toast());
  await p.locator(".toast .undo").click();
  ok("undo takes it away", await list("a.png", "bad.png"));
  await menu("bad.png", "Convert…");
  await p.locator(".menu").getByText("Make a JPG picture").click();
  ok("says when it can't", await until(async () => /couldn't be converted/.test(await toast())) && (await list("a.png", "bad.png")), await toast());
  await p.locator(".sidebar").getByText("OneDrive").click();
  ok("cloud folder", await list("shared.txt"));
  await p.locator(".sidebar .foot").click();
  await p.getByLabel("Open folders with VynK Files").click();
  ok("doesn't take over while only tried out", await until(async () => /only once VynK Files is installed/.test(await toast())));
}, (h) => [`${h}\\Music`]);
