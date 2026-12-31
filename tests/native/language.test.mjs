// The languages: chosen in the settings, with the tabs staying, and what the engine says in them too.
import fs from "node:fs";
import { run } from "./lib.mjs";

const words = (l) => (l === "en" ? {} : JSON.parse(fs.readFileSync(`ui/src/languages/${l}.json`, "utf8")));
run("language", (h) => {
  for (const n of ["a.txt", "b.txt", "c.pdf"]) fs.writeFileSync(`${h}/Documents/${n}`, n);
  fs.mkdirSync(`${h}/Documents/Trip`);
}, async (t) => {
  const { home, ok, until, key, click, press, has, toast, list, find, foot, texts, open } = t;
  let now = "en";
  const say = (x) => words(now)[x] ?? x;
  const speak = async (to) => {
    await key("ctrl-,");
    await press(say("Language"));
    // a long list: it may have to be scrolled
    const names = Object.fromEntries([...fs.readFileSync("native/src/words.rs", "utf8").matchAll(/\("([\w-]+)", "([^"]+)"\)/g)].map((m) => [m[1], m[2]]));
    const menu = (await find("role:menuitem"))[0].bounds;
    for (let i = 0; i < 12 && !(await find(`role:menuitem ${t.label(names[to])}`)).length; i++) await t.cmd(`scroll ${menu.x + 40} ${menu.y + 60} 0 -250`);
    await t.cmd(`click role:menuitem ${t.label(names[to])}`);
    now = to;
    await until(() => has(say("Settings")));
    await key("escape");
    await t.gone(say("Appearance"));
  };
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
  for (const l of fs.readdirSync("ui/src/languages").filter((f) => f.endsWith(".json")).map((f) => f.slice(0, -5)).filter((l) => l !== "de" && l !== "en-US")) {
    await speak(l);
    ok(`${l}: the side`, await has(say("Recycle Bin")));
    await key("ctrl-,");
    await until(() => has(say("Appearance")));
    const all = [...(await texts("button")), ...(await texts("checkbox")), ...(await texts("status")), ...(await texts("tab"))].join(" | ").replace(/VynK Files|File Explorer/g, "");
    ok(`${l}: no English left in the settings`, !/\b(the|your|files are|Turn|Close)\b/.test(all), all.slice(0, 400));
    if (["ar", "hi", "ru", "ja"].includes(l)) await t.wait(900), await t.shot(`${l}-settings`);
    await key("escape");
    await t.shot(l);
    if (l === "ar") {
      const box = async (n) => (await t.rows()).find((r) => r.label === n).bounds;
      await key("ctrl-2");
      ok("pictures run from right to left", await until(async () => (await box("Trip")).x > (await box("a.txt")).x));
      await click("Trip");
      await key("left");
      ok("the left arrow goes left", await until(async () => (await t.rows()).find((r) => r.label === "a.txt").selected));
      await t.shot("ar-tiles");
      ok("the sidebar is on the right", (await find(t.label(say("Recycle Bin"))))[0].bounds.x > 900);
      await key("ctrl-1");
    }
  }
  await speak("en");
  ok("and back", await has("Recycle Bin"));
});
