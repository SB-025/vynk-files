// Speaking the languages: choosing one in the settings, and looking whether the window speaks it.
import fs from "node:fs";

const words = (l) => (l === "en" ? {} : JSON.parse(fs.readFileSync(`app/languages/${l}.json`, "utf8")));
/** The languages the parts of the test share: `language` looks at German and at those from right to left. */
export const others = fs.readdirSync("app/languages").filter((f) => f.endsWith(".json")).map((f) => f.slice(0, -5)).filter((l) => !["de", "en-US", "ar", "he", "fa"].includes(l));

export function speaker(t) {
  const { ok, until, key, press, has, find, texts, foot } = t;
  let now = "en";
  const say = (x) => words(now)[x] ?? x;
  const speak = async (to) => {
    await key("ctrl-,");
    await press(say("Language"));
    // a long list: it may have to be scrolled
    const names = Object.fromEntries([...fs.readFileSync("app/src/words.rs", "utf8").matchAll(/\("([\w-]+)", "([^"]+)"\)/g)].map((m) => [m[1], m[2]]));
    const item = async () => (await find(`role:menuitem ${t.label(names[to])}`))[0];
    const menu = (await find("role:menuitem"))[0].bounds;
    // until all of it can be seen: at the edge only a part may be, or the list is at its end
    for (let i = 0, last; i < 30; i++) {
      const e = await item();
      if (e && (e.bounds.y + e.bounds.height < 700 || e.bounds.y === last)) break;
      last = e?.bounds.y;
      await t.cmd(`scroll ${menu.x + 40} ${menu.y + 60} 0 -120`);
      await t.wait(60);
    }
    await t.cmd(`click role:menuitem ${t.label(names[to])}`);
    now = to;
    await until(() => has(say("Settings")));
    await key("escape");
    await t.gone(say("Appearance"));
  };
  /** The whole window and the settings in one language. */
  const look = async (l) => {
    await speak(l);
    ok(`${l}: the side`, await has(say("Recycle Bin")));
    // a number of things is a whole number, however the language writes its decimals
    ok(`${l}: whole numbers`, /\p{Nd}/u.test(await foot()) && !/\p{Nd}\P{Nd}?\p{Nd}/u.test(await foot()), await foot());
    await key("ctrl-,");
    await until(() => has(say("Appearance")));
    const all = [...(await texts("button")), ...(await texts("checkbox")), ...(await texts("status")), ...(await texts("tab"))].join(" | ").replace(/VynK Files|File Explorer/g, "");
    ok(`${l}: no English left in the settings`, !/\b(the|your|files are|Turn|Close)\b/.test(all), all.slice(0, 400));
    if (process.env.SHOTS) await t.wait(900), await t.shot(`${l}-settings`);
    await key("escape");
    await t.shot(l);
  };
  return { say, speak, look };
}
