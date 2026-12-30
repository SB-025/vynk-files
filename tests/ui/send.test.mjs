// Two of the program on this PC, each with a practice home, send each other files.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";
import { run, shot } from "./lib.mjs";

const PORT = 9366;
run("send", 9365, (h) => {
  fs.mkdirSync(`${h}/Documents/trip`);
  fs.writeFileSync(`${h}/Documents/trip/plan.txt`, "swim");
  fs.writeFileSync(`${h}/Documents/big.bin`, Buffer.alloc(30_000_000, 7));
}, async ({ p, home, ok, until, act, row, open, menu, toast }) => {
  const other = path.join(path.dirname(home), "other");
  for (const f of ["Desktop", "Documents", "Downloads"]) fs.mkdirSync(path.join(other, f), { recursive: true });
  fs.writeFileSync(path.join(other, "Downloads", "big.bin"), "was here");
  const exe = process.env.VYNK_EXE ?? path.resolve("target/fast/vynk-files.exe");
  const app = spawn(exe, [], { env: { ...process.env, VYNK_HOME: other, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--lang=en-GB --remote-debugging-port=${PORT}`, WEBVIEW2_USER_DATA_FOLDER: path.join(path.dirname(home), "profile2") } });
  let browser;
  try {
    await until(() => fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json()).then((l) => l.some((t) => t.title === "VynK Files"), () => false), 15000);
    await new Promise((r) => setTimeout(r, 700));
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${PORT}`);
    const q = browser.contexts()[0].pages()[0];
    q.setDefaultTimeout(6000);
    const dialog = (w) => w.locator('[role=dialog][aria-label="Send to another PC"]');
    const start = async (w, name) => {
      await w.locator(".sidebar .side", { hasText: "Other PCs" }).click();
      await dialog(w).waitFor();
      ok(`${name}: off at first`, await dialog(w).getByText("Turn on", { exact: true }).isVisible());
      await dialog(w).getByText("Turn on", { exact: true }).click();
      await dialog(w).getByLabel("This PC is called").fill(name);
      await dialog(w).getByLabel("This PC is called").press("Tab");
      await until(async () => (await w.evaluate(() => window.__TAURI_INTERNALS__.invoke("nearby"))).name === name);
      await until(async () => /127\.0\.0\.1:\d+/.test(await dialog(w).innerText()));
      return (await dialog(w).innerText()).match(/127\.0\.0\.1:\d+/)[0];
    };
    await start(p, "Desk");
    const at = await start(q, "Laptop");
    await dialog(p).getByLabel("Not in the list?").fill(at);
    await dialog(p).locator("form button").click();
    const code = (w) => w.locator("[role=alertdialog] .code").innerText().catch(() => "");
    ok("both show a code", await until(async () => /^\d{3} \d{3}$/.test(await code(p)) && (await code(p)) === (await code(q))), `${await code(p)} / ${await code(q)}`);
    await shot(p, "pair");
    await p.getByText("The codes are the same").click();
    await q.getByText("The codes are the same").click();
    ok("paired on both", await until(async () => /Laptop/.test(await dialog(p).innerText()) && /Desk/.test(await dialog(q).innerText())));
    await shot(p, "pcs");
    await dialog(p).getByText("Close", { exact: true }).click();
    await dialog(q).getByText("Close", { exact: true }).click();

    const send = async (n) => {
      await menu(n, "Send to another PC");
      await dialog(p).getByRole("button", { name: "Send", exact: true }).click();
      await q.locator("[role=alertdialog]").waitFor();
    };
    await open(`${home}/Documents`);
    await send("trip");
    ok("the other is asked", /Desk is sending/.test(await q.locator("[role=alertdialog] h1").getAttribute("aria-label")) && /1 file.*trip/.test(await q.locator("[role=alertdialog]").innerText()));
    await shot(q, "take");
    ok("nothing is there before the answer", fs.readdirSync(`${other}/Downloads`).join() === "big.bin");
    await q.getByText("Take it").click();
    ok("a folder arrives", await until(() => fs.existsSync(`${other}/Downloads/trip/plan.txt`)));
    ok("both hear of it", await until(async () => /Laptop has it/.test(await toast()) && /arrived in Downloads/.test(await q.locator(".toast").innerText().catch(() => ""))), await toast());
    await send("big.bin");
    await q.getByText("Take it").click();
    ok("beside one of its name", await until(() => fs.existsSync(`${other}/Downloads/big (2).bin`) && fs.statSync(`${other}/Downloads/big (2).bin`).size === 30_000_000));
    ok("which is untouched", fs.readFileSync(`${other}/Downloads/big.bin`, "utf8") === "was here");
    await send("trip");
    await q.locator("[role=alertdialog]").getByText("No", { exact: true }).click();
    ok("a no is a no", await until(async () => /said no/.test(await toast())) && fs.readdirSync(`${other}/Downloads`).length === 3, await toast());
    ok("nothing half done stays", fs.readdirSync(`${other}/Downloads`).sort().join() === "big (2).bin,big.bin,trip", fs.readdirSync(`${other}/Downloads`).join());
  } finally {
    await browser?.close().catch(() => {});
    app.kill();
    await new Promise((r) => setTimeout(r, 600));
  }
});
