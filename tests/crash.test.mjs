// The program is ended in the middle of a copy, and goes on with it at the next start.
import fs from "node:fs";
import { run } from "./lib.mjs";

const SMALL = 1500;
await run("crash", (h) => {
  fs.mkdirSync(`${h}/Documents/From/many`, { recursive: true });
  fs.mkdirSync(`${h}/Documents/To`);
  for (let i = 0; i < SMALL; i++) fs.writeFileSync(`${h}/Documents/From/many/${i}.txt`, `file ${i}\n`.repeat(200));
  const part = Buffer.alloc(16 << 20, 7);
  const f = fs.openSync(`${h}/Documents/From/many/big.bin`, "w");
  for (let i = 0; i < 45; i++) fs.writeSync(f, part);
  fs.closeSync(f);
}, async (t) => {
  const { home, ok, until, open, key, menu, press, has, gone, toast, names, find } = t;
  const [from, to] = [`${home}\\Documents\\From`, `${home}\\Documents\\To`];
  const all = () => (fs.existsSync(`${to}/many`) ? fs.readdirSync(`${to}/many`) : []);
  const notes = () => (fs.existsSync(`${home}/data/copies`) ? fs.readdirSync(`${home}/data/copies`) : []);
  const same = () => fs.readdirSync(`${from}/many`).every((f) => fs.existsSync(`${to}/many/${f}`) && fs.readFileSync(`${from}/many/${f}`).equals(fs.readFileSync(`${to}/many/${f}`)));
  /** Begins the copy and ends the program in the middle of it. */
  const cut = async () => {
    if ((await find("role:listbox")).length === 2) {
      await key("ctrl-\\"); // one pane again
      await until(async () => (await find("role:listbox")).length === 1);
    }
    await open(from);
    await key("ctrl-\\");
    await until(async () => (await find("role:listbox")).length === 2);
    t.side = 1;
    await open(to);
    await key("f6");
    t.side = 0;
    await menu("many", "Copy to To");
    await press("Pause");
    await until(() => has("Continue"));
    await t.wait(300);
    const then = all();
    await t.stop();
    t.side = null;
    await t.start();
    await t.cmd("find role:button", 15000);
    return then;
  };
  const then = await cut();
  ok("it was in the middle", then.length > 0 && !then.includes("big.bin"), `${then.length}`);
  ok("a half file never has its name", then.some((n) => /^~vynk-.*\.part$/.test(n)), then.filter((n) => !/^\d+\.txt$/.test(n)).join());
  ok("offers to go on", (await until(() => has("Leave it as it is"))) && notes().length === 1, notes().join());
  await t.shot("offer");
  await open(`${to}\\many`);
  ok("half files aren't shown", !(await names()).some((n) => n.startsWith("~vynk")));
  await press("Continue");
  ok("goes on to the end", await until(async () => /Copied 1 item/.test(await toast()), 60000), await toast());
  ok("all files are there and the same", all().length === SMALL + 1 && same(), `${all().length}`);
  ok("nothing is left of it", notes().length === 0 && !(await has("Leave it as it is")), notes().join());
  await press("Undo");
  ok("and it can be undone", await until(() => !fs.existsSync(`${to}/many`)), await toast());

  const before = await cut();
  await press("Leave it as it is");
  ok("or leaves it", (await gone("Leave it as it is")) && (await until(() => notes().length === 0 && !all().some((n) => n.startsWith("~vynk")))), all().filter((n) => n.startsWith("~")).join());
  ok("what was copied stays", all().length > 0 && all().length <= before.length);

  await key("ctrl-,");
  await until(() => has("Check copies"));
  ok("copies are checked unless that is turned off", (await find(t.label("Check copies")))[0].checked);
  await t.shot("settings");
});
