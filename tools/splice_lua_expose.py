#!/usr/bin/env python3
"""Splices exposed classes from a scratch run of tools/gen_lua_expose.py into the committed (hand-spliced)
crates/zomboid-engine/src/zombie/lua/exposed_table.rs, without regenerating it.

  python3 tools/gen_lua_expose.py target/oracle/luaexpose.txt --out <scratch.rs>
  python3 tools/splice_lua_expose.py <scratch.rs> <java class> [<java class> ...]

For each named Java class, the scratch file's `Exposed` entry (the class's statics and methods as measured) is appended
to CLASSES; every class index it holds (`class: N`, `S::Object(N, ..)`, `S::Enum(N, ..)`) is remapped by class name to
the committed JAVA_CLASSES, appending the classes the committed list lacks. A class already exposed in the committed
file is left alone. Nothing else in the file changes. Record the splice in the file's header by hand.
"""
import pathlib, re, sys

root = pathlib.Path(__file__).resolve().parent.parent
dst = root / "crates/zomboid-engine/src/zombie/lua/exposed_table.rs"
scratch = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
wanted = sys.argv[2:]
text = dst.read_text(encoding="utf-8")

def java_classes(src):
    """The JAVA_CLASSES match and the class names in order (comment lines skipped; the `cfg!` Path entry gives its
    Windows name, the one a Windows measurement holds)."""
    m = re.search(r"pub static JAVA_CLASSES: \[JavaClass; (\d+)\] = \[\n(.*?)\n\];", src, re.S)
    names = []
    for line in m.group(2).splitlines():
        if line.strip().startswith("JavaClass {"):
            names.append(re.search(r'name: (?:if cfg!\(windows\) \{ )?"([^"]+)"', line).group(1))
    return m, names


def entries(src):
    m = re.search(r"pub static CLASSES: \[Exposed; (\d+)\] = \[\n(.*?)\n\];", src, re.S)
    return m, re.findall(r"    Exposed \{\n.*?\n    \},", m.group(2), re.S)


_, s_names = java_classes(scratch)
_, s_entries = entries(scratch)
c_jm, c_names = java_classes(text)
c_em, c_entries = entries(text)


def class_of(entry, names):
    return names[int(re.search(r"\n        class: (\d+),", entry).group(1))]


exposed = {class_of(e, c_names) for e in c_entries}
by_name = {class_of(e, s_names): e for e in s_entries}
new_names = list(c_names)
added = []
for c in wanted:
    if c in exposed:
        print(f"{c}: already exposed, left alone")
        continue
    if c not in by_name:
        sys.exit(f"{c}: not in the scratch table (add it to tools/lua_expose_classes.d/ and regenerate the scratch)")

    def remap(m):
        n = s_names[int(m.group(2))]
        if n not in new_names:
            new_names.append(n)
        return f"{m.group(1)}{new_names.index(n)}"

    e = re.sub(r"(\n        class: |S::Object\(|S::Enum\()(\d+)", remap, by_name[c])
    added.append(e)
    exposed.add(c)
    print(f"{c}: spliced as java class {new_names.index(c)}")

if not added:
    sys.exit(0)
jc_body = c_jm.group(2) + "".join(
    f'\n    JavaClass {{ name: "{n}", superclass: Some(&OBJECT), interfaces: &[] }},' for n in new_names[len(c_names) :]
)
text = (
    text[: c_jm.start()]
    + f"pub static JAVA_CLASSES: [JavaClass; {len(new_names)}] = [\n{jc_body}\n];"
    + text[c_jm.end() :]
)
c_em, _ = entries(text)
body = c_em.group(2) + "\n" + "\n".join(added)
text = (
    text[: c_em.start()]
    + f"pub static CLASSES: [Exposed; {int(c_em.group(1)) + len(added)}] = [\n{body}\n];"
    + text[c_em.end() :]
)
dst.write_text(text, encoding="utf-8", newline="")
