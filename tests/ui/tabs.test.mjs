import fs from "node:fs";
import { run, shot } from "./lib.mjs";

run("tabs", 9357, (h) => {
  const put = (p, text, at) => {
    fs.writeFileSync(`${h}/${p}`, text);
    fs.utimesSync(`${h}/${p}`, at, at);
  };
  fs.mkdirSync(`${h}/Documents/work`);
  put("Documents/same.txt", "1", 1700000000);
  put("Desktop/same.txt", "1", 1700000000);
  put("Documents/plan.txt", "new", 1700009000);
  put("Desktop/plan.txt", "old", 1700000000);
  put("Documents/mine.txt", "mine", 1700000000);
  put("Documents/work/film.mp4", Buffer.alloc(3 << 20), 1700000000);
  put("Documents/work/song.mp3", Buffer.alloc(2 << 20), 1700000000);
  put("Pictures/a.png", Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"), 1700000000);
}, async ({ p, home, ok, until, act, row, names, toast, open, menu, invoke }) => {
  const list = async (...n) => until(async () => (await names()).join() === n.join());
  const tabs = () => p.locator('.tab > span').allInnerTexts();
  await open(`${home}/Documents`);

  // tags
  await menu("mine.txt", "Rename"); // closes with Escape
  await p.keyboard.press("Escape");
  await row("mine.txt").click({ button: "right" });
  await p.locator('.menu [aria-label="Tag: Blue"]').click();
  ok("a tag shows", await until(async () => (await row("mine.txt").locator(".t-blue").count()) === 1));
  await row("mine.txt").click();
  await p.keyboard.press("F2");
  await p.locator("input.rename").fill("ours.txt");
  await p.keyboard.press("Enter");
  ok("and stays after a rename", await until(async () => (await row("ours.txt").locator(".t-blue").count()) === 1));
  await p.locator('.sidebar [aria-label="Everything tagged blue"]').click();
  ok("lists what has a tag", await list("ours.txt"));
  await p.keyboard.press("Alt+ArrowLeft");
  await list("work", "ours.txt", "plan.txt", "same.txt");

  // a copy beside it, and pasted text
  await row("plan.txt").click();
  await p.keyboard.press("Control+d");
  ok("makes a copy", await until(async () => (await names()).includes("plan - Copy.txt")), await toast());
  await p.keyboard.press("Control+z");
  await list("work", "ours.txt", "plan.txt", "same.txt");

  // details
  await act.locator(".toolbar").getByLabel("Details", { exact: true }).click();
  await row("work").click();
  await act.getByText("Add it up").click();
  ok("adds up a folder", await until(async () => /5\.0 MB in 2 files/.test(await act.locator(".details").innerText())));
  await row("plan.txt").click();
  ok("tells about a file", await until(async () => /Kind[\s\S]*Text/i.test(await act.locator(".details").innerText())), (await act.locator(".details").innerText()).replace(/\n/g, " "));
  await act.locator(".toolbar").getByLabel("Details", { exact: true }).click();

  // compare
  await p.keyboard.press("Control+Backslash");
  await until(async () => (await p.locator(".browser:visible").count()) === 2);
  await open(`${home}/Desktop`);
  await p.keyboard.press("F6");
  await p.keyboard.press("Shift+F2");
  ok("compares two folders", await until(async () => /2 only here, 1 newer here\./.test(await act.locator(".deeper").first().innerText().catch(() => ""))), await act.locator(".deeper").first().innerText().catch(() => ""));
  await shot(p, "compare");
  await act.getByText("Select what Desktop lacks").click();
  ok("selects the difference", await until(async () => (await act.locator(".row.sel").count()) === 3));
  await p.keyboard.press("Shift+F2");
  await p.keyboard.press("Control+Backslash");
  await until(async () => (await p.locator(".browser:visible").count()) === 1);

  // the map
  await open(`${home}/Documents`);
  await act.locator(".list").click({ button: "right", position: { x: 300, y: 400 } });
  await p.locator(".menu").getByText("What takes up space").click();
  await p.getByRole("tab", { name: "Map" }).click();
  const block = (n) => p.locator(".block", { hasText: n });
  ok("draws a map", await until(async () => (await block("film.mp4").count()) === 1));
  const area = async (n) => block(n).last().boundingBox().then((b) => (b.width + 2) * (b.height + 2));
  const share = (await area("film.mp4")) / (await area("song.mp3"));
  ok("in the right sizes", Math.abs(share - 1.5) < 0.05, share.toFixed(2));
  await shot(p, "map");
  await p.keyboard.press("Escape");

  // tabs
  await p.keyboard.press("Control+t");
  await open(`${home}/Pictures`);
  await p.keyboard.press("Control+t");
  await open(`${home}/Music`);
  await p.keyboard.press("Control+w");
  ok("closes a tab", await until(async () => (await tabs()).join() === "Documents,Pictures"), (await tabs()).join());
  await p.keyboard.press("Control+Shift+t");
  ok("opens it again", await until(async () => (await tabs()).join() === "Documents,Pictures,Music"));
  await p.locator(".tab", { hasText: "Music" }).click({ button: "right" });
  await p.locator(".menu").getByText("Pin", { exact: true }).click();
  ok("pins it first", await until(async () => (await tabs()).join() === "Music,Documents,Pictures"));
  // a window that only loads again keeps its tabs anyway: a restart has forgotten them
  await p.evaluate(() => sessionStorage.clear());
  await p.reload();
  await p.waitForSelector(".tab");
  ok("all come back after a restart", await until(async () => (await tabs()).join() === "Music,Documents,Pictures") && (await p.locator(".tab.pinned").count()) === 1);
  await p.locator(".tab", { hasText: "Pictures" }).click();
  ok("with their files", await list("a.png"));
});
