// Drives the real new window with a practice home folder; the user's own files and mouse are never touched.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";

const exe = process.env.VYNK_EXE ?? path.resolve("target/fast/vynk-native.exe");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const quote = (s) => `"${s.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"`;

/** What a test can do with one running program. */
function tools(app, name, home) {
  const t = { side: null, home };
  /** Sends one command. A thing to press may take a moment to show up. */
  const cmd = async (line, ms = 6000) => {
    for (const end = Date.now() + ms; ; ) {
      const r = await app.send(line);
      if (r.ok) return r;
      if (Date.now() > end || /is gone/.test(r.error ?? "")) throw new Error(`${line}: ${r.error ?? JSON.stringify(r)}`);
      await wait(60);
    }
  };
  const until = async (f, ms = 8000) => {
    for (const end = Date.now() + ms; Date.now() < end; await wait(40)) if (await f()) return true;
    return false;
  };
  const find = async (what) => (await cmd(`find ${what}`)).elements.filter((e) => e.visible);
  const label = (n) => `label:${quote(n)}`;
  /** Which of two panes the helpers below look at: 0 is on the left. */
  const mine = (e) => t.side === null || (e.bounds.x > 650) === (t.side === 1);
  const rows = async () => (await find("role:listboxoption")).filter(mine).sort((a, b) => a.bounds.y - b.bounds.y || a.bounds.x - b.bounds.x);
  const names = async () => (await rows()).map((e) => e.label);
  const row = async (n) => {
    let r;
    await until(async () => (r = (await rows()).find((e) => e.label === n)));
    if (!r) throw new Error(`no row ${n} among ${(await names()).join()}`);
    return `${r.bounds.x + Math.min(60, r.bounds.width / 2)} ${r.bounds.y + r.bounds.height / 2}`;
  };
  /** Presses what has this name; what lies on top, if there are several. */
  const press = async (n, more = "") => {
    let e;
    await until(async () => (e = (await find(label(n))).at(-1)));
    if (!e) return cmd(`click ${label(n)} ${more}`, 1);
    return cmd(`click ${e.bounds.x + e.bounds.width / 2} ${e.bounds.y + e.bounds.height / 2} ${more}`);
  };
  /** Scrolls an open screen until something is in the middle of it, and presses it. */
  const reach = async (n) => {
    const it = async () => (await cmd(`find ${label(n)}`)).elements.at(-1);
    for (let i = 0; i < 25; i++) {
      const e = await it();
      if (e?.visible && e.bounds.y > 120 && e.bounds.y + e.bounds.height < 640) return press(n);
      await cmd(`scroll 500 400 0 ${e && e.bounds.y < 380 ? 120 : -120}`);
    }
    throw new Error(`could not scroll to ${n}`);
  };
  const click = async (n, more = "") => cmd(`click ${await row(n)} ${more}`);
  const key = (k) => cmd(`key ${k}`);
  const type = (text) => cmd(`type ${quote(text)}`);
  const list = (...n) => until(async () => (await names()).join() === n.join());
  const texts = async (role) => (await find(`role:${role}`)).filter(mine).map((e) => e.label);
  const foot = async () => (await texts("status")).at(-1) ?? "";
  const notes = async () => (await texts("note")).join(" ");
  const toast = async () => (await find("role:alert")).map((e) => e.label).join();
  const at = async () => (await find("role:listbox")).filter(mine).map((e) => e.label)[0] ?? "";
  const open = async (to) => {
    await key("ctrl-l");
    await type(to);
    await key("enter");
    const last = to.split(/[\\/]/).filter(Boolean).at(-1).toLowerCase();
    if (!(await until(async () => (await at()).toLowerCase() === `files in ${last}` && !/Reading/.test(await foot())))) throw new Error(`could not open ${to}: at ${await at()}`);
  };
  /** Chooses all of a text box and types over it. */
  const fill = async (text) => {
    await key("ctrl-a");
    await type(text);
  };
  const rename = async (to) => {
    await until(async () => (await find(label("New name"))).length > 0);
    await fill(to);
    await key("enter");
  };
  const search = async (text) => {
    await key("alt-home");
    await until(async () => !(await at()));
    await key("ctrl-f");
    await fill(text);
    await key("enter");
    await until(async () => /found/.test(await foot()) && !/Searching/.test(await foot()), 25000);
    return names();
  };
  const menu = async (n, item) => {
    await click(n, "right");
    await press(item);
  };
  const has = async (n) => (await find(label(n))).length;
  const gone = (n) => until(async () => !(await has(n)));
  const value = async (n) => (await find(label(n)))[0]?.value;
  /** Chooses in a list that opens. */
  const choose = async (n, option) => {
    await press(n);
    await cmd(`click role:menuitem ${label(option)}`);
  };
  /** Types into a box, over what is there. */
  const write = async (n, text) => {
    await press(n);
    await fill(text);
  };
  /** Presses something at the side, which may have to be scrolled there. */
  const entry = async (n, more = "") => {
    for (const by of [0, 3000, -250, -250, -250, -250]) {
      if (by) await cmd(`scroll 100 500 0 ${by}`);
      const e = (await find(label(n))).find((e) => e.bounds.x < 220 && e.bounds.y > 40 && e.bounds.y + e.bounds.height < 755);
      if (e) return cmd(`click ${e.bounds.x + 40} ${e.bounds.y + e.bounds.height / 2} ${more}`);
    }
    throw new Error(`nothing at the side is called ${n}`);
  };
  /** Presses the empty place of the list with the right button. */
  const bare = async (item) => {
    await cmd("click 600 650 right");
    await press(item);
  };
  const shot = (n) => (process.env.SHOTS ? cmd(`screenshot ${quote(path.join(process.env.SHOTS, `new-${name}-${n}.png`))}`) : null);
  return Object.assign(t, { reach, until, cmd, find, rows, names, row, press, click, key, type, list, texts, foot, notes, toast, at, open, fill, rename, search, menu, shot, wait, label, has, gone, value, choose, write, entry, bare, app: () => app });
}

function begin(home, more, args) {
  const app = {};
  const start = async (extra = args(home)) => {
    const p = spawn(exe, ["--lang=en", ...extra], { env: { ...process.env, ...more, VYNK_HOME: home, GPUI_KIT_DRIVER: "stdin", GPUI_KIT_DRIVER_SIZE: "1180x760" } });
    const waiting = [];
    const errors = [];
    readline.createInterface({ input: p.stdout }).on("line", (l) => l.startsWith("{") && waiting.shift()?.(JSON.parse(l)));
    p.stderr.on("data", (d) => errors.push(String(d)));
    p.on("exit", () => waiting.splice(0).forEach((f) => f({ ok: false, error: `the program is gone: ${errors.join("").slice(-600)}` })));
    Object.assign(app, { p, errors, send: (line) => new Promise((r) => (waiting.push(r), p.exitCode === null ? p.stdin.write(`${line}\n`) : waiting.pop()({ ok: false, error: "the program is gone" }))) });
  };
  const stop = async () => {
    if (app.p.exitCode !== null) return;
    const gone = new Promise((r) => app.p.on("exit", r));
    app.p.kill();
    await gone;
  };
  return { app, start, stop };
}

export async function run(name, prepare, body, args = () => []) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), `vynk-new-${name}-`));
  const makeHome = (n) => {
    const home = path.join(dir, n);
    for (const f of ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"]) fs.mkdirSync(path.join(home, f), { recursive: true });
    return home;
  };
  const home = makeHome("home");
  const more = await prepare(home);
  let bad = 0;
  const ok = (what, good, more = "") => {
    console.log(`[${name}] ${good ? "ok  " : "FAIL"} ${what} ${good ? "" : more}`);
    if (!good) bad++;
  };
  const { app, start, stop } = begin(home, more, args);
  const t = tools(app, name, home);
  const others = [];
  /** The program once more, with a home of its own. */
  const another = async (n) => {
    const h = makeHome(n);
    const o = begin(h, more, () => []);
    others.push(o);
    await o.start();
    const u = tools(o.app, `${name}-${n}`, h);
    await u.cmd("find role:button", 15000);
    return u;
  };
  const { cmd, shot } = t;
  try {
    await start();
    await cmd("find role:button", 15000);
    await body(Object.assign(t, { ok, start, stop, another }));
    await shot("end");
    ok("no complaints", !/panicked|error/i.test(app.errors.join("")), app.errors.join("").slice(0, 400));
  } catch (e) {
    await shot("broken")?.catch(() => {});
    ok("ran to the end", false, `${e.message.slice(0, 700)} ${app?.errors.join("").slice(-400) ?? ""}`);
  } finally {
    if (app.p) await stop();
    for (const o of others) await o.stop();
    await wait(300);
    try {
      fs.rmSync(dir, { recursive: true, force: true, maxRetries: 8, retryDelay: 250 });
    } catch {
      console.log(`[${name}] left behind: ${dir}`);
    }
  }
  console.log(`[${name}] ${bad ? `${bad} FAILED` : "ALL PASSED"}`);
  process.exit(bad ? 1 : 0);
}
