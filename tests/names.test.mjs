import fs from "node:fs";
import { run } from "./lib.mjs";

run("names", (h) => {
  fs.mkdirSync(`${h}/Pictures/Goa`);
  for (let i = 1; i <= 3; i++) fs.writeFileSync(`${h}/Pictures/Goa/IMG_${i}.jpg`, `picture ${i}`);
  fs.writeFileSync(`${h}/Documents/electricity bill.txt`, "x");
}, async (t) => {
  const { home, ok, until, key, fill, list, names, toast, has, press, write, find, choose } = t;
  await key("ctrl-f");
  ok("finds while typing", await until(async () => (await fill("electr"), await t.wait(120), await has("electricity bill.txt")), 15000));
  await t.shot("typing");
  fs.writeFileSync(`${home}/Documents/brand new thing.txt`, "x");
  ok("knows a new file at once", await until(async () => (await fill("brand"), await t.wait(40), await fill("brand new"), await t.wait(60), await has("brand new thing.txt"))));
  await fill("goa");
  await until(() => has("Goa"));
  await press("Goa");
  ok("opens a folder it found", await list("IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"));

  await key("ctrl-a");
  await key("f2");
  const news = async () => (await find("role:label")).filter((e) => /^new-name|/.test(e.id ?? "")).map((e) => e.label);
  await write("Find", "img_");
  await write("Replace with", "Photo ");
  ok("shows the new names first", await until(async () => /Photo 1\.jpg,Photo 2\.jpg,Photo 3\.jpg/.test((await news()).join())), (await news()).join());
  await write("Replace with", "a?b");
  ok("says what can't be", await until(async () => /can't contain/.test((await news()).join())), (await news()).join());
  await press("One name with numbers");
  await write("Name", "Goa trip");
  await until(async () => /Goa trip 1\.jpg/.test((await news()).join()));
  await choose("Letters", "ALL LARGE");
  ok("large letters", await until(async () => /GOA TRIP 1\.jpg/i.test((await news()).join()) && /GOA/.test((await news()).join())), (await news()).join());
  await choose("Letters", "As they are");
  await until(async () => /Goa trip 1\.jpg/.test((await news()).join()));
  await t.shot("rename");
  await press("Rename 3");
  ok("renames them all", (await list("Goa trip 1.jpg", "Goa trip 2.jpg", "Goa trip 3.jpg")) && fs.readFileSync(`${home}/Pictures/Goa/Goa trip 2.jpg`, "utf8") === "picture 2", await toast());
  await key("ctrl-z");
  ok("one undo for all", await list("IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"));
  await key("ctrl-y");
  ok("redo", await list("Goa trip 1.jpg", "Goa trip 2.jpg", "Goa trip 3.jpg"), await toast());
  await key("ctrl-z");
  await until(async () => (await names())[0] === "IMG_1.jpg");
  await key("ctrl-shift-z");
  ok("redo with Ctrl+Shift+Z", await until(async () => (await names())[0] === "Goa trip 1.jpg"));
  await key("ctrl-y");
  ok("nothing more to redo", await until(async () => /nothing to redo/.test(await toast())));
});
