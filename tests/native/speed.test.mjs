// How long the whole C: drive takes. Only sizes and names are read.
import { run } from "./lib.mjs";

run("speed", () => {}, async (t) => {
  const { ok, until, entry, texts, press, has, cmd } = t;
  await until(() => has("Windows (C:)"));
  const from = Date.now();
  await entry("Disk space");
  const rows = async () => (await texts("button")).filter((x) => /, [\d.,]+ (GB|MB)$/.test(x));
  ok("adds up the whole drive", await until(async () => (await rows()).length > 3, 60000), `${Date.now() - from} ms`);
  console.log(`[speed] the whole drive took ${Date.now() - from} ms`);
  const worst = async () => {
    let w = 0;
    for (let i = 0; i < 20; i++) {
      const at = performance.now();
      await cmd("find role:tab");
      w = Math.max(w, performance.now() - at);
    }
    return w;
  };
  const ms = Math.min(await worst(), await worst(), await worst());
  ok("stays responsive", ms < 150, `${ms.toFixed(0)} ms`);
  const a = Date.now();
  await press("File types");
  ok("file types of the whole drive", await until(() => has("Documents") && has("Videos"), 20000), `${Date.now() - a} ms`);
  await t.shot("types");
  await press("Map");
  await t.wait(1500);
  await t.shot("map");
});
