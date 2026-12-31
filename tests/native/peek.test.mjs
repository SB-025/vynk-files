import fs from "node:fs";
import { run } from "./lib.mjs";

/** A PDF with empty pages. */
const pdf = (n) => {
  const parts = ["<</Type/Catalog/Pages 2 0 R>>", `<</Type/Pages/Kids[${Array.from({ length: n }, (_, i) => `${i + 3} 0 R`).join(" ")}]/Count ${n}>>`, ...Array(n).fill("<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]>>")];
  let out = "%PDF-1.4\n";
  const at = parts.map((p, i) => {
    const a = out.length;
    out += `${i + 1} 0 obj\n${p}\nendobj\n`;
    return a;
  });
  const table = out.length;
  return `${out}xref\n0 ${parts.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<</Size ${parts.length + 1}/Root 1 0 R>>\nstartxref\n${table}\n%%EOF\n`;
};

await run("peek", (h) => {
  fs.writeFileSync(`${h}/Documents/a.txt`, "first line\n\tsecond line\n");
  fs.writeFileSync(`${h}/Documents/b.txt`, "");
  fs.writeFileSync(`${h}/Documents/c.pdf`, pdf(3));
  fs.copyFileSync("C:/Windows/Media/Alarm01.wav", `${h}/Documents/d.wav`);
  fs.copyFileSync("src-tauri/icons/icon.png", `${h}/Documents/e.png`);
  fs.writeFileSync(`${h}/Documents/f.bin`, Buffer.from([0, 1, 2, 0, 255]));
  fs.mkdirSync(`${h}/Documents/sub/deep`, { recursive: true });
  fs.writeFileSync(`${h}/Documents/sub/big.txt`, "x".repeat(5000));
  fs.writeFileSync(`${h}/Documents/sub/deep/last.txt`, "x".repeat(1000));
}, async (t) => {
  const { home, ok, until, key, list, open, click, press, find, label, texts, at, names } = t;
  const text = async (role, re) => until(async () => (await texts(role)).some((x) => re.test(x)));
  const dialog = async (n) => until(async () => (await find("role:dialog")).some((e) => e.label === `Preview of ${n}`));
  await open(`${home}\\Documents`);
  await click("a.txt");
  await key("space");
  ok("shows a text", (await dialog("a.txt")) && (await text("document", /first line\n {4}second line/)));
  await t.shot("text");
  await key("down");
  ok("goes on with the arrow keys", (await dialog("b.txt")) && (await until(async () => !(await texts("document")).length)));
  await key("down");
  await dialog("c.pdf");
  await t.wait(700);
  await t.shot("pdf");
  await key("down");
  ok("plays sound", await text("timer", /0:0[1-9] \/ 0:0[1-9]/), (await texts("timer")).join());
  await press("Pause");
  ok("and pauses it", await until(async () => (await find(label("Play"))).length === 1));
  await t.shot("sound");
  await key("down");
  await dialog("e.png");
  await t.wait(500);
  await t.shot("picture");
  await key("down");
  await dialog("f.bin");
  await key("escape");
  ok("closes", await until(async () => !(await find("role:dialog")).length));
  fs.renameSync(`${home}/Documents/d.wav`, `${home}/Documents/d2.wav`);
  ok("a played file is free again", fs.existsSync(`${home}/Documents/d2.wav`));

  await key("alt-p");
  await click("sub");
  await press("Add it up");
  ok("details add up a folder", await text("label", /5\.9 KB in 2 files/), (await texts("label")).join(" | "));
  await click("e.png");
  ok("details know a picture's size", await text("label", /\d+ .+ \d+/), (await texts("label")).join(" | "));
  await t.shot("details");
  await key("alt-p");

  await key("ctrl-3");
  await click("sub");
  ok("a chosen folder stands in the next column", await until(async () => (await find(label("big.txt"))).length === 1));
  await t.shot("columns");
  await key("right");
  ok("right goes into it", await until(async () => (await at()) === "Files in sub"), await at());
  ok("with its files", await list("deep", "big.txt"), (await names()).join());
  await press("a.txt");
  ok("a file in an earlier column goes back there", (await until(async () => (await at()) === "Files in Documents")) && (await until(async () => (await t.rows()).some((r) => r.label === "a.txt" && r.selected))));
  await key("left");
  ok("left goes up", await until(async () => (await at()) === "Files in home"), await at());
});
