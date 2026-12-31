// A tab in a window of its own, and the program started twice.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import { run } from "./lib.mjs";

let docs;
await run("windows", (h) => {
  docs = `${h}/Documents`;
  for (const f of ["a.txt", "b.txt"]) fs.writeFileSync(`${docs}/${f}`, f);
  fs.writeFileSync(`${h}/Downloads/one.bin`, "x");
  return { VYNK_ONE: "1" };
}, async (t) => {
  const { home, ok, until, open, list, names, key, press, cmd, find, rename, click } = t;
  const windows = async () => (await cmd("windows")).windows;
  const tabs = async () => (await find("role:tab")).map((e) => e.label);
  const go = (w) => cmd(`target ${w.id}`);
  await open(docs);
  await key("ctrl-t");
  await open(`${home}/Downloads`);
  const [first] = await windows();
  let b = (await find("role:tab"))[0].bounds;
  await cmd(`click ${b.x + 30} ${b.y + 15} right`);
  await press("Move to a new window");
  ok("a second window", await until(async () => (await windows()).length === 2, 12000), JSON.stringify(await windows()));
  const second = (await windows()).find((w) => w.id !== first.id);
  await go(first);
  ok("gone from the first", (await tabs()).length === 1 && (await names()).join() === "one.bin", (await tabs()).join());
  await go(second);
  ok("with the tab in it", (await list("a.txt", "b.txt")) && (await tabs()).join() === "Documents", (await names()).join());
  await t.shot("second");
  await click("a.txt");
  await key("f2");
  await rename("c.txt");
  ok("files can be changed there", await until(() => fs.existsSync(`${docs}/c.txt`)));

  // drag tabs: to another place, and out of the window
  await go(first);
  await key("ctrl-t");
  await open(docs);
  b = (await find("role:tab"))[1].bounds;
  await cmd(`drag ${b.x + 30} ${b.y + 15} to 60 22 duration=200`);
  ok("a tab is dragged before another", await until(async () => (await tabs()).join() === "Documents,Downloads"), (await tabs()).join());
  const letgo = (...a) => execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tests/letgo.ps1", String(t.app().p.pid), ...a]);
  letgo("-front");
  ok("in front", await until(async () => (await windows()).some((w) => w.id === first.id && w.visible)));
  await cmd("down 60 22");
  await cmd("move 90 60");
  await cmd("move 300 200");
  // let go above the window, which the test driver can't do: told as Windows tells it
  letgo("400", "160");
  ok("dragged out, it gets a window", await until(async () => (await windows()).length === 3, 12000), JSON.stringify(await windows()));
  await go(first);
  ok("the first keeps its other tab", await until(async () => (await tabs()).join() === "Downloads"), (await tabs()).join());
  const kept = JSON.parse(fs.readFileSync(`${home}/data/window.json`, "utf8"));
  ok("only the first window's tabs are kept", kept.tabs.length === 1 && /Downloads$/.test(kept.tabs[0].paths[0]), JSON.stringify(kept.tabs));

  // a second start hands its folder over
  const exe = process.env.VYNK_EXE ?? "target/fast/vynk-files.exe";
  const p = spawn(exe, [`${home}\\Music`], { env: { ...process.env, VYNK_HOME: home, VYNK_ONE: "1" } });
  ok("a second start ends at once", await until(() => p.exitCode === 0, 10000), String(p.exitCode));
  ok("and its folder is open in a window that is there", await until(async () => {
    for (const w of await windows()) {
      await go(w);
      if ((await tabs()).includes("Music")) return true;
    }
    return false;
  }));
  p.exitCode ?? p.kill();
  await go(first);
}, () => []);
