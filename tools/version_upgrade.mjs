// Version upgrade report: what changed between two decompiled game versions, and which Rust code and oracle cases it touches.
// Use ONLY once the port of the pinned build is at 100%: see docs/VERSION_UPGRADE.md.
// Meant for moving the port to a newer build (e.g. 42.21 -> 42.22) without starting over: the port mirrors the Java
// class by class and every ported fn cites its Java symbol (see tools/class_ledger.mjs), so a Java diff maps straight
// onto the Rust items to review. The proof is still the oracle: re-run the listed cases against the new jar.
//
// Steps:
//   1. Keep the current decompile (./decompiled) as the OLD side, e.g. mv decompiled decompiled-42.21
//   2. Decompile the new jar into another folder (skips the pinned-hash check on purpose):
//        UPGRADE_JAR=1 DECOMPILE_OUT=decompiled-42.22 sh tools/decompile.sh ../projectzomboid.jar
//   3. node tools/version_upgrade.mjs decompiled-42.21 decompiled-42.22 [report.md]
//      (default report: target/version_upgrade.md; never commit Java text, the report only names classes/methods)
//   4. Port the changes, re-run the listed oracle cases, then update reference.lock.json, docs and goldens.
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const [oldArg, newArg, outArg] = process.argv.slice(2);
if (!oldArg || !newArg) {
  console.error("usage: node tools/version_upgrade.mjs <old decompiled dir> <new decompiled dir> [report.md]");
  process.exit(2);
}
const oldDir = path.resolve(oldArg);
const newDir = path.resolve(newArg);
for (const d of [oldDir, newDir]) if (!fs.existsSync(d)) { console.error(`no such folder: ${d}`); process.exit(2); }
const out = path.resolve(outArg ?? path.join(repo, "target", "version_upgrade.md"));

const walk = (d, ext, acc = []) => {
  if (!fs.existsSync(d)) return acc;
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) { if (e.name !== "target" && e.name !== "META-INF") walk(p, ext, acc); }
    else if (e.name.endsWith(ext)) acc.push(p);
  }
  return acc;
};

// Same declaration pattern as tools/class_ledger.mjs (Vineflower's layout).
const METHOD = /^\s+(?:(?:public|protected|private|static|final|synchronized|native|abstract|default)\s+)*(?:<[^>]+>\s+)?(?:[\w.$<>\[\],? ]+\s+)?(\w+)\s*\([^;]*\)\s*(?:throws [\w., ]+)?\s*\{\s*$/;
const KEYWORDS = new Set(["if", "for", "while", "switch", "catch", "synchronized", "try", "else", "do", "return", "new"]);

// Per method name: the concatenated text of every overload (declaration to its closing brace, by brace depth).
// Everything outside method bodies (fields, constants, initialisers, inner class headers) is hashed as "<fields>".
function methodsOf(text) {
  const lines = text.replace(/\r\n/g, "\n").split("\n");
  const methods = new Map();
  const rest = [];
  for (let i = 0; i < lines.length; i++) {
    const m = METHOD.exec(lines[i]);
    if (!m || KEYWORDS.has(m[1])) { rest.push(lines[i]); continue; }
    let depth = 0;
    const body = [];
    let j = i;
    for (; j < lines.length; j++) {
      const l = lines[j];
      body.push(l);
      // strings and chars may hold braces: drop them before counting
      const code = l.replace(/"(?:\\.|[^"\\])*"/g, '""').replace(/'(?:\\.|[^'\\])'/g, "''").replace(/\/\/.*$/, "");
      for (const c of code) { if (c === "{") depth++; else if (c === "}") depth--; }
      if (depth <= 0) break;
    }
    methods.set(m[1], (methods.get(m[1]) ?? "") + body.join("\n") + "\n");
    i = j;
  }
  methods.set("<fields>", rest.join("\n"));
  return methods;
}

const hash = (s) => crypto.createHash("sha256").update(s).digest("hex");
const load = (dir) => {
  const map = new Map();
  for (const f of walk(dir, ".java")) {
    const fq = path.relative(dir, f).replace(/\.java$/, "").split(path.sep).join(".");
    map.set(fq, fs.readFileSync(f, "utf8"));
  }
  return map;
};
const oldC = load(oldDir);
const newC = load(newDir);

const added = [...newC.keys()].filter((k) => !oldC.has(k)).sort();
const removed = [...oldC.keys()].filter((k) => !newC.has(k)).sort();
const changed = [];
for (const [fq, text] of newC) {
  const before = oldC.get(fq);
  if (before === undefined || hash(before) === hash(text)) continue;
  const a = methodsOf(before);
  const b = methodsOf(text);
  const names = new Set([...a.keys(), ...b.keys()]);
  const diff = { added: [], removed: [], changed: [] };
  for (const n of names) {
    if (!a.has(n)) diff.added.push(n);
    else if (!b.has(n)) diff.removed.push(n);
    else if (hash(a.get(n)) !== hash(b.get(n))) diff.changed.push(n);
  }
  for (const k of Object.keys(diff)) diff[k].sort();
  changed.push({ fq, ...diff });
}
changed.sort((x, y) => x.fq.localeCompare(y.fq));

// Rust citations ("/// zombie.iso.IsoGridSquare.getRoom: ..."), as class_ledger.mjs reads them.
const CITE = /\/\/[\/!]?\s*((?:zombie|se\.krka|org\.luaj|fmod|generation|astar|N3D)\.[A-Za-z0-9_.$]+)/g;
const allClasses = new Set([...oldC.keys(), ...newC.keys()]);
const cites = new Map(); // class -> Map(method or "*" -> Set(file:line))
for (const dir of ["crates", "launcher"]) {
  for (const f of walk(path.join(repo, dir), ".rs")) {
    const rel = path.relative(repo, f).split(path.sep).join("/");
    const lines = fs.readFileSync(f, "utf8").split("\n");
    lines.forEach((l, i) => {
      for (const m of l.matchAll(CITE)) {
        let cls = m[1].replace(/\.$/, "");
        let method = "*";
        while (cls && !allClasses.has(cls)) { const k = cls.lastIndexOf("."); method = cls.slice(k + 1); cls = k < 0 ? "" : cls.slice(0, k); }
        if (!cls) continue;
        if (cls === m[1].replace(/\.$/, "")) method = "*";
        const byMethod = cites.get(cls) ?? new Map();
        const set = byMethod.get(method) ?? new Set();
        set.add(`${rel}:${i + 1}`);
        byMethod.set(method, set);
        cites.set(cls, byMethod);
      }
    });
  }
}

// Oracle probes that name a class (simple name match in tests/original_probe/*.java), mapped to oracle.sh cases.
const probes = walk(path.join(repo, "tests", "original_probe"), ".java").map((f) => ({
  name: path.basename(f, ".java"),
  text: fs.readFileSync(f, "utf8"),
}));
// the cases live one per file in tools/oracle.d/ (the shared runners stay in tools/oracle.sh)
const oracleDir = path.join(repo, "tools", "oracle.d");
const oracleSh = [path.join(repo, "tools", "oracle.sh"), ...(fs.existsSync(oracleDir) ? fs.readdirSync(oracleDir).sort().map((f) => path.join(oracleDir, f)) : [])]
  .filter((f) => fs.existsSync(f))
  .map((f) => fs.readFileSync(f, "utf8"))
  .join("\n");
const casesOfProbe = (probe) => {
  const found = new Set();
  for (const l of oracleSh.split("\n")) {
    if (!new RegExp(`\\b${probe}\\b`).test(l)) continue;
    const m = /sel\s+([\w-]+)/.exec(l) ?? /case\s+([\w-]+)/.exec(l);
    if (m) found.add(m[1]);
  }
  return found;
};
const oracleCases = (fq) => {
  const simple = fq.split(".").pop();
  const re = new RegExp(`\\b${fq.replace(/[.$]/g, "\\$&")}\\b|\\b${simple}\\b`);
  const cases = new Set();
  for (const p of probes) if (re.test(p.text)) for (const c of casesOfProbe(p.name)) cases.add(c);
  return [...cases].sort();
};

// Report
const touched = changed.filter((c) => cites.has(c.fq));
const removedCited = removed.filter((c) => cites.has(c));
const allCases = new Set();
let md = `# Version upgrade report (generated by tools/version_upgrade.mjs)\n\n`;
md += `Old: \`${oldArg}\` (${oldC.size} classes). New: \`${newArg}\` (${newC.size} classes).\n\n`;
md += `**${changed.length} changed, ${added.length} added, ${removed.length} removed classes. `;
md += `${touched.length} changed and ${removedCited.length} removed classes are cited by the Rust port.**\n\n`;
md += `Only names are listed here (no Java text). A changed method can be a pure decompiler difference: read both versions.\n\n`;

md += `## 1. Ported code to review (changed classes the Rust code cites)\n\n`;
if (!touched.length) md += `None.\n\n`;
for (const c of touched) {
  const byMethod = cites.get(c.fq);
  const hit = c.changed.filter((n) => byMethod.has(n));
  const cases = oracleCases(c.fq);
  cases.forEach((x) => allCases.add(x));
  md += `### ${c.fq}\n\n`;
  md += `- changed methods: ${c.changed.map((n) => (byMethod.has(n) ? `**${n}** (ported)` : n)).join(", ") || "none"}\n`;
  if (c.added.length) md += `- new methods: ${c.added.join(", ")}\n`;
  if (c.removed.length) md += `- removed methods: ${c.removed.map((n) => (byMethod.has(n) ? `**${n}** (ported)` : n)).join(", ")}\n`;
  const files = new Set();
  for (const [m, set] of byMethod) if (m === "*" || hit.includes(m) || c.removed.includes(m) || c.changed.includes("<fields>")) for (const s of set) files.add(s);
  if (!files.size) for (const set of byMethod.values()) for (const s of set) files.add(s);
  md += `- Rust: ${[...files].sort().join(", ")}\n`;
  md += `- oracle cases: ${cases.join(", ") || "none found (add one)"}\n\n`;
}
if (removedCited.length) {
  md += `## 2. Removed classes the port cites\n\n`;
  for (const fq of removedCited) {
    const files = new Set([...cites.get(fq).values()].flatMap((s) => [...s]));
    md += `- ${fq}: ${[...files].sort().join(", ")}\n`;
  }
  md += `\n`;
}
md += `## 3. Oracle cases to re-run first\n\n`;
md += allCases.size ? [...allCases].map((c) => `- \`sh tools/oracle.sh ${c}\``).join("\n") + "\n\n" : `None found by name; run the whole suite (\`cargo test -q --release -p zomboid-engine --test oracle_hashes\`).\n\n`;
md += `Then the whole suite anyway: a class can change behaviour through code that does not name it.\n\n`;
md += `## 4. Other changed classes (not ported yet)\n\n`;
const others = changed.filter((c) => !cites.has(c.fq));
md += others.length ? others.map((c) => `- ${c.fq} (${c.changed.length} changed, ${c.added.length} new, ${c.removed.length} removed methods)`).join("\n") + "\n\n" : `None.\n\n`;
md += `## 5. Added classes\n\n${added.length ? added.map((c) => `- ${c}`).join("\n") : "None."}\n\n`;
md += `## 6. Removed classes\n\n${removed.length ? removed.map((c) => `- ${c}`).join("\n") : "None."}\n`;

fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, md);
console.log(`${changed.length} changed (${touched.length} cited by the port), ${added.length} added, ${removed.length} removed -> ${path.relative(repo, out) || out}`);
