// node --test counter/worker.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

// Imported as text, because a .js file here would load as CommonJS.
const src = readFileSync(new URL("worker.js", import.meta.url), "utf8");
const { default: worker } = await import("data:text/javascript," + encodeURIComponent(src));

function setup(password = "gizli-ş") {
  const m = new Map();
  const env = { STATS_PASSWORD: password, KV: { get: async (k) => m.get(k) ?? null, put: async (k, v) => void m.set(k, v) } };
  const ping = (body) => worker.fetch(new Request("https://c.example/ping", { method: "POST", body: typeof body === "string" ? body : JSON.stringify(body) }), env);
  const page = (auth) => worker.fetch(new Request("https://c.example/", { headers: auth ? { Authorization: auth } : {} }), env);
  return { m, env, ping, page };
}
const basic = (p) => "Basic " + Buffer.from("admin:" + p).toString("base64");
const good = { v: "1.4.0", os: "windows", month: true, new: true };

test("pings add up to totals and nothing else is stored", async () => {
  const { m, ping, page } = setup();
  assert.equal((await ping(good)).status, 204);
  await ping({ ...good, os: "linux", month: false, new: false, extra: "SECRET" });
  assert.equal(m.size, 1);
  const [[month, raw]] = m;
  assert.match(month, /^\d{4}-\d{2}$/);
  assert.deepEqual(Object.values(JSON.parse(raw)), [{ n: 2, month: 1, new: 1, os: { windows: 1, linux: 1 }, v: { "1.4.0": 2 } }]);
  const res = await page(basic("gizli-ş"));
  assert.equal(res.status, 200);
  assert.match(await res.text(), /<b>2<\/b><span>bugün aktif/);
});

test("anything malformed is refused", async () => {
  const { m, ping } = setup();
  for (const b of ["", "null", "[]", "{", { ...good, os: "<b>" }, { ...good, v: "<script>" }, { ...good, month: 1 }, "x".repeat(300)])
    assert.equal((await ping(b)).status, 400);
  assert.equal(m.size, 0);
});

test("made-up versions cannot grow the record", async () => {
  const { m, ping } = setup();
  for (let i = 0; i < 50; i++) await ping({ ...good, v: `9.9.${i}` });
  const [d] = Object.values(JSON.parse([...m.values()][0]));
  assert.equal(Object.keys(d.v).length, 21);
  assert.equal(d.v.other, 30);
});

test("the page needs the password, and one must be set", async () => {
  const { page } = setup();
  assert.equal((await page()).status, 401);
  assert.equal((await page(basic("yanlis"))).status, 401);
  assert.equal((await setup("").page(basic(""))).status, 503);
});
