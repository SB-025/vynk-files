import fs from "node:fs";
import { run, shot } from "./lib.mjs";

run("names", 9355, (h) => {
  fs.mkdirSync(`${h}/Pictures/Goa`);
  for (let i = 1; i <= 3; i++) fs.writeFileSync(`${h}/Pictures/Goa/IMG_${i}.jpg`, `picture ${i}`);
  fs.writeFileSync(`${h}/Documents/electricity bill.txt`, "x");
}, async ({ p, home, ok, until, act, row, names, toast, open }) => {
  const box = p.locator(".home .filter input");
  const hits = async () => (await p.locator(".hit span").allInnerTexts()).map((t) => t.split("\n")[0].trim());
  await box.click();
  ok("finds while typing", await until(async () => (await box.fill(""), await box.fill("electr"), await p.waitForTimeout(150), (await hits()).join() === "electricity bill.txt"), 15000));
  await shot(p, "typing");
  fs.writeFileSync(`${home}/Documents/brand new thing.txt`, "x");
  const t = Date.now();
  ok("knows a new file at once", await until(async () => (await box.fill("brand"), await p.waitForTimeout(40), await box.fill("brand new"), await p.waitForTimeout(60), (await hits()).join() === "brand new thing.txt")), `${Date.now() - t} ms`);
  await box.fill("goa");
  await until(async () => (await hits()).join() === "Goa");
  await p.locator(".hit button").first().click();
  ok("opens a folder it found", await until(async () => (await names()).join() === "IMG_1.jpg,IMG_2.jpg,IMG_3.jpg"));

  await act.locator(".list").focus();
  await p.keyboard.press("Control+a");
  await p.waitForTimeout(150);
  await p.keyboard.press("F2");
  await p.getByLabel("Find").fill("img_");
  await p.getByLabel("Replace with").fill("Photo ");
  const news = () => p.locator(".newname span:last-child").allInnerTexts();
  ok("shows the new names first", await until(async () => (await news()).join() === "Photo 1.jpg,Photo 2.jpg,Photo 3.jpg"));
  await p.getByLabel("Replace with").fill("a?b");
  ok("says what can't be", await until(async () => /can't contain/.test((await news())[0])) && (await p.locator(".dialog .go").isDisabled()));
  await p.getByText("One name with numbers").click();
  await p.getByLabel("Name", { exact: true }).fill("Goa trip");
  await until(async () => (await news()).join() === "Goa trip 1.jpg,Goa trip 2.jpg,Goa trip 3.jpg");
  await shot(p, "rename");
  await p.locator(".dialog .go").click();
  ok("renames them all", await until(async () => (await names()).join() === "Goa trip 1.jpg,Goa trip 2.jpg,Goa trip 3.jpg") && fs.readFileSync(`${home}/Pictures/Goa/Goa trip 2.jpg`, "utf8") === "picture 2", await toast());
  await p.keyboard.press("Control+z");
  ok("one undo for all", await until(async () => (await names()).join() === "IMG_1.jpg,IMG_2.jpg,IMG_3.jpg"));
  await p.keyboard.press("Control+y");
  ok("redo", await until(async () => (await names()).join() === "Goa trip 1.jpg,Goa trip 2.jpg,Goa trip 3.jpg"), await toast());
  await p.keyboard.press("Control+z");
  await until(async () => (await names())[0] === "IMG_1.jpg");
  await p.keyboard.press("Control+Shift+z");
  ok("redo with Ctrl+Shift+Z", await until(async () => (await names())[0] === "Goa trip 1.jpg"));
  await p.keyboard.press("Control+y");
  ok("nothing more to redo", await until(async () => /nothing to redo/.test(await toast())));
});
