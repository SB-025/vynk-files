import fs from "node:fs";
import { run } from "./lib.mjs";

const day = 86400000;
run("bin", (h) => {
  const d = `${h}/Documents`;
  fs.mkdirSync(`${d}/album/deep/er`, { recursive: true });
  fs.writeFileSync(`${d}/album/deep/er/low.txt`, "low");
  fs.writeFileSync(`${d}/album/song.mp3`, "la");
  for (const [n, age] of [["a.txt", 0], ["b.txt", 0], ["c.pdf", 1], ["old.txt", 900], ["z.pdf", 900]]) {
    fs.writeFileSync(`${d}/${n}`, n);
    const t = new Date(Date.now() - age * day);
    fs.utimesSync(`${d}/${n}`, t, t);
  }
  fs.mkdirSync(`${d}/many`);
  for (let i = 0; i < 300; i++) fs.writeFileSync(`${d}/many/${i}.txt`, String(i));
}, async (t) => {
  const { home, ok, until, key, click, press, list, names, toast, open, menu, entry, texts, find, row, has } = t;
  const docs = `${home}\\Documents`;
  const heads = () => texts("heading");
  const chosen = async () => (await t.rows()).filter((r) => r.selected).map((r) => r.label).join();
  const group = async (by) => {
    await press("Group the items");
    await press(by);
  };

  // ---- grouping
  await open(docs);
  await group("By date");
  ok("groups by date", await until(async () => /Today.*(Yesterday|Long ago)/.test((await heads()).join("|"))), (await heads()).join("|"));
  ok("an old file is in the last group", (await names()).slice(-2).join() === "old.txt,z.pdf", (await names()).join());
  await t.shot("groups");
  await group("By type");
  ok("groups by type", await until(async () => (await heads()).join() === "Folders,PDF,TXT"), (await heads()).join());
  await click("many");
  await key("down");
  ok("keys go past a heading", await until(async () => (await chosen()) === "c.pdf"), await chosen());
  await key("ctrl-2");
  ok("groups with pictures", await until(async () => (await t.rows())[0].bounds.height > 100 && (await heads()).length === 3));
  await click("album");
  await key("down");
  ok("and keys there", await until(async () => (await chosen()) === "c.pdf"), await chosen());
  await t.shot("groups-tiles");
  await key("ctrl-1");
  await group("No groups");
  ok("no groups again", await until(async () => !(await heads()).length));

  // ---- the Recycle Bin
  for (const n of ["a.txt", "b.txt", "album"]) {
    await click(n);
    await key("delete");
    await until(async () => !(await names()).includes(n));
  }
  await entry("Recycle Bin");
  const bin = (...n) => until(async () => (await names()).sort().join() === n.sort().join());
  ok("the bin shows what was deleted", await bin("a.txt", "album", "b.txt"), (await names()).join());
  await t.shot("bin");
  await click("a.txt", "count=2");
  ok("nothing opens in the bin", await until(async () => /Restore it first/.test(await toast())), await toast());
  await menu("a.txt", "Restore");
  ok("one is restored", await until(() => fs.existsSync(`${docs}/a.txt`)), await toast());
  ok("and leaves the bin", await bin("album", "b.txt"));
  await press("Undo");
  ok("undo puts it there again", (await until(() => !fs.existsSync(`${docs}/a.txt`))) && (await bin("a.txt", "album", "b.txt")));
  await menu("b.txt", "Delete for good…");
  await press("Cancel");
  ok("asks before deleting for good", (await names()).includes("b.txt"));
  await menu("b.txt", "Delete for good…");
  await press("Delete for good");
  ok("and does it", await bin("a.txt", "album"), await toast());
  await press("Restore everything");
  ok("everything is restored", await until(() => fs.existsSync(`${docs}/a.txt`) && fs.existsSync(`${docs}/album/deep/er/low.txt`)));
  await open(docs);

  // ---- dragged to the side, and archives
  const side = async (n) => (await find(t.label(n))).find((e) => e.bounds.x < 220).bounds;
  await t.cmd("scroll 100 500 0 3000");
  let b = await side("Videos");
  await t.cmd(`drag ${await row("many")} to ${b.x + 40} ${b.y + 12} duration=200 modifiers=ctrl`).catch(async () => t.cmd(`drag ${await row("many")} to ${b.x + 40} ${b.y + 12} duration=200`));
  ok("many files dropped on the side", await until(() => fs.existsSync(`${home}/Videos/many`) && fs.readdirSync(`${home}/Videos/many`).length === 300), await toast());
  if (!fs.existsSync(`${docs}/many`)) {
    await until(async () => /Put/.test(await toast()));
    await key("ctrl-z");
    ok("and undone", await until(() => fs.existsSync(`${docs}/many/299.txt`) && !fs.existsSync(`${home}/Videos/many`)));
  }
  b = await side("Recycle Bin");
  await until(async () => (await names()).includes("c.pdf"));
  await t.cmd(`drag ${await row("c.pdf")} to ${b.x + 40} ${b.y + 12} duration=200`);
  ok("dropped on the bin", await until(() => !fs.existsSync(`${docs}/c.pdf`)), await toast());
  for (const [kind, label] of [["7z", "7z: the smallest"], ["tar.zst", "tar.zst: the quickest"]]) {
    await until(async () => (await names()).includes("many"));
    await menu("many", "Make another archive…");
    await press(label);
    ok(`makes a ${kind}`, await until(async () => (await names()).includes(`many.${kind}`)), await toast());
    await click(`many.${kind}`, "count=2");
    ok("which opens", await list("many"));
    await open(docs);
  }
  // nothing of this stays in the real Recycle Bin
  await entry("Recycle Bin");
  await until(async () => (await names()).length > 0);
  await press("Empty the Recycle Bin…");
  await press("Delete for good");
  ok("empty at the end", await until(async () => (await names()).length === 0 && !(await has("Empty the Recycle Bin…"))));
});
