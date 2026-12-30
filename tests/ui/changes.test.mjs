// Changing what is in archives, saving opened copies back, and disc images.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { run, shot } from "./lib.mjs";

let docs;
await run("changes", 9359, (home) => {
  docs = `${home}/Documents`;
  fs.mkdirSync(`${docs}/box/deep`, { recursive: true });
  fs.writeFileSync(`${docs}/box/a.txt`, "one");
  fs.writeFileSync(`${docs}/box/deep/b.txt`, "two");
  // a "document" that changes itself when it is opened, as an editor would
  fs.writeFileSync(`${docs}/box/note.cmd`, '@echo rem changed>>"%~f0"\r\n');
  fs.writeFileSync(`${docs}/new.txt`, "new");
  for (const f of ["box.zip", "box.7z"]) execFileSync("C:/Windows/System32/tar.exe", ["-a", "-c", "-f", f, "box"], { cwd: docs });
  execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tests/ui/iso.ps1", path.resolve(`${docs}/box`), path.resolve(`${docs}/disc.iso`)]);
}, async ({ p, ok, until, act, row, names, toast, open, menu }) => {
  const list = (...want) => until(async () => (await names()).sort().join() === want.sort().join(), 12000);
  const inside = (f) => execFileSync("C:/Windows/System32/tar.exe", ["-t", "-f", f], { cwd: docs, encoding: "utf8" });
  for (const f of ["box.zip", "box.7z"]) {
    await open(docs);
    await row("new.txt").click();
    await p.keyboard.press("Control+c");
    await p.waitForTimeout(300);
    await open(`${docs}/${f}/box`);
    await p.keyboard.press("Control+v");
    ok(`${f}: paste adds a file`, await list("a.txt", "deep", "note.cmd", "new.txt") && inside(f).includes("box/new.txt"), await toast());
    await row("new.txt").click();
    await p.keyboard.press("F2");
    await p.locator("input.rename").fill("neu ü.txt");
    await p.keyboard.press("Enter");
    ok(`${f}: rename`, await list("a.txt", "deep", "note.cmd", "neu ü.txt"), await toast());
    await row("deep").click();
    await p.keyboard.press("Delete");
    ok(`${f}: delete`, await list("a.txt", "note.cmd", "neu ü.txt"), await toast());
    if (f === "box.zip") await shot(p, "archive-changed");
    await p.locator(".toast .undo").click();
    ok(`${f}: undo`, await list("a.txt", "deep", "note.cmd", "neu ü.txt") && inside(f).includes("deep/b.txt"), await toast());
    await act.locator('[aria-label="New folder"]').click();
    ok(`${f}: new folder`, await until(async () => (await p.locator("input.rename").count()) === 1));
    await p.locator("input.rename").fill("fresh");
    await p.keyboard.press("Enter");
    ok(`${f}: named`, await list("a.txt", "deep", "note.cmd", "neu ü.txt", "fresh"), await toast());
  }
  ok("nothing left over", !fs.readdirSync(docs).some((n) => n.startsWith("vynk-new")));

  await open(`${docs}/box.zip/box`);
  await row("note.cmd").dblclick();
  const bar = p.locator(".copies");
  ok("a changed copy is noticed", await until(async () => /note\.cmd/.test(await bar.innerText().catch(() => "")), 12000));
  await shot(p, "saved-copy");
  await bar.getByText("Save it in the archive").click();
  ok("and saved in the archive", await until(async () => /is saved in the archive/.test(await toast()), 12000), await toast());
  ok("the archive has it", execFileSync("C:/Windows/System32/tar.exe", ["-x", "-O", "-f", "box.zip", "box/note.cmd"], { cwd: docs, encoding: "utf8" }).includes("rem changed"));

  await open(docs);
  await row("disc.iso").dblclick();
  ok("a disc image opens as a drive", await list("a.txt", "deep", "note.cmd"), await toast());
  await p.evaluate(() => window.dispatchEvent(new Event("focus")));
  const eject = p.locator('[aria-label^="Eject"]');
  ok("it can be ejected", await until(async () => (await eject.count()) === 1));
  await shot(p, "disc");
  await eject.click({ force: true });
  ok("ejected", await until(async () => (await eject.count()) === 0) && (await act.locator(".cards").count()) > 0, await toast());
  let free = true;
  try { fs.renameSync(`${docs}/disc.iso`, `${docs}/disc2.iso`); } catch { free = false; }
  ok("the image is free again", free);
  void menu;
});
