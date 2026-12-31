// Two of the program on this PC, each with a practice home, send each other files.
import fs from "node:fs";
import { run } from "./lib.mjs";

run("send", (h) => {
  fs.mkdirSync(`${h}/Documents/trip`);
  fs.writeFileSync(`${h}/Documents/trip/plan.txt`, "swim");
  fs.writeFileSync(`${h}/Documents/big.bin`, Buffer.alloc(30_000_000, 7));
}, async (t) => {
  const { home, ok, until, open, menu, toast } = t;
  const q = await t.another("other");
  const other = q.home;
  fs.writeFileSync(`${other}/Downloads/big.bin`, "was here");
  const all = async (w) => (await Promise.all(["button", "status", "label"].map((r) => w.texts(r)))).flat().join(" | ");
  const start = async (w, name) => {
    await w.entry("Other PCs");
    ok(`${name}: off at first`, await until(() => w.has("Turn on")));
    await w.press("Turn on");
    await until(() => w.has("This PC is called"));
    await w.write("This PC is called", name);
    await w.press("Rename");
    await until(async () => /127\.0\.0\.1:\d+/.test(await all(w)));
    return (await all(w)).match(/127\.0\.0\.1:\d+/)[0];
  };
  await start(t, "Desk");
  const at = await start(q, "Laptop");
  await t.write("Not in the list? Type the other PC’s address", at);
  await t.key("enter");
  const code = async (w) => (await w.texts("label")).find((x) => /^\d{3} \d{3}$/.test(x)) ?? "";
  ok("both show a code", await until(async () => (await code(t)) !== "" && (await code(t)) === (await code(q)), 12000), `${await code(t)} / ${await code(q)}`);
  await t.shot("pair");
  await t.press("The codes are the same");
  await q.press("The codes are the same");
  ok("paired on both", await until(async () => (await t.has("Forget Laptop")) && (await q.has("Forget Desk")), 12000));
  await t.shot("pcs");
  await t.press("Close");
  await q.press("Close");

  const send = async (n) => {
    await menu(n, "Send to another PC…");
    await until(() => t.has("Send"));
    await t.press("Send");
    await until(() => q.has("Take it"), 12000);
  };
  await open(`${home}/Documents`);
  await send("trip");
  ok("the other is asked", /1 file.*trip/.test(await all(q)), await all(q));
  await q.shot("take");
  ok("nothing is there before the answer", fs.readdirSync(`${other}/Downloads`).join() === "big.bin");
  await q.press("Take it");
  ok("a folder arrives", await until(() => fs.existsSync(`${other}/Downloads/trip/plan.txt`)));
  ok("both hear of it", await until(async () => /Laptop has it/.test(await toast()) && /arrived in Downloads/.test(await q.toast())), `${await toast()} / ${await q.toast()}`);
  await send("big.bin");
  await q.press("Take it");
  ok("beside one of its name", await until(() => fs.existsSync(`${other}/Downloads/big (2).bin`) && fs.statSync(`${other}/Downloads/big (2).bin`).size === 30_000_000));
  ok("which is untouched", fs.readFileSync(`${other}/Downloads/big.bin`, "utf8") === "was here");
  await send("trip");
  await q.press("No");
  ok("a no is a no", (await until(async () => /said no/.test(await toast()))) && fs.readdirSync(`${other}/Downloads`).length === 3, await toast());
  ok("nothing half done stays", fs.readdirSync(`${other}/Downloads`).sort().join() === "big (2).bin,big.bin,trip", fs.readdirSync(`${other}/Downloads`).join());
});
