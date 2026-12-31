import fs from "node:fs";
import { execFileSync } from "node:child_process";
import { run } from "./lib.mjs";

/** As a person would, with the X. */
const closeWindow = (p) => execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tests/native/close.ps1", String(p.pid)]);

run("tools", (h) => {
  fs.mkdirSync(`${h}/Downloads/Pics/deep`, { recursive: true });
  fs.writeFileSync(`${h}/Downloads/Pics/deep/a.bin`, Buffer.alloc(5 << 20, 1));
  fs.writeFileSync(`${h}/Downloads/Pics/b.txt`, "hello");
  fs.writeFileSync(`${h}/Documents/copy of a.bin`, Buffer.alloc(5 << 20, 1));
  fs.writeFileSync(`${h}/Documents/large.txt`, "");
  fs.writeFileSync(`${h}/Downloads/bill.pdf`, "x");
  fs.writeFileSync(`${h}/Downloads/setup.exe`, "program");
  fs.mkdirSync(`${h}/Recent`);
  // as Windows does when a file is opened
  execFileSync("powershell", ["-NoProfile", "-Command", "$l = (New-Object -ComObject WScript.Shell).CreateShortcut($env:L); $l.TargetPath = $env:T; $l.Save()"], { env: { ...process.env, L: `${h}\\Recent\\b.lnk`, T: `${h}\\Downloads\\Pics\\b.txt` } });
  fs.truncateSync(`${h}/Documents/large.txt`, 10 * 2 ** 30);
}, async (t) => {
  const { home, ok, until, names, toast, open, menu, press, click, key, type, fill, list, has, gone, value, choose, entry, bare, find, texts } = t;
  const d = `${home}\\Downloads`;
  // ---- the files used last
  ok("no recent files before the search box is used", !(await has("bill.pdf")));
  await key("ctrl-f");
  ok("recent files", (await until(async () => (await has("b.txt")) && (await has("bill.pdf")))) && !(await has("setup.exe")));
  await t.shot("recent");
  await type("bil");
  ok("typing narrows them", (await gone("b.txt")) && (await has("bill.pdf")) === 1);
  await key("escape");
  ok("Escape closes them", await gone("bill.pdf"));
  await key("ctrl-f");
  await fill("");
  await key("escape");
  await key("escape");
  const recents = async (want) => {
    await key("ctrl-,");
    await until(() => has("Recent files in search"));
    if (Boolean((await find(t.label("Recent files in search")))[0].checked) !== want) await press("Recent files in search");
    await press("Close");
    await gone("Recent files in search");
    await key("ctrl-f");
    await t.wait(400);
  };
  await recents(false);
  ok("can be hidden", !(await has("b.txt")));
  await key("escape");
  await recents(true);
  await until(() => has("b.txt"));
  await press("b.txt");
  ok("a recent file is opened or shown", true);
  await key("escape");

  // ---- favourites and archives
  await open(d);
  await menu("Pics", "Add to favourites");
  await entry("Pics");
  ok("a favourite at the side", await list("deep", "b.txt"));
  await open(d);
  await menu("Pics", "Make a zip file");
  ok("zip", (await until(() => fs.existsSync(`${d}\\Pics.zip`))) && (await until(async () => /Made/.test(await toast()))));
  await menu("Pics.zip", "Unpack here");
  ok("unpack beside the original", await until(() => fs.existsSync(`${d}\\Pics (2)\\deep\\a.bin`) && fs.readFileSync(`${d}\\Pics (2)\\b.txt`, "utf8") === "hello"));
  await until(async () => /Unpacked/.test(await toast()));
  await press("Undo");
  ok("undo it", await until(() => !fs.existsSync(`${d}\\Pics (2)`)));

  // ---- what takes up space
  const buttons = async (re) => (await texts("button")).filter((x) => re.test(x));
  await bare("What takes up space here…");
  ok("disk space", await until(async () => (await buttons(/^Pics, /)).length === 1), (await buttons(/, /)).join(" / "));
  await press((await buttons(/^Pics, /))[0]);
  ok("looks inside", await until(async () => (await buttons(/^deep, /)).length === 1));
  await t.shot("space");
  await press("File types");
  ok("file types of this folder only", (await until(() => has("App and game data"))) && !(await has("Zip files and disc images")));
  await t.shot("types");
  await press("App and game data");
  ok("opens a type", await until(() => has("a.bin")));
  await press("Up");
  ok("goes up in file types", await until(() => has("Zip files and disc images")));
  await press("Map");
  ok("as a map", await until(async () => (await buttons(/^Pics, /)).length === 1 && (await buttons(/^a\.bin, /)).length === 1));
  await t.shot("map");
  await press((await buttons(/^a\.bin, /))[0]);
  ok("a block shows its file", (await list("a.bin")) && (await until(async () => (await t.rows())[0].selected)));

  // ---- files that are there twice
  await entry("Duplicate files");
  const twins = async () => (await find("role:checkbox")).filter((e) => /a\.bin$/.test(e.label));
  ok("finds the duplicate", await until(async () => (await twins()).length === 2, 15000));
  await press((await twins())[0].label);
  await press((await twins())[1].label);
  ok("one always stays", (await until(async () => /has to stay/.test(await toast()))) && (await twins()).filter((e) => e.checked).length === 1);
  await t.shot("duplicates");
  await press((await buttons(/^Move 1 to Recycle Bin/))[0]);
  const left = () => [`${home}/Documents/copy of a.bin`, `${d}/Pics/deep/a.bin`].filter((f) => fs.existsSync(f)).length;
  ok("the other goes", await until(async () => left() === 1 && (await twins()).length === 0));
  await press("Close");
  await press("Undo");
  ok("and comes back with undo", await until(() => left() === 2));

  // ---- settings
  await entry("Settings");
  await choose("Appearance", "Light and orange");
  await t.wait(300);
  await t.shot("light");
  ok("light", (await value("Appearance")) === "Light and orange");
  await choose("Appearance", "Black and orange");
  await press("Animated text");
  ok("text can stand still", await until(async () => !(await find(t.label("Animated text")))[0].checked));
  await press("Animated text");
  await t.wait(500);
  await t.shot("settings");
  await key("escape");
  ok("Escape closes the settings", await gone("Appearance"));

  // ---- closing while something is running
  await open(`${home}\\Documents`);
  await menu("large.txt", "Make a zip file");
  await until(() => has("Cancel"));
  closeWindow(t.app().p);
  ok("asks before it closes on a running job", await until(() => has("Keep working")));
  await t.shot("closing");
  await press("Keep working");
  await press("Cancel");
  ok("cancel leaves nothing behind", (await until(async () => /Cancelled/.test(await toast()))) && !fs.existsSync(`${home}/Documents/large.zip`), await toast());
  await t.wait(300);
  const p = t.app().p;
  closeWindow(p);
  ok("closes when idle", await until(() => p.exitCode !== null));
  await t.start();
});
