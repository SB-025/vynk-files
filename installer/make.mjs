// Builds the program for people and puts it into one setup file: npm run installer
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const version = fs.readFileSync("Cargo.toml", "utf8").match(/^version = "(.+)"/m)[1];
const nsis = [process.env.MAKENSIS, `${process.env.LOCALAPPDATA}\\tauri\\NSIS-3.13\\makensis.exe`, "C:\\Program Files (x86)\\NSIS\\makensis.exe"].find((p) => p && fs.existsSync(p));
if (!nsis) throw new Error("NSIS is needed: https://nsis.sourceforge.io, or give its makensis.exe in MAKENSIS");
const vs = execFileSync(`${process.env["ProgramFiles(x86)"]}\\Microsoft Visual Studio\\Installer\\vswhere.exe`, ["-latest", "-products", "*", "-find", "VC\\Redist\\MSVC\\*\\x64\\Microsoft.VC*.CRT\\msvcp140_1.dll"], { encoding: "utf8" });
const crt = path.dirname(vs.trim().split(/\r?\n/).at(-1));
// the last step takes much memory, so not too much at once
execFileSync("cargo", ["build", "--release", "-p", "vynk-files", "-j", process.env.CARGO_BUILD_JOBS ?? "2"], { stdio: "inherit" });
const exe = path.resolve("target/release/vynk-files.exe");
if (fs.readFileSync(exe).includes("GPUI_KIT_DRIVER")) throw new Error("the part for tests is in it");
fs.mkdirSync("target/installer", { recursive: true });
const out = path.resolve(`target/installer/VynK Files_${version}_x64-setup.exe`);
execFileSync(nsis, ["/V2", "/WX", `/DVERSION=${version}`, `/DEXE=${exe}`, `/DCRT=${crt}`, `/DOUT=${out}`, "installer\\setup.nsi"], { stdio: "inherit" });
console.log(`${out}: ${(fs.statSync(out).size / 1e6).toFixed(1)} MB`);
