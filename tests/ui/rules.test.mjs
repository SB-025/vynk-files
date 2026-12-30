import fs from "node:fs";
import { run, shot } from "./lib.mjs";

run("rules", 9363, (h) => {
  for (const n of ["bill.pdf", "trip.jpg", "notes.txt", "half.pdf.crdownload"]) fs.writeFileSync(`${h}/Downloads/${n}`, n);
  fs.mkdirSync(`${h}/Documents/Bills`);
  fs.writeFileSync(`${h}/Documents/Bills/bill.pdf`, "the old one");
}, async ({ p, home, ok, until, act, names, toast, open }) => {
  const win = (s) => `${home}/${s}`.replaceAll("/", "\\");
  const has = (s) => fs.existsSync(`${home}/${s}`);
  const dialog = p.locator('[role=dialog][aria-label="Folder rules"]');
  await open(win("Downloads"));
  await p.locator(".sidebar .side", { hasText: "Folder rules" }).click();
  await dialog.getByText("New rule…").click();
  ok("the open folder is filled in", (await dialog.getByRole("textbox", { name: "Look after this folder" }).inputValue()).endsWith("Downloads"));
  await dialog.getByLabel("Name of the rule").fill("Bills");
  await dialog.getByText("Save the rule").click();
  ok("an unfinished rule is refused", await until(async () => /still empty/.test(await dialog.locator(".end .bad").innerText())), await dialog.locator(".end .bad").innerText());
  await dialog.getByLabel("Text", { exact: true }).fill("pdf");
  await dialog.getByRole("textbox", { name: "Move to" }).fill(win("Documents/Bills"));
  await shot(p, "rule");
  await dialog.getByText("Save the rule").click();
  await dialog.locator(".rule").waitFor();
  await dialog.getByText("New rule…").click();
  await dialog.getByLabel("Name of the rule").fill("Pictures");
  await dialog.getByLabel("Condition", { exact: true }).selectOption("kind");
  await dialog.getByLabel("Kind", { exact: true }).selectOption("picture");
  await dialog.getByLabel("How to sort").selectOption("{year}");
  await dialog.getByRole("textbox", { name: "Move to" }).fill(win("Pictures"));
  await dialog.getByText("Save the rule").click();
  await until(async () => (await dialog.locator(".rule").count()) === 2);
  ok("nothing happens by itself", has("Downloads/bill.pdf") && has("Downloads/trip.jpg"));
  await dialog.getByText("See what would happen").click();
  ok("shows what would happen", await until(async () => (await dialog.locator(".newname").allInnerTexts()).join("|").includes("bill (2).pdf")), (await dialog.locator(".newname").allInnerTexts()).join(" | ").replaceAll("\n", " > "));
  await shot(p, "rules");
  ok("and still nothing is done", has("Downloads/bill.pdf"));
  await dialog.getByText("Do it: 2 items").click();
  const year = new Date().getFullYear();
  ok("sorted", await until(() => has("Documents/Bills/bill (2).pdf") && has(`Pictures/${year}/trip.jpg`)), await toast());
  ok("nothing was replaced", fs.readFileSync(`${home}/Documents/Bills/bill.pdf`, "utf8") === "the old one");
  ok("the rest stays", has("Downloads/notes.txt") && has("Downloads/half.pdf.crdownload"));
  await dialog.getByText("Close", { exact: true }).click();
  await p.keyboard.press("Control+z");
  ok("undone", await until(() => has("Downloads/bill.pdf") && has("Downloads/trip.jpg")), await toast());

  // by itself
  await act.locator(".list").click({ button: "right", position: { x: 300, y: 300 } });
  await p.locator(".menu").getByText("Rules for this folder").click();
  await dialog.locator(".rule input").first().check();
  await until(async () => dialog.locator(".rule input").first().isChecked());
  await dialog.getByText("Close", { exact: true }).click();
  await new Promise((r) => setTimeout(r, 3500));
  ok("a file that was put back is left alone", has("Downloads/bill.pdf"));
  fs.writeFileSync(`${home}/Downloads/new.pdf`, "new");
  ok("a new file is sorted by itself", await until(() => has("Documents/Bills/new.pdf")));
  ok("and it is said", await until(async () => /rules sorted 1 item/.test(await toast())), await toast());
  ok("the list follows", await until(async () => !(await names()).includes("new.pdf")));
});
