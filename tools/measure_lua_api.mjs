// Which exposed Java functions the game's own Lua calls, and which of them the port has written.
//   sh tools/oracle.sh luaexpose                (the original's exposed list; once per game version)
//   cargo build --release -p zomboid-engine --bin pz-dump
//   node tools/measure_lua_api.mjs [--missing N] [--in <path part of the Lua files>]   -> docs/lua_api_measure.json
// Read from the text of the Lua: `name(`, `Class.name(` and `x:name(`. The type of `x` is not known, so an instance
// name counts as `some` when one class that has it is written and as `all` when every class is; names the Lua itself
// also defines are left out of the instance count (they may not reach Java). Written does not mean compared with the
// original, nor that every overload is there.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

const root = join(import.meta.dirname, "..");
const game = process.env.PZ_ROOT || join(root, "..");
const arg = (name) => { const i = process.argv.indexOf(name); return i < 0 ? undefined : process.argv[i + 1]; };
const exposed = join(root, "target/oracle/luaexpose.txt");
if (!existsSync(exposed)) throw new Error("run `sh tools/oracle.sh luaexpose` first");

const globals = new Set(), statics = new Map(), classOf = new Map(), methods = new Map();
for (const line of readFileSync(exposed, "utf8").split("\n")) {
  let m;
  if ((m = /^M (\S+) (\S+) (?:invoker|multi)/.exec(line))) {
    if (!methods.has(m[2])) methods.set(m[2], new Set());
    methods.get(m[2]).add(m[1]);
  } else if ((m = /^T _G "(\w+)" (?:invoker|multi)/.exec(line))) globals.add(m[1]);
  else if ((m = /^T _G\.(\w+) "class" class (\S+)/.exec(line))) classOf.set(m[1], m[2]);
  else if ((m = /^T _G\.(\w+) "(\w+)" (?:invoker|multi)/.exec(line))) statics.set(`${m[1]}.${m[2]}`, m[1]);
}
const exe = join(root, "target/release/pz-dump" + (process.platform === "win32" ? ".exe" : ""));
const written = new Set(execFileSync(exe, ["luaapi"], { encoding: "utf8", maxBuffer: 1 << 26 }).split(/\r?\n/));

const files = readdirSync(join(game, "media/lua"), { recursive: true, withFileTypes: true })
  .filter((f) => f.isFile() && f.name.endsWith(".lua")).map((f) => join(f.parentPath, f.name))
  .filter((f) => !/DebugUIs|[\\/]Tests?[\\/]/i.test(f));
const strip = (s) => s
  .replace(/--\[(=*)\[[\s\S]*?\]\1\]|--[^\n]*|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|\[(=*)\[[\s\S]*?\]\2\]/g,
    (t) => (t.startsWith("--") ? " " : '""'));
const texts = files.map((f) => [relative(join(game, "media/lua"), f).replaceAll("\\", "/"), strip(readFileSync(f, "utf8"))]);
const luaDefined = new Set();
for (const [, t] of texts) {
  for (const m of t.matchAll(/\bfunction\s+(?:[\w.]+[.:])?(\w+)\s*\(/g)) luaDefined.add(m[1]);
  for (const m of t.matchAll(/\b(\w+)\s*=\s*function\b/g)) luaDefined.add(m[1]);
}
const part = arg("--in"), calls = { global: new Map(), static: new Map(), method: new Map() };
const add = (map, key, file) => { const e = map.get(key) || { n: 0, files: new Set() }; e.n++; e.files.add(file); map.set(key, e); };
for (const [file, t] of texts) {
  if (part && !file.includes(part)) continue;
  for (const m of t.matchAll(/(?<![\w.:])(function\s+)?(\w+)\s*\(/g))
    if (!m[1] && globals.has(m[2])) add(calls.global, m[2], file);
  for (const m of t.matchAll(/(?<![\w.:])(\w+)\s*\.\s*(\w+)\s*\(/g))
    if (statics.has(`${m[1]}.${m[2]}`)) add(calls.static, `${m[1]}.${m[2]}`, file);
  for (const m of t.matchAll(/(function\s+[\w.]+)?:\s*(\w+)\s*\(/g))
    if (!m[1] && methods.has(m[2]) && !luaDefined.has(m[2])) add(calls.method, m[2], file);
}
const rows = [];
for (const [k, e] of calls.global) rows.push({ kind: "global", name: k, some: written.has(`G ${k}`), all: written.has(`G ${k}`), ...e });
for (const [k, e] of calls.static) {
  const [t, n] = k.split("."), ok = written.has(`S ${classOf.get(t)} ${n}`);
  rows.push({ kind: "static", name: k, some: ok, all: ok, ...e });
}
for (const [k, e] of calls.method) {
  const own = [...methods.get(k)], n = own.filter((c) => written.has(`M ${c} ${k}`)).length;
  rows.push({ kind: "method", name: k, some: n > 0, all: n === own.length, on: own.length, writtenOn: n, ...e });
}
const sum = (list) => ({ called: list.length, some: list.filter((r) => r.some).length, all: list.filter((r) => r.all).length,
  callSites: list.reduce((s, r) => s + r.n, 0), callSitesSome: list.filter((r) => r.some).reduce((s, r) => s + r.n, 0) });
const out = { files: part ? texts.filter(([f]) => f.includes(part)).length : texts.length, total: sum(rows) };
for (const kind of ["global", "static", "method"]) out[kind] = sum(rows.filter((r) => r.kind === kind));
console.log(JSON.stringify(out, null, 1));
if (!part) writeFileSync(join(root, "docs/lua_api_measure.json"), JSON.stringify(out, null, 1) + "\n");
const missing = rows.filter((r) => !r.some).sort((a, b) => b.n - a.n).slice(0, Number(arg("--missing") || 0));
for (const r of missing) console.log(`${r.n}\t${r.files.size}\t${r.kind}\t${r.name}\t${[...(methods.get(r.kind === "method" ? r.name : "") || [])].slice(0, 4).map((c) => c.split(".").pop()).join(",")}`);
