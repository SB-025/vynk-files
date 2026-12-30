// Drives the real app with a practice home folder; the user's own files are never touched.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { chromium } from "playwright-core";

const exe = process.env.VYNK_EXE ?? path.resolve("target/fast/vynk-files.exe");

export async function run(name, port, prepare, body, args = () => []) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), `vynk-ui-${name}-`));
  const home = path.join(dir, "home");
  for (const f of ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"]) fs.mkdirSync(path.join(home, f), { recursive: true });
  // it may return more settings for the program
  const more = await prepare(home);
  let bad = 0;
  let browser;
  const ok = (what, good, more = "") => {
    console.log(`[${name}] ${good ? "ok  " : "FAIL"} ${what} ${more}`);
    if (!good) bad++;
  };
  const env = { ...process.env, ...more, VYNK_HOME: home, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--lang=en-GB --remote-debugging-port=${port}`, WEBVIEW2_USER_DATA_FOLDER: path.join(dir, "profile") };
  const app = spawn(exe, args(home), { env });
  try {
    for (let i = 0; i < 150; i++) {
      const list = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json()).catch(() => []);
      if (list.some((t) => t.title === "VynK Files")) break;
      await new Promise((r) => setTimeout(r, 100));
    }
    // attaching while the page loads can lose the first keys
    await new Promise((r) => setTimeout(r, 700));
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    const p = browser.contexts()[0].pages()[0];
    p.setDefaultTimeout(6000);
    const errors = [];
    p.on("pageerror", (e) => errors.push(String(e)));
    p.on("console", (m) => /Content Security|Refused to/.test(m.text()) && errors.push(m.text()));
    const until = async (f, ms = 8000) => {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        if (await f()) return true;
        await new Promise((r) => setTimeout(r, 40)); // also works once the app has closed
      }
      return false;
    };
    await p.waitForSelector(".browser.active :is(.cards button, .row, .empty)");
    const act = p.locator(".browser.active");
    const row = (n) => act.locator(`.row[data-name="${n}"]`);
    const names = () => act.locator(".row").evaluateAll((l) => l.map((e) => e.dataset.name));
    const toast = () => p.locator(".toast").innerText().catch(() => "");
    const foot = () => act.locator("footer").innerText().catch(() => "");
    const open = async (to) => {
      await p.keyboard.press("Control+l");
      await p.locator("input.address").fill(to);
      await p.keyboard.press("Enter");
      // the rows of the folder before stay for a moment
      const last = to.split(/[\\/]/).filter(Boolean).at(-1).toLowerCase();
      await until(async () => (await act.locator(".list").getAttribute("aria-label", { timeout: 500 }).catch(() => ""))?.toLowerCase() === `files in ${last}`);
      await until(async () => (await act.locator(".row, .empty").count()) > 0 && !/Reading/.test(await foot()));
    };
    const search = async (text) => {
      await p.locator(".sidebar .side").first().click();
      await act.locator(".cards").first().waitFor();
      await act.locator(".filter input").fill(text);
      await act.locator(".filter input").press("Enter");
      await until(async () => /found/.test(await foot()) && !/Searching/.test(await foot()), 25000);
      return names();
    };
    const menu = async (n, item) => {
      await row(n).click({ button: "right" });
      await p.locator(".menu").getByText(item).click();
    };
    const invoke = (cmd, args) => p.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a), [cmd, args]);
    await body({ p, home, ok, until, act, row, names, toast, foot, open, search, menu, invoke, app });
    ok("no page errors", !errors.length, errors.join(" | ").slice(0, 300));
    if (process.env.SHOTS) await p.screenshot({ path: path.join(process.env.SHOTS, `${name}-end.png`) }).catch(() => {});
  } catch (e) {
    ok("ran to the end", false, e.message.slice(0, 500));
  } finally {
    await browser?.close().catch(() => {});
    app.kill();
    await new Promise((r) => setTimeout(r, 500));
    try {
      fs.rmSync(dir, { recursive: true, force: true, maxRetries: 8, retryDelay: 250 });
    } catch {
      console.log(`[${name}] left behind: ${dir}`);
    }
  }
  console.log(`[${name}] ${bad ? `${bad} FAILED` : "ALL PASSED"}`);
  process.exit(bad ? 1 : 0);
}
export const shot = (p, name) => (process.env.SHOTS ? p.screenshot({ path: path.join(process.env.SHOTS, `${name}.png`) }) : null);
