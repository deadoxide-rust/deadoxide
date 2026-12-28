// node tools/ui_code_lines.mjs <source>...: the number of lines of the original code a tools/measure_ui.sh item stands
// for. A source is L:<path under the game's media/lua> or J:<path under ./decompiled>, a file or a folder (its .lua or
// .java files, recursively), or J:<file>.java#<method>[#<method>...]: only those methods of the class (every overload,
// from the declaration line to its closing brace), or J:<file>.java!<method>[!<method>...]: the file without them. A source or method that does not exist is an error: the item list
// must name real code.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const roots = { L: path.resolve(repo, "..", "media", "lua"), J: path.join(repo, "decompiled") };
const count = (f) => fs.readFileSync(f, "utf8").split("\n").length - 1;
const walk = (p) => fs.statSync(p).isDirectory()
  ? fs.readdirSync(p).sort().flatMap((n) => walk(path.join(p, n)))
  : /\.(lua|java)$/.test(p) ? [p] : [];

function methodLines(file, name) {
  const lines = fs.readFileSync(file, "utf8").split("\n");
  const decl = new RegExp(`^\\s*(?:@\\w+\\s+)*(?:(?:public|private|protected|static|final|synchronized|abstract|native)\\s+)*[\\w<>\\[\\],.? ]+\\s${name}\\s*\\(`);
  let total = 0;
  for (let i = 0; i < lines.length; i++) {
    if (!decl.test(lines[i]) || /;\s*$/.test(lines[i])) continue;
    let depth = 0, opened = false, j = i;
    for (; j < lines.length; j++) {
      for (const ch of lines[j]) {
        if (ch === "{") { depth++; opened = true; } else if (ch === "}") depth--;
      }
      if (opened && depth === 0) break;
    }
    total += j - i + 1;
    i = j;
  }
  if (total === 0) throw new Error(`no method ${name} in ${file}`);
  return total;
}

let total = 0;
for (const s of process.argv.slice(2)) {
  const m = /^([LJ]):([^#!]+)((?:#\w+)*|(?:!\w+)*)$/.exec(s);
  if (!m) throw new Error(`bad source ${s}`);
  const p = path.join(roots[m[1]], m[2]);
  if (!fs.existsSync(p)) throw new Error(`missing source ${s} (${p})`);
  if (m[3].startsWith("!")) {
    total += count(p);
    for (const name of m[3].slice(1).split("!")) total -= methodLines(p, name);
  } else if (m[3]) {
    for (const name of m[3].slice(1).split("#")) total += methodLines(p, name);
  } else {
    for (const f of walk(p)) total += count(f);
  }
}
console.log(total);
