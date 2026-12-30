// A server and a phone. The server is rclone's own, on this PC (VYNK_RCLONE says where rclone is); a folder plays the phone.
import { spawn } from "node:child_process";
import fs from "node:fs";
import { run, shot } from "./lib.mjs";

const rclone = process.env.VYNK_RCLONE;
let docs, srv, server;
await run("far", 9360, (home) => {
  docs = `${home}/Documents`;
  srv = `${home}/server`;
  fs.mkdirSync(`${srv}/files`, { recursive: true });
  fs.writeFileSync(`${srv}/files/hello.txt`, "hello from the server");
  fs.writeFileSync(`${docs}/mine.txt`, "mine");
  fs.mkdirSync(`${home}/pc/My phone/Storage/DCIM`, { recursive: true });
  fs.writeFileSync(`${home}/pc/My phone/Storage/DCIM/IMG_1.txt`, "photo");
  fs.writeFileSync(`${home}/plain.conf`, "");
  if (rclone) server = spawn(rclone, ["--config", `${home}/plain.conf`, "serve", "sftp", srv, "--addr", "127.0.0.1:22931", "--user", "u", "--pass", "p", "--dir-cache-time", "0s"], { stdio: "ignore" });
  return { VYNK_PHONES: `${home}/pc`.replaceAll("/", "\\") };
}, async ({ p, ok, until, act, row, names, toast, open }) => {
  try {
    const list = (...want) => until(async () => (await names()).sort().join() === want.sort().join(), 12000);
    const side = (name) => p.locator(".sidebar .side", { hasText: name }).first();
    const copyMine = async () => {
      await open(docs);
      await row("mine.txt").click();
      await p.keyboard.press("Control+c");
      await p.waitForTimeout(300);
    };
    const remove = async (name) => {
      await row(name).click();
      await p.keyboard.press("Delete");
      await p.locator('[role="alertdialog"]').getByText("Delete for good").click();
    };
    ok("the phone is in the sidebar", await until(async () => (await side("My phone").count()) === 1));
    await copyMine();
    await side("My phone").click();
    ok("its storage", await list("Storage"), await toast());
    await row("Storage").dblclick();
    await row("DCIM").dblclick();
    ok("its files", await list("IMG_1.txt"), await toast());
    await p.keyboard.press("Control+v");
    ok("copies onto it", await list("IMG_1.txt", "mine.txt"), await toast());
    await row("IMG_1.txt").click();
    await p.keyboard.press("Control+c");
    await until(async () => (await p.locator(".works").count()) === 0);
    await p.waitForTimeout(700);
    await open(docs);
    await p.keyboard.press("Control+v");
    ok("copies off it", await until(() => fs.existsSync(`${docs}/IMG_1.txt`)), await toast());
    await side("My phone").click();
    await row("Storage").dblclick();
    await row("DCIM").dblclick();
    await list("IMG_1.txt", "mine.txt");
    await remove("mine.txt");
    ok("deletes after asking", await list("IMG_1.txt"), await toast());
    await shot(p, "phone");

    if (!rclone) return console.log("[far] server part skipped: VYNK_RCLONE isn't set");
    await side("Add…").click();
    const box = p.locator(".dialog");
    await box.getByLabel("Address").fill("127.0.0.1");
    await box.getByLabel("Port").fill("22931");
    await box.getByLabel("Name to show").fill("Practice");
    await box.getByLabel("User name").fill("u");
    await box.getByLabel("Password", { exact: true }).fill("wrong");
    await box.locator(".go").click();
    ok("shows who the server is", await until(async () => /SHA256/.test(await box.locator(".identity").innerText().catch(() => "")), 15000), await box.innerText());
    await shot(p, "connect");
    await box.locator(".go").click();
    ok("a wrong password is told", await until(async () => /name or the password/.test(await box.locator(".end").innerText().catch(() => "")), 20000), await box.locator(".end").innerText().catch(() => ""));
    await box.getByLabel("Password", { exact: true }).fill("p");
    await box.locator(".go").click();
    await until(async () => (await box.locator(".identity").count()) === 1, 15000);
    await box.locator(".go").click();
    ok("connects and opens it", await list("files"), await toast());
    await row("files").dblclick();
    ok("a folder on it", await list("hello.txt"), await toast());
    await row("hello.txt").click();
    await p.keyboard.press("Space");
    ok("previews", await until(async () => /hello from the server/.test(await p.locator(".sheet pre").innerText().catch(() => ""))), await toast());
    await p.keyboard.press("Escape");
    await copyMine();
    await side("Practice").click();
    await row("files").dblclick();
    await list("hello.txt");
    await p.keyboard.press("Control+v");
    ok("uploads", await list("hello.txt", "mine.txt") && fs.readFileSync(`${srv}/files/mine.txt`, "utf8") === "mine", await toast());
    await row("mine.txt").click();
    await p.keyboard.press("F2");
    await p.locator("input.rename").fill("yours.txt");
    await p.keyboard.press("Enter");
    ok("renames", await list("hello.txt", "yours.txt"), await toast());
    await shot(p, "server");
    await remove("yours.txt");
    ok("deletes after asking", await list("hello.txt") && !fs.existsSync(`${srv}/files/yours.txt`), await toast());
    await act.locator(".filter input").fill("zzz");
    ok("filters", await until(async () => (await names()).length === 0));
    await act.locator(".filter input").press("Escape");
    await p.locator('[aria-label="Remove the connection Practice"]').click({ force: true });
    await p.locator('[role="alertdialog"]').locator("button.bad").click();
    ok("forgets the connection", await until(async () => (await side("Practice").count()) === 0) && fs.existsSync(`${srv}/files/hello.txt`), await toast());
  } finally {
    server?.kill();
  }
});
