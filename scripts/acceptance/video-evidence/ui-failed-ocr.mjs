import { root, baseURL, chromium } from "./environment.mjs";
import assert from "node:assert/strict";
const b = await chromium.launch();
const p = await b.newPage({ viewport: { width: 1440, height: 1100 } });
await p.goto(baseURL + "/");
await p
  .getByText(/text recognition with .* failed: .*unavailable/)
  .first()
  .waitFor({ timeout: 60000 });
await p.locator("#ocr-text-query").fill("country");
const [r] = await Promise.all([
  p.waitForResponse((r) => r.url().includes("/api/search?"), { timeout: 180000 }),
  p.getByRole("button", { name: "Search", exact: true }).click(),
]);
assert.equal(r.status(), 200);
const scenes = (await r.json()).results.filter((x) => x.image.media_kind === "video_scene");
assert.equal(scenes.length, 2, "the records of the last successful run stay searchable");
await p.screenshot({ path: root + "/final-failed-ocr.png", fullPage: true });
console.log("PASS unmocked UI names the failed OCR stage; earlier records stay searchable");
await b.close();
