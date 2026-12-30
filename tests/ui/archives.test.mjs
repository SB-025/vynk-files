import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { run, shot } from "./lib.mjs";

const rar = "C:\\Program Files\\WinRAR\\Rar.exe";
run("archives", 9356, (h) => {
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
}, async ({ p, home, ok, until, act, row, names, toast, open, menu, invoke }) => {
  const docs = `${home}/Documents`;
  const list = async (...n) => until(async () => (await names()).join() === n.join());
  await open(docs);
  await row("trip.zip").dblclick();
  ok("a zip opens like a folder", await list("trip", "inner.zip"));
  await row("trip").dblclick();
  ok("and its folders too", await list("notes", "list.txt"));
  await shot(p, "archive");
  await row("list.txt").click();
  await p.keyboard.press("Space");
  ok("preview in it", await until(async () => (await p.locator(".sheet pre").innerText().catch(() => "")) === "towel"));
  await p.keyboard.press("Escape");
  await p.keyboard.press("Delete");
  ok("a file in it is deleted", await list("notes"), await toast());
  await p.keyboard.press("Control+z");
  ok("and is there again", await list("notes", "list.txt"), await toast());
  await act.locator(".filter input").fill("plan");
  await act.locator(".filter input").press("Enter");
  ok("search in it", await list("plan.txt"));
  await p.keyboard.press("Alt+ArrowLeft");
  await list("notes", "list.txt");

  await p.keyboard.press("Control+Backslash");
  await until(async () => (await p.locator(".browser:visible").count()) === 2);
  await open(`${home}/Desktop`);
  await p.locator(".browser:visible").first().locator('.row[data-name="notes"]').click();
  await menu("notes", "Copy to Desktop");
  ok("copies out of it", await until(() => {
    try {
      return fs.readFileSync(`${home}/Desktop/notes/plan.txt`, "utf8") === "the plan is to swim";
    } catch {
      return false; // not there yet, or still being written
    }
  }), await toast());
  await p.keyboard.press("Control+Backslash");
  await until(async () => (await p.locator(".browser:visible").count()) === 1);

  await open(`${docs}/trip.zip`);
  await row("inner.zip").dblclick();
  ok("a zip in a zip", await list("trip"));
  await open(`${docs}/trip.7z`);
  ok("7z", await list("trip"));
  await act.getByText("Unpack all").click();
  ok("unpacks it all", await list("notes", "list.txt") && fs.readFileSync(`${docs}/trip/list.txt`, "utf8") === "towel", await toast());

  if (fs.existsSync(rar)) {
    await open(docs);
    await row("secret.rar").dblclick();
    const box = p.locator('.dialog input[type="password"]');
    await box.fill("walk");
    await box.press("Enter");
    ok("a wrong password", await until(async () => /right password/.test(await p.locator(".dialog .bad").innerText().catch(() => ""))));
    await shot(p, "password");
    await box.fill("swim");
    await box.press("Enter");
    ok("the right password opens a rar", await list("trip"));
  }
  fs.writeFileSync(`${docs}/broken.zip`, "nonsense");
  await open(`${docs}/broken.zip`);
  ok("says when it is broken", await until(async () => /damaged/.test(await act.locator(".empty").innerText().catch(() => ""))));
});
