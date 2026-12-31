// Changing what is in archives, saving opened copies back, and disc images.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { run } from "./lib.mjs";

let docs;
await run("changes", (home) => {
  docs = `${home}\\Documents`;
  fs.mkdirSync(`${docs}/box/deep`, { recursive: true });
  fs.writeFileSync(`${docs}/box/a.txt`, "one");
  fs.writeFileSync(`${docs}/box/deep/b.txt`, "two");
  // a "document" that changes itself when it is opened, as an editor would
  fs.writeFileSync(`${docs}/box/note.cmd`, '@echo rem changed>>"%~f0"\r\n');
  fs.writeFileSync(`${docs}/new.txt`, "new");
  for (const f of ["box.zip", "box.7z"]) execFileSync("C:/Windows/System32/tar.exe", ["-a", "-c", "-f", f, "box"], { cwd: docs });
  execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tests/native/iso.ps1", path.resolve(`${docs}/box`), path.resolve(`${docs}/disc.iso`)]);
}, async (t) => {
  const { ok, until, key, click, press, names, toast, open, rename, has, find } = t;
  const list = (...want) => until(async () => (await names()).sort().join() === want.sort().join(), 12000);
  const inside = (f) => execFileSync("C:/Windows/System32/tar.exe", ["-t", "-f", f], { cwd: docs, encoding: "utf8" });
  for (const f of ["box.zip", "box.7z"]) {
    await open(docs);
    await click("new.txt");
    await key("ctrl-c");
    await t.wait(400);
    await open(`${docs}\\${f}\\box`);
    await key("ctrl-v");
    ok(`${f}: paste adds a file`, (await list("a.txt", "deep", "note.cmd", "new.txt")) && inside(f).includes("box/new.txt"), await toast());
    await click("new.txt");
    await key("f2");
    await rename("neu ü.txt");
    ok(`${f}: rename`, await list("a.txt", "deep", "note.cmd", "neu ü.txt"), await toast());
    await click("deep");
    await key("delete");
    ok(`${f}: delete`, await list("a.txt", "note.cmd", "neu ü.txt"), await toast());
    await press("Undo");
    ok(`${f}: undo`, (await list("a.txt", "deep", "note.cmd", "neu ü.txt")) && inside(f).includes("deep/b.txt"), await toast());
    await key("ctrl-shift-n");
    ok(`${f}: new folder`, await until(() => has("New name")));
    await rename("fresh");
    ok(`${f}: named`, await list("a.txt", "deep", "note.cmd", "neu ü.txt", "fresh"), await toast());
  }
  ok("nothing left over", !fs.readdirSync(docs).some((n) => n.startsWith("vynk-new")));

  await open(`${docs}\\box.zip\\box`);
  await click("note.cmd", "count=2");
  ok("a changed copy is noticed", await until(() => has("Save it in the archive"), 12000));
  await t.shot("saved-copy");
  await press("Save it in the archive");
  ok("and saved in the archive", await until(async () => /is saved in the archive/.test(await toast()), 12000), await toast());
  ok("the archive has it", execFileSync("C:/Windows/System32/tar.exe", ["-x", "-O", "-f", "box.zip", "box/note.cmd"], { cwd: docs, encoding: "utf8" }).includes("rem changed"));

  await open(docs);
  await click("disc.iso", "count=2");
  ok("a disc image opens as a drive", await list("a.txt", "deep", "note.cmd"), await toast());
  const eject = async () => (await find("role:button")).filter((e) => /^Eject/.test(e.label));
  ok("it can be ejected", await until(async () => (await eject()).length === 1, 12000));
  await t.shot("disc");
  await press((await eject())[0].label);
  ok("ejected", await until(async () => (await eject()).length === 0, 12000), await toast());
  let free = true;
  try { fs.renameSync(`${docs}/disc.iso`, `${docs}/disc2.iso`); } catch { free = false; }
  ok("the image is free again", free);
});
