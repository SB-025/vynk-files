import fs from "node:fs";
import { run, shot } from "./lib.mjs";

const day = 86400000;
run("bin", 9362, (h) => {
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
  fs.mkdirSync(`${h}/Desktop/from/in`, { recursive: true });
  fs.writeFileSync(`${h}/Desktop/from/one.txt`, "one");
  fs.writeFileSync(`${h}/Desktop/from/in/two.txt`, "two");
}, async ({ p, home, ok, until, act, row, names, toast, open, menu }) => {
  const docs = `${home}/Documents`.replaceAll("/", "\\");
  const list = async (...n) => until(async () => (await names()).join() === n.join());
  const heads = () => act.locator(".slot.group").allInnerTexts();

  // ---- grouping
  await open(docs);
  await act.getByLabel("Group", { exact: true }).click();
  await p.locator(".menu").getByText("By date").click();
  ok("groups by date", await until(async () => /Today.*Yesterday|Today.*Long ago/s.test((await heads()).join("|"))), (await heads()).join("|"));
  ok("an old file is in the last group", (await names()).slice(-2).join() === "old.txt,z.pdf", (await names()).join());
  await shot(p, "groups");
  await act.getByLabel("Group", { exact: true }).click();
  await p.locator(".menu").getByText("By type").click();
  ok("groups by type", await until(async () => (await heads()).join() === "Folders,PDF,TXT"), (await heads()).join());
  await row("many").click();
  await p.keyboard.press("ArrowDown");
  ok("keys go past a heading", await until(async () => (await act.locator(".row.sel").getAttribute("data-name")) === "c.pdf"));
  await act.getByLabel("Show as pictures").click();
  ok("groups with pictures", await until(async () => (await act.locator(".slot.tile").count()) > 5 && (await heads()).length === 3));
  await row("album").click();
  await p.keyboard.press("ArrowDown");
  ok("and keys there", await until(async () => (await act.locator(".row.sel").getAttribute("data-name")) === "c.pdf"));
  await shot(p, "groups-tiles");
  await act.getByLabel("Show as a list").click();
  await act.getByLabel("Group", { exact: true }).click();
  await p.locator(".menu").getByText("No groups").click();
  ok("no groups again", await until(async () => !(await heads()).length));

  // ---- columns
  await act.getByLabel("Show in columns").click();
  await row("album").click();
  const column = (n) => act.locator(`.column[aria-label="${n}"]`);
  ok("the chosen folder shows beside", await until(async () => (await column("album").locator(".beam").allInnerTexts()).join() === "deep,song.mp3"));
  ok("the way here shows too", (await act.locator(".column .beam.on").allInnerTexts()).includes("Documents"));
  await shot(p, "columns");
  await p.keyboard.press("ArrowRight");
  ok("right goes in", await list("deep", "song.mp3"));
  await column("Documents").getByText("a.txt").click();
  ok("a file in a column is chosen in its folder", await until(async () => (await act.locator(".row.sel").getAttribute("data-name").catch(() => "")) === "a.txt"));
  await row("album").click();
  await column("album").getByText("deep").click();
  ok("a folder in a column opens", await list("er"));
  await p.keyboard.press("ArrowLeft");
  await list("deep", "song.mp3");
  await p.keyboard.press("ArrowLeft");
  ok("left goes back", await until(async () => (await names()).includes("many")));
  await act.getByLabel("Show in columns").click();
  ok("a list again", (await act.locator(".column").count()) === 0);

  // ---- the Recycle Bin
  const side = (n) => p.locator(".sidebar .side", { hasText: n }).first();
  for (const n of ["a.txt", "b.txt", "album"]) {
    await row(n).click();
    await p.keyboard.press("Delete");
    await until(async () => !(await names()).includes(n));
  }
  await side("Recycle Bin").click();
  ok("the bin shows what was deleted", await until(async () => (await names()).sort().join() === "a.txt,album,b.txt"), (await names()).join());
  ok("and where it was", (await row("a.txt").locator(".type").innerText()).endsWith("Documents"));
  await shot(p, "bin");
  await row("a.txt").dblclick();
  ok("nothing opens in the bin", await until(async () => /Restore it first/.test(await toast())));
  await row("a.txt").click();
  await p.keyboard.press("Control+x");
  ok("or is cut there", await until(async () => /Restore it first/.test(await toast())));
  await menu("a.txt", "Restore");
  ok("one is restored", await until(() => fs.existsSync(`${docs}/a.txt`)), await toast());
  ok("and leaves the bin", await until(async () => !(await names()).includes("a.txt")));
  await p.locator(".toast .undo").click();
  ok("undo puts it there again", await until(async () => !fs.existsSync(`${docs}/a.txt`) && (await names()).includes("a.txt")));
  await menu("b.txt", "Delete for good");
  await p.locator("[role=alertdialog]").getByText("Cancel").click();
  ok("asks before deleting for good", (await names()).includes("b.txt"));
  await menu("b.txt", "Delete for good");
  await p.locator("[role=alertdialog]").getByText("Delete for good", { exact: true }).click();
  ok("and does it", await until(async () => (await names()).sort().join() === "a.txt,album"), await toast());
  await act.getByText("Restore everything").click();
  ok("everything is restored", await until(() => fs.existsSync(`${docs}/a.txt`) && fs.existsSync(`${docs}/album/deep/er/low.txt`)));
  await open(docs);
  await row("album").click();
  await p.keyboard.press("Delete");
  await until(async () => !(await names()).includes("album"));
  await side("Recycle Bin").click();
  await until(async () => (await names()).join() === "album");
  await act.getByText("Empty the Recycle Bin…", { exact: true }).click();
  await p.locator("[role=alertdialog]").getByText("Delete for good", { exact: true }).click();
  ok("emptied", await until(async () => /is empty/.test(await act.locator(".empty").innerText().catch(() => ""))));

  // ---- dropping on the sidebar and on tabs, as Windows tells it
  const drop = async (el, files, kind = "drag-drop") => {
    const b = await el.boundingBox();
    await p.evaluate(([event, paths, x, y]) => window.__TAURI_INTERNALS__.invoke("plugin:event|emit", { event, payload: { paths, position: { x: x * devicePixelRatio, y: y * devicePixelRatio } } }), [`tauri://${kind}`, files, b.x + b.width / 2, b.y + b.height / 2]);
  };
  const from = `${home}\\Desktop\\from`.replaceAll("/", "\\");
  await drop(side("Pictures"), [from], "drag-over");
  ok("says where files would go", await until(async () => /Copy to Pictures/.test(await p.locator(".drophint").innerText().catch(() => ""))));
  await shot(p, "drop");
  await drop(side("Pictures"), [from]);
  ok("dropped on the sidebar", await until(() => fs.existsSync(`${home}/Pictures/from/in/two.txt`)), await toast());
  ok("the hint is gone", await until(async () => !(await p.locator(".drophint").count())));
  await p.keyboard.press("Control+z");
  ok("and undone", await until(() => !fs.existsSync(`${home}/Pictures/from`)), await toast());
  await open(`${home}\\Music`);
  await p.keyboard.press("Control+t");
  await drop(p.locator(".tab", { hasText: "Music" }), [`${from}\\one.txt`], "drag-over");
  ok("staying on a tab opens it", await until(async () => (await p.locator(".tab.on").innerText()).includes("Music")));
  await drop(p.locator(".tab", { hasText: "Music" }), [`${from}\\one.txt`]);
  ok("dropped on a tab", await until(() => fs.existsSync(`${home}/Music/one.txt`)));
  await drop(side("Recycle Bin"), [`${home}\\Music\\one.txt`.replaceAll("/", "\\")]);
  ok("dropped on the bin", await until(() => !fs.existsSync(`${home}/Music/one.txt`)), await toast());

  // ---- many at once, and archives
  await drop(side("Videos"), [`${docs}\\many`]);
  ok("many files are copied", await until(() => fs.existsSync(`${home}/Videos/many`) && fs.readdirSync(`${home}/Videos/many`).length === 300 && fs.readFileSync(`${home}/Videos/many/299.txt`, "utf8") === "299"));
  await open(docs);
  for (const [kind, label] of [["7z", "7z:"], ["tar.zst", "tar.zst:"]]) {
    await menu("many", "Make another archive");
    await p.locator(".menu").getByText(label).click();
    ok(`makes a ${kind}`, await until(async () => (await names()).includes(`many.${kind}`)), await toast());
    await row(`many.${kind}`).dblclick();
    ok("which opens", await list("many"));
    await open(docs);
  }
  // nothing of this stays in the real Recycle Bin
  await side("Recycle Bin").click();
  await until(async () => (await names()).length > 0);
  await act.getByText("Empty the Recycle Bin…", { exact: true }).click();
  await p.locator("[role=alertdialog]").getByText("Delete for good", { exact: true }).click();
  ok("empty at the end", await until(async () => /is empty/.test(await act.locator(".empty").innerText().catch(() => ""))));
});
