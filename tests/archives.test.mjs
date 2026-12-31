import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { run } from "./lib.mjs";

const rar = "C:\\Program Files\\WinRAR\\Rar.exe";
run("archives", (h) => {
  const d = `${h}/Documents`;
  fs.mkdirSync(`${d}/trip/notes`, { recursive: true });
  fs.writeFileSync(`${d}/trip/notes/plan.txt`, "the plan is to swim");
  fs.writeFileSync(`${d}/trip/list.txt`, "towel");
  const tar = (...a) => execFileSync("C:\\Windows\\System32\\tar.exe", a, { cwd: d });
  tar("-a", "-c", "-f", "inner.zip", "trip/list.txt");
  tar("-a", "-c", "-f", "trip.zip", "trip", "inner.zip");
  tar("-a", "-c", "-f", "trip.7z", "trip");
  if (fs.existsSync(rar)) execFileSync(rar, ["a", "-r", "-idq", "-hpswim", "secret.rar", "trip"], { cwd: d });
  fs.rmSync(`${d}/trip`, { recursive: true });
  fs.rmSync(`${d}/inner.zip`);
}, async (t) => {
  const { home, ok, until, key, click, press, list, toast, open, menu, has, texts, find, fill, type, notes } = t;
  const docs = `${home}\\Documents`;
  await open(docs);
  await click("trip.zip", "count=2");
  ok("a zip opens like a folder", await list("trip", "inner.zip"));
  await click("trip", "count=2");
  ok("and its folders too", await list("notes", "list.txt"));
  await t.shot("archive");
  await click("list.txt");
  await key("space");
  ok("preview in it", await until(async () => (await texts("document")).join() === "towel"));
  await key("escape");
  await key("delete");
  ok("a file in it is deleted", await list("notes"), await toast());
  await key("ctrl-z");
  ok("and is there again", await list("notes", "list.txt"), await toast());
  await key("ctrl-f");
  await fill("plan");
  await key("enter");
  ok("search in it", await list("plan.txt"));
  await key("alt-left");
  await list("notes", "list.txt");

  await key("ctrl-\\");
  await until(async () => (await find("role:listbox")).length === 2);
  t.side = 1;
  await open(`${home}\\Desktop`);
  t.side = 0;
  await menu("notes", "Copy to Desktop");
  ok("copies out of it", await until(() => {
    try {
      return fs.readFileSync(`${home}/Desktop/notes/plan.txt`, "utf8") === "the plan is to swim";
    } catch {
      return false; // not there yet, or still being written
    }
  }), await toast());
  await key("ctrl-\\");
  t.side = null;
  await until(async () => (await find("role:listbox")).length === 1);

  await open(`${docs}\\trip.zip`);
  await click("inner.zip", "count=2");
  ok("a zip in a zip", await list("trip"));
  await open(`${docs}\\trip.7z`);
  ok("7z", await list("trip"));
  await press("Unpack all");
  ok("unpacks it all", (await list("notes", "list.txt")) && fs.readFileSync(`${docs}/trip/list.txt`, "utf8") === "towel", await toast());

  if (fs.existsSync(rar)) {
    await open(docs);
    await click("secret.rar", "count=2");
    await until(() => has("Password for secret.rar"));
    await type("walk");
    await key("enter");
    await t.wait(700);
    await t.shot("password");
    ok("a wrong password doesn't open it", await has("Password for secret.rar"));
    await key("ctrl-a");
    await type("swim");
    await key("enter");
    ok("the right password opens a rar", await list("trip"));
  }
  fs.writeFileSync(`${docs}/broken.zip`, "nonsense");
  await key("ctrl-l");
  await type(`${docs}\\broken.zip`);
  await key("enter");
  ok("says when it is broken", await until(async () => /damaged/.test([await notes(), ...(await texts("alert")), ...(await texts("label")), ...(await texts("status"))].join(" "))), (await texts("status")).join());
});
