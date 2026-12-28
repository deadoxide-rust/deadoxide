#!/usr/bin/env python3
"""Generate crates/zomboid-engine/src/zombie/randomized_world/constructors.rs from
decompiled/zombie/randomizedWorld/**/*.java.

Every story class (RandomizedWorldBase and all its subclasses) becomes one Rust fn that runs what the Java
`new X()` runs, in the same order: the parent's construction first, then the class's own field initializers in
declaration order, then the statements of its no-argument constructor. The fields of the four base classes
(RandomizedWorldBase, RandomizedBuildingBase, RandomizedZoneStoryBase, RandomizedVehicleStoryBase) are typed fields
of `RandomizedStory` (hand-written in story.rs); a field any other class declares is an explicit Java value in
`RandomizedStory::extra`. A constructor statement this script does not know stops the generation (nothing is guessed).

    python tools/gen_randomized_world.py      (needs ./decompiled from tools/decompile.sh), then rustfmt the output
"""
import glob
import os
import re
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC_DIR = os.path.join(REPO, "decompiled", "zombie", "randomizedWorld")
OUT_FILE = os.path.join(REPO, "crates", "zomboid-engine", "src", "zombie", "randomized_world", "constructors.rs")

# the hand-written bases: class -> {java field: rust path on `s`}
TYPED = {
    "RandomizedWorldBase": {
        "minimumDays": "s.base.minimum_days",
        "maximumDays": "s.base.maximum_days",
        "minimumRooms": "s.base.minimum_rooms",
        "unique": "s.base.unique",
        "rvsVehicleKeyAddedToZombie": "s.base.rvs_vehicle_key_added_to_zombie",
        "isRat": "s.base.is_rat",
        "name": "s.base.name",
        "debugLine": "s.base.debug_line",
        "reallyAlwaysForce": "s.base.really_always_force",
    },
    "RandomizedBuildingBase": {
        "chance": "s.building_mut().chance",
        "alwaysDo": "s.building_mut().always_do",
    },
    "RandomizedZoneStoryBase": {
        "alwaysDo": "s.zone_mut().always_do",
        "chance": "s.zone_mut().chance",
        "minZoneWidth": "s.zone_mut().min_zone_width",
        "minZoneHeight": "s.zone_mut().min_zone_height",
        "zoneType": "s.zone_mut().zone_type",
    },
    "RandomizedVehicleStoryBase": {
        "chance": "s.vehicle_mut().chance",
        "horizontalZone": "s.vehicle_mut().horizontal_zone",
        "zoneWidth": "s.vehicle_mut().zone_width",
        "minX": "s.vehicle_mut().min_x",
        "minY": "s.vehicle_mut().min_y",
        "maxX": "s.vehicle_mut().max_x",
        "maxY": "s.vehicle_mut().max_y",
        "minZoneWidth": "s.vehicle_mut().min_zone_width",
        "minZoneHeight": "s.vehicle_mut().min_zone_height",
        "needsPavement": "s.vehicle_mut().needs_pavement",
        "needsDirt": "s.vehicle_mut().needs_dirt",
        "needsRegion": "s.vehicle_mut().needs_region",
        "needsFarmland": "s.vehicle_mut().needs_farmland",
        "needsRuralVegetation": "s.vehicle_mut().needs_rural_vegetation",
        "notTown": "s.vehicle_mut().not_town",
    },
}
KIND = {
    "RandomizedWorldBase": "World",
    "RandomizedBuildingBase": "Building",
    "RandomizedZoneStoryBase": "Zone",
    "RandomizedVehicleStoryBase": "Vehicle",
}
# the setters the constructors call, all `this.<field> = <arg>` on the class that declares them
SETTERS = {
    "setChance": "chance",
    "setAlwaysDo": "alwaysDo",
    "setMinimumDays": "minimumDays",
    "setMaximumDays": "maximumDays",
    "setMinimumRooms": "minimumRooms",
    "setUnique": "unique",
}

FIELD_RE = re.compile(r"^   ((?:public|protected|private)\s+)?((?:final\s+)?)([A-Za-z][A-Za-z.<>, ]*?) ([a-zA-Z_][a-zA-Z0-9_]*)( = ([^;]+))?;$")


def esc(s):
    return s.replace("\\", "\\\\").replace('"', '\\"')


def snake(name):
    s = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1_\2", name)
    s = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s)
    return s.lower()


class Cls:
    pass


def parse(path):
    text = open(path, encoding="utf-8").read()
    pkg = re.search(r"^package zombie\.randomizedWorld\.?([A-Za-z.]*);", text, re.M).group(1)
    name = os.path.splitext(os.path.basename(path))[0]
    m = re.search(rf"^(?:public |final |abstract )*class {name}(?: extends ([A-Za-z.]+))?", text, re.M)
    if not m:
        return None
    c = Cls()
    c.name, c.pkg, c.parent = name, pkg, m.group(1)
    c.abstract = bool(re.search(rf"^(?:public )?abstract class {name}\b", text, re.M))
    c.fields = []
    for line in text.split("\n"):
        f = FIELD_RE.match(line)
        if f and " static " not in " " + line.strip() + " ":
            c.fields.append((f.group(4), f.group(3).strip(), f.group(6)))
    cm = re.search(rf"^   public {name}\(\) \{{\n(.*?)^   }}", text, re.M | re.S)
    c.ctor = [l.strip() for l in cm.group(1).split("\n") if l.strip()] if cm else []
    c.args_only = bool(not cm and re.search(rf"^   (public |protected |private )?{name}\(", text, re.M))
    return c


def default_of(jtype):
    if jtype == "int":
        return "V::Int(0)"
    if jtype == "boolean":
        return "V::Bool(false)"
    if jtype == "float":
        return "V::Float(0.0)"
    return "V::Null"


def lit(expr):
    expr = expr.strip()
    if expr in ("true", "false"):
        return f"V::Bool({expr})"
    if re.fullmatch(r"-?\d+", expr):
        return f"V::Int({expr})"
    if re.fullmatch(r'"[^"\\]*"', expr):
        return f'V::str("{esc(expr[1:-1])}")'
    if expr == "new ArrayList<>()":
        return "V::List(Vec::new())"
    if expr == "new HashMap<>()":
        return "V::Map(Vec::new())"
    sys.exit(f"unknown literal {expr!r}")


def rust_lit(expr, field):
    """A literal for a typed base field."""
    expr = expr.strip()
    if re.fullmatch(r'"[^"\\]*"', expr):
        if field == "name":
            return f'Some("{esc(expr[1:-1])}".to_string())'
        return f'"{esc(expr[1:-1])}".to_string()'
    if expr in ("true", "false") or re.fullmatch(r"-?\d+", expr):
        return expr
    sys.exit(f"unknown typed literal {expr!r}")


def main():
    classes = {}
    for path in sorted(glob.glob(os.path.join(SRC_DIR, "**", "*.java"), recursive=True)):
        c = parse(path)
        if c:
            classes[c.name] = c

    def chain(name):
        out = []
        while name in classes:
            out.append(name)
            if name == "RandomizedWorldBase":
                return list(reversed(out))
            name = classes[name].parent
        return None

    stories = {n: chain(n) for n in classes}
    stories = {n: ch for n, ch in stories.items() if ch}
    for n in stories:
        if classes[n].args_only:
            sys.exit(f"{n}: constructor with arguments only")

    def declaring(ch, field):
        for cls in reversed(ch):
            if any(f[0] == field for f in classes[cls].fields):
                return cls
        sys.exit(f"{ch[-1]}: no field {field}")

    def assign(ch, field, expr):
        cls = declaring(ch, field)
        if cls in TYPED:
            return f"{TYPED[cls][field]} = {rust_lit(expr, field)};"
        return f's.set_extra("{cls}", "{field}", {lit(expr)});'

    def stmt(ch, line):
        m = re.fullmatch(r"this\.([a-zA-Z][a-zA-Z0-9]*) = (.+);", line)
        if m:
            return assign(ch, m.group(1), m.group(2))
        m = re.fullmatch(r"this\.(set[A-Za-z]+)\((.+)\);", line)
        if m and m.group(1) in SETTERS:
            return assign(ch, SETTERS[m.group(1)], m.group(2))
        m = re.fullmatch(r"this\.zoneType\.add\(RandomizedZoneStoryBase\.ZoneType\.([A-Za-z]+)\.toString\(\)\);", line)
        if m:
            return f's.zone_mut().zone_type.push("{m.group(1)}".to_string());'
        m = re.fullmatch(r"this\.([a-zA-Z][a-zA-Z0-9]*)\.add\(new ([A-Za-z]+)\(\)\);", line)
        if m:
            cls = declaring(ch, m.group(1))
            return f's.extra_push("{cls}", "{m.group(1)}", V::Story(Box::new(new_{snake(m.group(2))}())));'
        m = re.fullmatch(r'this\.([a-zA-Z][a-zA-Z0-9]*)\.add\(("[^"\\]*")\);', line)
        if m:
            cls = declaring(ch, m.group(1))
            return f's.extra_push("{cls}", "{m.group(1)}", {lit(m.group(2))});'
        m = re.fullmatch(r'this\.([a-zA-Z][a-zA-Z0-9]*)\.put\(("[^"\\]*"), ("[^"\\]*")\);', line)
        if m:
            cls = declaring(ch, m.group(1))
            return f's.extra_put("{cls}", "{m.group(1)}", {lit(m.group(2))}, {lit(m.group(3))});'
        sys.exit(f"{ch[-1]}: unknown constructor statement {line!r}")

    out = [
        "//! Generated by `tools/gen_randomized_world.py` from `decompiled/zombie/randomizedWorld/**/*.java`: do not edit.",
        "//! One fn per story class, each running what the Java `new X()` runs in the same order: the parent's construction,",
        "//! then the class's own field initializers in declaration order, then its no-argument constructor's statements.",
        "use super::story::{JavaValue as V, RandomizedStory, StoryKind};",
        "",
        "/// The story class `simple_name` (e.g. `RBBar`) built as `new <class>()` builds it; `None` for a class that is not a",
        "/// concrete story class of `zombie.randomizedWorld`.",
        "pub fn construct(simple_name: &str) -> Option<RandomizedStory> {",
        "    Some(match simple_name {",
    ]
    concrete = sorted(n for n in stories if not classes[n].abstract)
    for n in concrete:
        out.append(f'        "{n}" => new_{snake(n)}(),')
    out += ["        _ => return None,", "    })", "}", ""]

    for n in sorted(stories):
        ch = stories[n]
        c = classes[n]
        fq = "zombie.randomizedWorld." + (c.pkg + "." if c.pkg else "") + n
        kind = next(KIND[x] for x in reversed(ch) if x in KIND)
        chain_lit = ", ".join(f'"{x}"' for x in ch)
        if not c.abstract:
            out.append(f"/// {fq}.<init>: `new {n}()`.")
            out.append(f"fn new_{snake(n)}() -> RandomizedStory {{")
            out.append(f"    let mut s = RandomizedStory::new(StoryKind::{kind}, &[{chain_lit}]);")
            out.append(f"    init_{snake(n)}(&mut s);")
            out.append("    s")
            out.append("}")
            out.append("")
        out.append(f"/// {fq}.<init> on an object of this class or a subclass: the parent's part, then this class's")
        out.append("/// field initializers and constructor body.")
        body = []
        if n not in TYPED:
            body.append(f"init_{snake(c.parent)}(s);")
            for (fname, jtype, init) in c.fields:
                body.append(f"// {jtype} {fname}" + (f" = {init}" if init else ""))
                m = re.fullmatch(r"new ([A-Za-z]+)\.([A-Za-z]+)\(\)", init or "")
                if m:
                    # an object of a nested non-story class: its Java binary name (its fields are not modelled)
                    binary = "zombie.randomizedWorld." + (c.pkg + "." if c.pkg else "") + m.group(1) + "$" + m.group(2)
                    value = f'V::Object("{binary}")'
                else:
                    value = lit(init) if init else default_of(jtype)
                body.append(f's.set_extra("{n}", "{fname}", {value});')
        elif n != "RandomizedWorldBase":
            body.append(f"init_{snake(c.parent)}(s);")
        for line in c.ctor:
            body.append(stmt(ch, line))
        if body:
            out.append(f"fn init_{snake(n)}(s: &mut RandomizedStory) {{")
            out += ["    " + b for b in body]
        else:
            out.append("/// (Its field initializers are RandomizedStory::new's; it has no constructor body.)")
            out.append(f"fn init_{snake(n)}(_s: &mut RandomizedStory) {{")
        out.append("}")
        out.append("")

    with open(OUT_FILE, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(out))
    print(f"{OUT_FILE}: {len(stories)} story classes, {len(concrete)} concrete")


if __name__ == "__main__":
    main()
