// A tab in a window of its own.
import fs from "node:fs";
import { run, shot } from "./lib.mjs";

let docs, home;
await run("windows", 9361, (h) => {
  home = h;
  docs = `${h}/Documents`;
  for (const f of ["a.txt", "b.txt"]) fs.writeFileSync(`${docs}/${f}`, f);
  fs.writeFileSync(`${h}/Downloads/twin1.bin`, "x".repeat(5000));
  fs.writeFileSync(`${h}/Downloads/twin2.bin`, "x".repeat(5000));
}, async ({ p, ok, until, open, names, app }) => {
  const pages = () => p.context().pages();
  const rows = (q) => q.locator(".browser.active .row").evaluateAll((l) => l.map((e) => e.dataset.name)).catch(() => []); // it may still be loading
  await open(docs);
  await p.keyboard.press("Control+t");
  await open(`${home}/Downloads`);
  await p.locator(".tab").first().click({ button: "right" });
  await p.locator(".menu").getByText("Move to a new window").click();
  ok("a second window", await until(() => pages().length === 2, 12000));
  const q = pages().find((x) => x !== p);
  q.setDefaultTimeout(6000);
  ok("with the tab in it", await until(async () => (await rows(q)).join() === "a.txt,b.txt"), (await rows(q)).join());
  ok("and gone from the first", (await p.locator(".tab").count()) === 1 && (await names()).join() === "twin1.bin,twin2.bin");
  await shot(q, "second-window");

  await q.locator('.row[data-name="a.txt"]').click();
  await q.keyboard.press("F2");
  await q.locator("input.rename").fill("c.txt");
  await q.keyboard.press("Enter");
  ok("files can be changed there", await until(() => fs.existsSync(`${docs}/c.txt`)));

  // drag a tab out of the window
  await p.keyboard.press("Control+t");
  await open(docs);
  const t = await p.locator(".tab").nth(1).boundingBox();
  await p.mouse.move(t.x + 20, t.y + 10);
  await p.mouse.down();
  await p.mouse.move(t.x + 60, t.y + 60, { steps: 4 });
  await p.mouse.move(300, -80, { steps: 4 });
  await p.mouse.up();
  ok("dragging a tab out makes a window too", await until(() => pages().length === 3, 12000));
  ok("the first keeps its other tab", await until(async () => (await p.locator(".tab").count()) === 1));

  // the first window may go; the others stay
  const kept = await p.evaluate(() => localStorage.getItem("tabs"));
  ok("only the first window's tabs are kept", JSON.parse(kept).tabs.length === 1, kept);
  await p.close({ runBeforeUnload: false }).catch(() => {});
  await new Promise((r) => setTimeout(r, 1500));
  ok("the others go on without the first", app.exitCode === null && (await rows(q)).join() === "b.txt,c.txt", (await rows(q).catch((e) => [String(e)])).join());
});
