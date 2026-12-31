// A server and a phone. The server is rclone's own, on this PC (VYNK_RCLONE says where rclone is); a folder plays the phone.
import { spawn } from "node:child_process";
import fs from "node:fs";
import { run } from "./lib.mjs";

const rclone = process.env.VYNK_RCLONE;
let docs, srv, server;
await run("far", (home) => {
  docs = `${home}\\Documents`;
  srv = `${home}/server`;
  fs.mkdirSync(`${srv}/files`, { recursive: true });
  fs.writeFileSync(`${srv}/files/hello.txt`, "hello from the server");
  fs.writeFileSync(`${docs}/mine.txt`, "mine");
  fs.mkdirSync(`${home}/pc/My phone/Storage/DCIM`, { recursive: true });
  fs.writeFileSync(`${home}/pc/My phone/Storage/DCIM/IMG_1.txt`, "photo");
  fs.writeFileSync(`${home}/plain.conf`, "");
  if (rclone) server = spawn(rclone, ["--config", `${home}/plain.conf`, "serve", "sftp", srv, "--addr", "127.0.0.1:22932", "--user", "u", "--pass", "p", "--dir-cache-time", "0s"], { stdio: "ignore" });
  return { VYNK_PHONES: `${home}\\pc` };
}, async (t) => {
  const { ok, until, key, click, press, names, toast, open, entry, has, write, texts, rename, fill } = t;
  try {
    const list = (...want) => until(async () => (await names()).sort().join() === want.sort().join(), 12000);
    const copyMine = async () => {
      await open(docs);
      await click("mine.txt");
      await key("ctrl-c");
      await t.wait(400);
    };
    const remove = async (name) => {
      await click(name);
      await key("delete");
      await press("Delete for good");
    };
    const says = async () => (await texts("status")).join(" ");
    ok("the phone is at the side", await until(() => has("My phone")));
    await copyMine();
    await entry("My phone");
    ok("its storage", await list("Storage"), await toast());
    await click("Storage", "count=2");
    await list("DCIM");
    await click("DCIM", "count=2");
    ok("its files", await list("IMG_1.txt"), await toast());
    await key("ctrl-v");
    ok("copies onto it", await list("IMG_1.txt", "mine.txt"), await toast());
    await click("IMG_1.txt");
    await key("ctrl-c");
    await t.wait(1200);
    await open(docs);
    await key("ctrl-v");
    ok("copies off it", await until(() => fs.existsSync(`${docs}/IMG_1.txt`)), await toast());
    await entry("My phone");
    await list("Storage");
    await click("Storage", "count=2");
    await list("DCIM");
    await click("DCIM", "count=2");
    await list("IMG_1.txt", "mine.txt");
    await remove("mine.txt");
    ok("deletes after asking", await list("IMG_1.txt"), await toast());
    await t.shot("phone");

    if (!rclone) return console.log("[far] server part skipped: VYNK_RCLONE isn't set");
    await entry("Add…");
    await write("Address", "127.0.0.1");
    await write("Port", "22932");
    await write("Name to show", "Practice");
    await write("User name", "u");
    await write("Password", "wrong");
    await press("Connect");
    ok("shows who the server is", await until(async () => /SHA256/.test(await says()), 15000), await says());
    await t.shot("connect");
    await press("Yes, connect");
    ok("a wrong password is told", await until(async () => /name or the password/.test(await says()), 20000), await says());
    await write("Password", "p");
    await press("Connect");
    await until(() => has("Yes, connect"), 15000);
    await press("Yes, connect");
    ok("connects and opens it", await list("files"), await toast());
    await click("files", "count=2");
    ok("a folder on it", await list("hello.txt"), await toast());
    await click("hello.txt");
    await key("space");
    ok("previews", await until(async () => /hello from the server/.test((await texts("document")).join())), await toast());
    await key("escape");
    await copyMine();
    await entry("Practice");
    await list("files");
    await click("files", "count=2");
    await list("hello.txt");
    await key("ctrl-v");
    ok("uploads", (await list("hello.txt", "mine.txt")) && fs.readFileSync(`${srv}/files/mine.txt`, "utf8") === "mine", await toast());
    await click("mine.txt");
    await key("f2");
    await rename("yours.txt");
    ok("renames", await list("hello.txt", "yours.txt"), await toast());
    await t.shot("server");
    await remove("yours.txt");
    ok("deletes after asking", (await list("hello.txt")) && !fs.existsSync(`${srv}/files/yours.txt`), await toast());
    await key("ctrl-f");
    await fill("zzz");
    ok("filters", await until(async () => (await names()).length === 0));
    await key("escape");
    await press("Remove the connection Practice");
    await press("Remove");
    ok("forgets the connection", (await until(async () => !(await has("Practice")))) && fs.existsSync(`${srv}/files/hello.txt`), await toast());
  } finally {
    server?.kill();
  }
});
