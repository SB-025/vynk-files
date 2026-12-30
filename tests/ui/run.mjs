// All suites side by side: npm run test:ui
import { spawn } from "node:child_process";
import fs from "node:fs";
const suites = fs.readdirSync(new URL(".", import.meta.url)).filter((f) => f.endsWith(".test.mjs"));
const codes = await Promise.all(suites.map((f) => new Promise((r) => spawn(process.execPath, [`tests/ui/${f}`], { stdio: "inherit" }).on("exit", r))));
process.exit(codes.some(Boolean) ? 1 : 0);
