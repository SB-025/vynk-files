import fs from "node:fs";
import { execFileSync } from "node:child_process";
import { run, shot } from "./lib.mjs";

/** As a person would, with the X. */
const closeWindow = (app) => execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tests/ui/close.ps1", String(app.pid)]);

run("tools", 9353, (h) => {
  fs.mkdirSync(`${h}/Downloads/Pics/deep`, { recursive: true });
  fs.writeFileSync(`${h}/Downloads/Pics/deep/a.bin`, Buffer.alloc(5 << 20, 1));
  fs.writeFileSync(`${h}/Downloads/Pics/b.txt`, "hello");
  fs.writeFileSync(`${h}/Documents/copy of a.bin`, Buffer.alloc(5 << 20, 1));
  fs.writeFileSync(`${h}/Documents/large.txt`, "");
  fs.truncateSync(`${h}/Documents/large.txt`, 10 * 2 ** 30);
}, async ({ p, home, ok, until, row, names, toast, open, menu, act, app }) => {
  const d = `${home}\\Downloads`;
  const hero = () => p.locator(".hero").innerText();
  const [back, first] = [await p.evaluate(() => getComputedStyle(document.documentElement).backgroundColor), await hero()];
  ok("starts black", back === "rgb(0, 0, 0)", back);
  await p.waitForTimeout(1200);
  await shot(p, "home");
  ok("has its own font", await p.evaluate(() => document.fonts.check('600 20px "Outfit Variable"', "Find") && [...document.fonts].some((f) => f.status === "loaded")));
  ok("the words change", await until(async () => (await hero()) !== first));
  ok("letters move", await p.evaluate(() => document.querySelector(".hero b").getAnimations({ subtree: true }).length > 0));
  await open(d);
  await menu("Pics", "Add to favourites");
  ok("favourite", (await p.locator(".smart .side").first().innerText()) === "Pics");
  await p.locator(".smart .side").first().click();
  ok("opens it", await until(async () => (await names()).join() === "deep,b.txt"));
  await open(d);
  await menu("Pics", "Make a zip file");
  ok("zip", (await until(() => fs.existsSync(`${d}\\Pics.zip`))) && (await until(async () => /Made/.test(await toast()))));
  await until(async () => (await row("Pics.zip").count()) === 1);
  await menu("Pics.zip", "Unpack here");
  ok("unpack beside the original", await until(() => fs.existsSync(`${d}\\Pics (2)\\deep\\a.bin`) && fs.readFileSync(`${d}\\Pics (2)\\b.txt`, "utf8") === "hello"));
  await until(async () => /Unpacked/.test(await toast()));
  await p.waitForTimeout(300);
  await p.locator(".toast .undo").click();
  ok("undo it", await until(() => !fs.existsSync(`${d}\\Pics (2)`)));

  await act.locator(".list").click({ button: "right", position: { x: 300, y: 400 } });
  await p.locator(".menu").getByText("What takes up space here").click();
  ok("disk space", await until(async () => /Pics/.test(await p.locator(".usage").first().innerText().catch(() => ""))));
  await p.locator(".usage").first().click();
  ok("looks inside", await until(async () => /deep/.test(await p.locator(".usage").first().innerText().catch(() => ""))));
  await shot(p, "space");
  await p.getByRole("tab", { name: "File types" }).click();
  const kindRows = () => p.locator(".usage.kind").allInnerTexts().catch(() => []);
  ok("file types of this folder only", await until(async () => (await kindRows()).length === 2 && /App and game data/.test((await kindRows())[0])), (await kindRows()).join(" / "));
  await p.locator(".usage.kind").first().click();
  ok("opens a type", /\.bin/.test(await p.locator(".inside").innerText()) && /a\.bin/.test(await p.locator(".inside .large").first().innerText()));
  await p.locator(".dialog").getByRole("button", { name: "Up", exact: true }).click();
  ok("goes up in file types", await until(async () => (await kindRows()).some((t) => /Zip files/.test(t))));
  await p.getByRole("button", { name: "Close", exact: true }).click();

  await p.getByText("Duplicate files", { exact: true }).click();
  ok("finds the duplicate", await until(async () => (await p.locator(".twins label").count()) === 2), await p.locator(".twins").innerText().catch(() => ""));
  const boxes = p.locator(".twins input");
  await boxes.nth(0).click();
  await boxes.nth(1).click();
  ok("one always stays", /has to stay/.test(await toast()) && (await p.locator(".twins input:checked").count()) === 1);
  await shot(p, "duplicates");
  await p.locator(".dialog .go").click();
  const left = () => [`${home}/Documents/copy of a.bin`, `${d}/Pics/deep/a.bin`].filter((f) => fs.existsSync(f)).length;
  ok("the other goes", await until(async () => left() === 1 && (await p.locator(".twins").count()) === 0));
  await p.locator(".toast .undo").click();
  ok("and comes back with undo", await until(() => left() === 2));
  await p.getByRole("button", { name: "Close", exact: true }).click();

  await p.locator(".side.foot").click();
  await p.locator("select").selectOption("dark");
  // the colours themselves, not just the setting
  const colours = () => p.evaluate(() => [getComputedStyle(document.documentElement).backgroundColor, getComputedStyle(document.documentElement).color].map((c) => c.match(/[\d.]+/g).slice(0, 3).reduce((a, b) => a + Number(b), 0)));
  const [darkBack, darkText] = await colours();
  await p.locator("select").selectOption("light");
  const [lightBack, lightText] = await colours();
  ok("dark and light", darkBack < 150 && darkText > 600 && lightBack > 600 && lightText < 200, [darkBack, darkText, lightBack, lightText].join());
  await p.waitForTimeout(300);
  await shot(p, "light");
  await p.locator("select").selectOption("dark");
  await p.getByLabel("Animated text").uncheck();
  ok("text can stand still", await p.evaluate(() => getComputedStyle(document.querySelector(".dialog h1 .letters span span")).animationName) === "none");
  await p.getByLabel("Animated text").check();
  await p.waitForTimeout(900);
  await shot(p, "settings");
  await p.getByRole("button", { name: "Close", exact: true }).click();
  await shot(p, "dark");

  await open(`${home}\\Documents`);
  await menu("large.txt", "Make a zip file");
  await p.locator(".work progress").waitFor();
  closeWindow(app);
  ok("asks before it closes on a running job", await until(async () => (await p.locator("[role=alertdialog]").count()) === 1));
  await shot(p, "closing");
  await p.getByText("Keep working").click();
  await p.locator(".work .link").click();
  ok("cancel leaves nothing behind", (await until(async () => /Cancelled/.test(await toast()))) && !fs.existsSync(`${home}/Documents/large.zip`));
  await p.waitForTimeout(300);
  closeWindow(app);
  ok("closes when idle", await until(() => app.exitCode !== null));
});
