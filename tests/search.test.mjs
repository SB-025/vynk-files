import fs from "node:fs";
import { run } from "./lib.mjs";

run("search", (h) => {
  fs.writeFileSync(`${h}/Documents/doc-0093.txt`, "Invoice for electricity supply, March 2026. Energy used 212 kWh, total to pay 1890 rupees.");
  fs.writeFileSync(`${h}/Documents/recipe.txt`, "Mix flour, sugar and butter, then bake the cake for forty minutes.");
  fs.writeFileSync(`${h}/Documents/trip.txt`, "Flight to Goa leaves on Friday. Hotel booked near the beach for three nights.");
}, async (t) => {
  const { home, ok, until, notes, press, open, search, menu, key, has, texts, gone } = t;
  const says = async () => (await texts("status")).join(" ");
  ok("says that only names are searched", await until(async () => /Only file names/.test(await notes())), await notes());
  await t.shot("notice");
  await press("Turn on");
  ok("reads and learns", await until(async () => (await notes()) === "", 60000), await notes());
  await key("ctrl-,");
  await until(() => has("Appearance"));
  await t.cmd("scroll 500 400 0 -3000");
  ok("the settings say how many", await until(async () => /3 files can be searched/.test(await says()), 60000), await says());
  await t.reach("File history");
  const from = Date.now();
  ok("keeps versions", await until(async () => /3 versions/.test(await says()), 40000), `${await says()} ticked: ${(await t.find(t.label("File history")))[0]?.checked} ${fs.readFileSync(`${home}/data/settings.json`, "utf8")}`);
  console.log(`[search] kept them after ${Date.now() - from} ms`);
  await key("escape");
  await gone("Appearance");
  for (const [q, want] of [["electricity bill from march", "doc-0093.txt"], ["power bill", "doc-0093.txt"], ["dessert baking", "recipe.txt"], ["vacation plans", "trip.txt"]]) ok(q, (await search(q)).includes(want));
  ok("nothing for something else", !(await search("football")).some((n) => /^(doc-0093|recipe|trip)/.test(n)));
  await t.shot("search");
  await search("documents from this month");
  await press("Save as a smart folder");
  ok("smart folder", await until(async () => JSON.parse(fs.readFileSync(`${home}/data/window.json`, "utf8")).smart?.length === 4));
  await open(`${home}\\Documents`);
  fs.writeFileSync(`${home}/Documents/trip.txt`, "Cancelled.");
  ok("an earlier version comes back beside the file", await until(async () => {
    await menu("trip.txt", "Previous versions…");
    await t.wait(500);
    if (!(await has("Save a copy"))) {
      await key("escape");
      return false;
    }
    await t.shot("versions");
    await press("Save a copy");
    return until(() => fs.readdirSync(`${home}/Documents`).some((n) => n.startsWith("trip (version")));
  }, 20000));
  ok("and the file stays as it is", fs.readFileSync(`${home}/Documents/trip.txt`, "utf8") === "Cancelled.");
});
