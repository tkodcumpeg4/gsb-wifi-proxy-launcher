// The anonymous usage counter, a Zorven Worker (see README.md).
//
//   POST /ping   {"v":"1.4.0","os":"windows","month":true,"new":false}
//   GET  /       the numbers, behind a password (STATS_PASSWORD)
//
// Only totals are stored, one KV record per month:
//   "2026-12" -> {"27": {"n":41,"month":3,"new":2,"os":{"windows":38},"v":{"1.4.0":41}}}
// Nothing about the sender is read or logged. KV has no atomic add: two pings
// in the very same moment can count as one, which is fine for this purpose.

const OS = ["windows", "linux", "android"];
const MAX_VERSIONS = 20; // per day, so made-up versions cannot fill the record

// Days are Turkish days (UTC+3 all year), as in the app.
const trDay = (ms) => new Date(ms + 3 * 3600e3).toISOString().slice(0, 10);

function valid(p) {
  return p !== null && typeof p === "object" && !Array.isArray(p) &&
    typeof p.v === "string" && /^\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(p.v) &&
    OS.includes(p.os) && typeof p.month === "boolean" && typeof p.new === "boolean";
}

async function readMonth(env, month) {
  const raw = await env.KV.get(month);
  return raw ? JSON.parse(raw) : {};
}

async function count(request, env) {
  const text = await request.text();
  let p = null;
  try { if (text.length <= 256) p = JSON.parse(text); } catch { /* invalid below */ }
  if (!valid(p)) return new Response("bad request", { status: 400 });

  const today = trDay(Date.now());
  const month = today.slice(0, 7), day = today.slice(8);
  const days = await readMonth(env, month);
  const d = days[day] ??= { n: 0, month: 0, new: 0, os: {}, v: {} };
  d.n++;
  if (p.month) d.month++;
  if (p.new) d.new++;
  d.os[p.os] = (d.os[p.os] ?? 0) + 1;
  const v = p.v in d.v || Object.keys(d.v).length < MAX_VERSIONS ? p.v : "other";
  d.v[v] = (d.v[v] ?? 0) + 1;
  await env.KV.put(month, JSON.stringify(days));
  return new Response(null, { status: 204 });
}

function base64(text) {
  const abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const b = new TextEncoder().encode(text);
  let out = "";
  for (let i = 0; i < b.length; i += 3) {
    const n = (b[i] << 16) | ((b[i + 1] ?? 0) << 8) | (b[i + 2] ?? 0);
    out += abc[n >> 18] + abc[(n >> 12) & 63] +
      (i + 1 < b.length ? abc[(n >> 6) & 63] : "=") + (i + 2 < b.length ? abc[n & 63] : "=");
  }
  return out;
}

// Compares every character, so the time taken says nothing about the match.
function same(a, b) {
  let diff = a.length ^ b.length;
  for (let i = 0; i < b.length; i++) diff |= (a.charCodeAt(i) || 0) ^ b.charCodeAt(i);
  return diff === 0;
}

const sum = (days, pick) => days.reduce((t, d) => t + pick(d), 0);

function table(head, rows) {
  const tr = (cells, tag) => `<tr>${cells.map((c) => `<${tag}>${c}</${tag}>`).join("")}</tr>`;
  return `<table><thead>${tr(head, "th")}</thead><tbody>${rows.map((r) => tr(r, "td")).join("")}</tbody></table>`;
}

async function stats(request, env) {
  const denied = (status, text, extra) => new Response(text, { status, headers: { "Cache-Control": "no-store", ...extra } });
  // Without a password the page stays closed instead of open to everyone.
  if (!env.STATS_PASSWORD) return denied(503, "STATS_PASSWORD tanımlı değil");
  if (!same(request.headers.get("Authorization") ?? "", "Basic " + base64("admin:" + env.STATS_PASSWORD)))
    return denied(401, "Parola gerekli", { "WWW-Authenticate": 'Basic realm="GSB sayac", charset="UTF-8"' });

  const today = trDay(Date.now());
  const [y, m] = today.split("-").map(Number);
  const months = [];
  for (const back of [0, 1, 2]) {
    const key = new Date(Date.UTC(y, m - 1 - back, 1)).toISOString().slice(0, 7);
    months.push([key, await readMonth(env, key)]);
  }
  const all = months.flatMap(([key, days]) => Object.entries(days).map(([d, v]) => [`${key}-${d}`, v]))
    .sort((a, b) => (a[0] < b[0] ? 1 : -1));
  const now = Object.values(months[0][1]);
  const group = (field) => {
    const t = {};
    for (const d of now) for (const [k, n] of Object.entries(d[field])) t[k] = (t[k] ?? 0) + n;
    return Object.entries(t).sort((a, b) => b[1] - a[1]);
  };
  const html = `<!doctype html><html lang="tr"><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>GSB Gateway kullanım</title><style>
body{font:15px system-ui;background:#05060f;color:#eef2ff;max-width:760px;margin:32px auto;padding:0 16px}
h1{font-size:22px}h2{font-size:16px;margin-top:28px}.big{display:flex;gap:12px;flex-wrap:wrap}
.big div{background:#10142c;border:1px solid #2a3260;border-radius:14px;padding:14px 20px;flex:1}
.big b{display:block;font-size:28px}p,th,.big span{color:#9aa6cc}table{border-collapse:collapse;width:100%}
th,td{text-align:left;padding:7px 10px;border-bottom:1px solid #1d2345}</style>
<h1>GSB Gateway kullanım</h1>
<div class="big"><div><b>${months[0][1][today.slice(8)]?.n ?? 0}</b><span>bugün aktif</span></div>
<div><b>${sum(now, (d) => d.month)}</b><span>bu ay aktif</span></div>
<div><b>${sum(now, (d) => d.new)}</b><span>bu ay yeni</span></div></div>
<p>Kişi değil kurulum sayılır. Sayılar yaklaşıktır.</p>
<h2>Aylar</h2>${table(["Ay", "Aktif", "Yeni"], months.map(([k, days]) => [k, sum(Object.values(days), (d) => d.month), sum(Object.values(days), (d) => d.new)]))}
<h2>Bu ay, günlük sinyale göre</h2>${table(["Sistem", "Sinyal"], group("os"))}${table(["Sürüm", "Sinyal"], group("v"))}
<h2>Günler</h2>${table(["Gün", "Aktif", "Yeni"], all.map(([k, d]) => [k, d.n, d.new]))}`;
  return new Response(html, { headers: {
    "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store",
    "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'", "X-Robots-Tag": "noindex",
  } });
}

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    if (path === "/ping" && request.method === "POST") return count(request, env);
    if (path === "/" && request.method === "GET") return stats(request, env);
    return new Response("not found", { status: 404 });
  },
};
