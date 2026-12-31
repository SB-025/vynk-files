// The languages: chosen in the settings, with the tabs staying, and what the engine says in them too.
import fs from "node:fs";
import { run } from "./lib.mjs";
import { speaker } from "./speak.mjs";

run("language", (h) => {
  for (const n of ["a.txt", "b.txt", "c.pdf"]) fs.writeFileSync(`${h}/Documents/${n}`, n);
  fs.mkdirSync(`${h}/Documents/Trip`);
}, async (t) => {
  const { home, ok, until, key, click, has, toast, list, find, foot, open } = t;
  const { say, speak, look } = speaker(t);
  await open(`${home}/Documents`);
  await key("ctrl-t");
  await open(`${home}/Documents/Trip`);
  await key("ctrl-tab");
  await list("Trip", "a.txt", "b.txt", "c.pdf");
  await speak("de");
  ok("the tabs stay", (await find("role:tab")).length === 2);
  ok("the sidebar speaks German", await has("Papierkorb"));
  ok("numbers of things too", /4 Elemente/.test(await foot()), await foot());
  await click("a.txt");
  await key("shift-down");
  await key("delete");
  ok("a message with a number", await until(async () => /In den Papierkorb verschoben: 2 Elemente\./.test(await toast())), await toast());
  await key("ctrl-z");
  ok("what the engine says", await until(async () => /Wiederhergestellt: 2 Elemente\./.test(await toast())), await toast());
  await key("ctrl-z");
  ok("and why something didn't work", await until(async () => /Es gibt nichts rückgängig zu machen\./.test(await toast())), await toast());
  await click("a.txt", "right");
  ok("the menu", await has("Umbenennen"));
  await key("escape");
  for (const l of ["ar", "he", "fa"]) {
    await look(l);
    const box = async (n) => (await t.rows()).find((r) => r.label === n).bounds;
    await key("ctrl-2");
    ok(`${l}: pictures run from right to left`, await until(async () => (await box("Trip")).x > (await box("a.txt")).x));
    await click("Trip");
    await key("left");
    ok(`${l}: the left arrow goes left`, await until(async () => (await t.rows()).find((r) => r.label === "a.txt").selected));
    await t.shot(`${l}-tiles`);
    ok(`${l}: the sidebar is on the right`, (await find(t.label(say("Recycle Bin"))))[0].bounds.x > 900);
    await key("ctrl-1");
  }
  await speak("en");
  ok("and back", await has("Recycle Bin"));
});
