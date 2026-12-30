// How long the whole C: drive takes. Only sizes and names are read.
import { run, shot } from "./lib.mjs";

run("speed", 9354, () => {}, async ({ p, ok, until }) => {
  const t = Date.now();
  await p.getByText("Disk space", { exact: true }).click();
  ok("adds up the whole drive", await until(async () => (await p.locator(".usage").count()) > 3, 60000), `${Date.now() - t} ms, ${await p.locator(".trail b").innerText().catch(() => "?")}`);
  // the other tests run at the same time: a stall that is the app's own shows every time
  const worst = () => p.evaluate(async () => {
    const out = [];
    for (let i = 0; i < 60; i++) {
      const at = performance.now();
      await new Promise(requestAnimationFrame);
      out.push(performance.now() - at);
    }
    return Math.max(...out);
  });
  const steps = Math.min(await worst(), await worst(), await worst());
  ok("stays responsive", steps < 100, `${steps.toFixed(0)} ms`);
  await shot(p, "drive");
  const a = Date.now();
  await p.getByRole("tab", { name: "File types" }).click();
  ok("file types of the whole drive", await until(async () => (await p.locator(".usage.kind").count()) > 5), `${Date.now() - a} ms`);
  await p.locator(".usage.kind").first().click();
  await shot(p, "types");
});
