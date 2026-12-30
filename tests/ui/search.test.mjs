import fs from "node:fs";
import { run, shot } from "./lib.mjs";

run("search", 9352, (h) => {
  fs.writeFileSync(`${h}/Documents/doc-0093.txt`, "Invoice for electricity supply, March 2026. Energy used 212 kWh, total to pay 1890 rupees.");
  fs.writeFileSync(`${h}/Documents/recipe.txt`, "Mix flour, sugar and butter, then bake the cake for forty minutes.");
  fs.writeFileSync(`${h}/Documents/trip.txt`, "Flight to Goa leaves on Friday. Hotel booked near the beach for three nights.");
}, async ({ p, home, ok, until, act, row, open, search, menu, invoke }) => {
  ok("says that only names are searched", await until(async () => (await act.locator(".notice .go").count()) === 1));
  await act.locator(".notice .go").click();
  ok("reads and learns", await until(async () => { const l = await invoke("library"); return l.files === 3 && !l.doing && !l.problem; }, 60000), JSON.stringify(await invoke("library")));
  for (const [q, want] of [["electricity bill from march", "doc-0093.txt"], ["power bill", "doc-0093.txt"], ["dessert baking", "recipe.txt"], ["vacation plans", "trip.txt"]]) ok(q, (await search(q)).includes(want));
  ok("nothing for something else", !(await search("football")).some((n) => /^(doc-0093|recipe|trip)/.test(n)));
  await shot(p, "search");
  await search("documents from this month");
  await p.getByText("Save as a smart folder").click();
  ok("smart folder", (await p.locator(".smart").count()) === 4);
  await p.locator(".side.foot").click();
  await p.locator("input[type=checkbox]").nth(1).click();
  await until(async () => (await invoke("library")).versions === 3, 15000);
  await p.getByRole("button", { name: "Close", exact: true }).click();
  await open(`${home}\\Documents`);
  fs.writeFileSync(`${home}/Documents/trip.txt`, "Cancelled.");
  await until(async () => (await invoke("library")).versions === 4, 15000);
  await menu("trip.txt", "Previous versions");
  await p.getByText("Save a copy").click();
  ok("an earlier version comes back beside the file", (await until(() => fs.readdirSync(`${home}/Documents`).some((n) => n.startsWith("trip (version")))) && fs.readFileSync(`${home}/Documents/trip.txt`, "utf8") === "Cancelled.");
});
