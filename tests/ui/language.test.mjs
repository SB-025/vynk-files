// The languages: chosen in the settings, with the tabs staying, and what the engine says in them too.
import fs from "node:fs";
import { run, shot } from "./lib.mjs";

run("language", 9367, (h) => {
  for (const n of ["a.txt", "b.txt", "c.pdf"]) fs.writeFileSync(`${h}/Documents/${n}`, n);
  fs.mkdirSync(`${h}/Documents/Trip`);
}, async ({ p, home, ok, until, act, row, open, toast }) => {
  const speak = async (to) => {
    await p.keyboard.press("Control+,");
    await p.locator("[role=dialog] select").nth(1).selectOption(to);
    await until(async () => (await p.evaluate(() => document.documentElement.lang).catch(() => "")) === to);
    await act.locator(".row, .cards").first().waitFor();
    await new Promise((r) => setTimeout(r, 300));
  };
  await open(`${home}/Documents`);
  await p.keyboard.press("Control+t");
  await open(`${home}/Documents/Trip`);
  await p.locator(".tab").first().click();
  await row("a.txt").waitFor();
  await speak("de");
  ok("the tabs stay", (await p.locator(".tab").count()) === 2 && (await row("a.txt").isVisible()));
  ok("the sidebar speaks German", /Papierkorb/.test(await p.locator(".sidebar").innerText()) && /Einstellungen/.test(await p.locator(".sidebar").innerText()));
  ok("numbers of things too", /4 Elemente/.test(await act.locator("footer").innerText()), await act.locator("footer").innerText());
  await row("a.txt").click();
  await p.keyboard.press("Shift+ArrowDown");
  await p.keyboard.press("Delete");
  ok("a message with a number", await until(async () => /In den Papierkorb verschoben: 2 Elemente\./.test(await toast())), await toast());
  await p.keyboard.press("Control+z");
  ok("what the engine says", await until(async () => /Wiederhergestellt: 2 Elemente\./.test(await toast())), await toast());
  await p.keyboard.press("Control+z");
  ok("and why something didn't work", await until(async () => /Es gibt nichts rückgängig zu machen\./.test(await toast())), await toast());
  await row("a.txt").click({ button: "right" });
  ok("the menu", /Umbenennen/.test(await p.locator(".menu").innerText()));
  await p.keyboard.press("Escape");

  // nothing may be wider than its place in any language
  for (const l of ["fr", "es", "es-419", "pt", "pt-PT", "it", "ru", "hi", "zh", "zh-Hant", "ja", "ar"]) {
    await speak(l);
    const cut = await p.evaluate(() => {
      const out = [...document.querySelectorAll(".sidebar .side span, .toolbar button, .heads button, footer span")].filter((e) => e.offsetParent && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== "inline").map((e) => e.textContent);
      if (document.documentElement.scrollWidth > innerWidth) out.push("the page");
      return out.filter((x) => !/\(C:\)/.test(x));
    });
    ok(`${l} fits`, !cut.length, cut.join(" | "));
    await shot(p, `lang-${l}`);
    await p.keyboard.press("Control+,");
    await p.locator("[role=dialog]").waitFor();
    if (["ar", "hi", "ru"].includes(l)) await shot(p, `lang-${l}-settings`);
    ok(`${l} has no English left in the settings`, !/\b(the|your|files are|Turn|Close)\b/.test((await p.locator("[role=dialog]").innerText()).replace(/VynK Files|File Explorer/g, "")));
    await p.keyboard.press("Escape");
  }
  // Arabic, from right to left
  ok("the end of the path is in sight", await act.locator(".toolbar").getByText("Documents", { exact: true }).evaluate((e) => { const b = e.getBoundingClientRect(), c = e.closest(".address").getBoundingClientRect(); return b.left >= c.left - 1 && b.right <= c.right + 1; }));
  const side = await p.locator(".sidebar").boundingBox();
  const main = await p.locator("main").boundingBox();
  ok("the sidebar is on the right", side.x > main.x, `${side.x} ${main.x}`);
  await p.keyboard.press("Control+2");
  await act.locator(".slot.tile").first().waitFor();
  const box = (n) => row(n).boundingBox();
  ok("pictures run from right to left", (await box("Trip")).x > (await box("a.txt")).x && (await box("Trip")).x > main.x);
  await row("Trip").click();
  await p.keyboard.press("ArrowLeft");
  ok("the left arrow goes left", await until(async () => /sel|on/.test(await row("a.txt").getAttribute("class")) || (await row("a.txt").getAttribute("aria-selected")) === "true"));
  await shot(p, "lang-ar-tiles");
  await p.keyboard.press("Control+3");
  await new Promise((r) => setTimeout(r, 400));
  await shot(p, "lang-ar-columns");
  await p.keyboard.press("Control+1");
  await speak("en");
  ok("and back", /Recycle Bin/.test(await p.locator(".sidebar").innerText()));
});
