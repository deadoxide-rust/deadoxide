#!/usr/bin/env python3
"""Which Java methods the game's Lua calls, class by class, that the port's dispatch does not answer.

  sh tools/oracle.sh luaexpose      (the original's exposed list; once per game version)
  cargo build --release -p zomboid-engine --bin pz-dump && target/release/pz-dump luaapi > target/oracle/luaapi.txt
  python tools/lua_api_missing.py [--tsv PATH] [--in <part of the Lua path>]

Unlike tools/measure_lua_api.mjs (names only), this one guesses the class of `x` in `x:name(`: from what the local was
assigned (Java return types, `javap` of the jar), from `for`/`get(i)` over typed lists, from `instanceof` tests, and
from the usual names of the game's own scripts (`playerObj`, `vehicle`, `square`...). A call whose receiver stays
unknown is reported as `?` with every class that has the method and lacks it in the port.
"""
import collections, pathlib, re, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
game = root.parent
argv = sys.argv[1:]


def arg(name):
    return argv[argv.index(name) + 1] if name in argv else None


exposed = (root / "target/oracle/luaexpose.txt").read_text(encoding="utf-8").splitlines()
written = set((root / "target/oracle/luaapi.txt").read_text(encoding="utf-8").split("\n"))
written = {w.strip() for w in written}

# --- the original's API
methods, supers, simple, statics, globals_ = collections.defaultdict(set), {}, {}, collections.defaultdict(set), set()
of_name = collections.defaultdict(set)
static_owner = {}
for line in exposed:
    if line.startswith("M "):
        _, c, m, *_ = line.split(" ")
        methods[c].add(m)
        of_name[m].add(c)
    elif line.startswith("C "):
        _, c, sup, ifs, _k = line.split(" ")
        supers[c] = [sup] + [i for i in ifs.split(",") if i != "-"]
    elif (m := re.match(r'T _G "(\w+)" (?:invoker|multi)', line)):
        globals_.add(m[1])
    elif (m := re.match(r'T _G\.([\w.]+) "class" class (\S+)', line)):
        static_owner.setdefault(m[1], m[2])
    elif (m := re.match(r'T _G\.([\w.]+) "(\w+)" (?:invoker|multi)', line)):
        statics[m[1]].add(m[2])
for g, c in static_owner.items():
    if "." not in g:
        simple[g] = c


def all_supers(c):
    out, todo = [], [c]
    while todo:
        x = todo.pop(0)
        if x in out:
            continue
        out.append(x)
        todo += supers.get(x, [])
    return out


subs = collections.defaultdict(set)
for c in list(supers):
    for s in all_supers(c)[1:]:
        subs[s].add(c)

# --- Java return types
javap = root / "target/oracle/javap.txt"
if not javap.exists():
    names, out = sorted(supers), []
    for i in range(0, len(names), 150):
        out.append(subprocess.run(["javap", "-public", "-cp", str(game / "projectzomboid.jar"), *names[i : i + 150]],
                                  capture_output=True, text=True).stdout)
    javap.write_text("".join(out), encoding="utf-8")
returns = {}
cur = None
for line in javap.read_text(encoding="utf-8", errors="replace").splitlines():
    if (m := re.match(r"public .*?(?:class|interface|enum) ([\w.$]+)", line)):
        cur = m[1]
        if (e := re.search(r" extends ([\w.$]+)", line)) and cur not in supers:
            supers[cur] = [e[1]]
    elif (m := re.match(r"  public (?:(?:static|final|abstract|synchronized|native|default) )*(?:<.*?> )?(\S.*?) (\w+)\(", line)):
        returns.setdefault((cur, m[2]), m[1])


def norm(t):
    """A Java type -> (class, element class)"""
    if not t or t in ("void", "int", "float", "boolean", "double", "long", "short", "byte", "char"):
        return ("!" + t, None) if t else None
    m = re.match(r"([\w.$]+)(?:<(.*)>)?$", t)
    if not m:
        return None
    el = m[2].split(",")[-1].strip().replace("? extends ", "") if m[2] else None
    if el and "<" in el:
        el = None
    return (m[1], el)


def ret_type(c, name):
    for s in all_supers(c[0]):
        if (s, name) in returns:
            t = norm(returns[(s, name)])
            if t and t[0] in ("E", "T", "V", "java.lang.Object") and c[1] and name in ("get", "remove", "next", "getFirst", "getLast", "peek", "pop"):
                return norm(c[1])
            if t and re.fullmatch(r"[A-Z]", t[0]):
                return None
            return t
    return None


P = "zombie.characters.IsoPlayer"
NAMES = {
    "zombie.characters.IsoPlayer": "character player playerobj chr isoplayer playerchar otherplayer _player _character char playercharacter",
    "zombie.vehicles.BaseVehicle": "vehicle _vehicle trailer basevehicle vehicle2 vehicle1",
    "zombie.vehicles.VehiclePart": "part vehiclepart",
    "zombie.iso.IsoGridSquare": "square sq gridsquare gs _square squ playersquare currentsquare isogridsquare _sq",
    "zombie.inventory.InventoryItem": "item inventoryitem _item fooditem weaponitem olditem newitem",
    "zombie.inventory.ItemContainer": "container inventory playerinv inv srccontainer destcontainer itemcontainer playerinventory",
    "zombie.iso.IsoObject": "object isoobject obj worldobject isoobj",
    "zombie.characters.animals.IsoAnimal": "animal isoanimal animalobj",
    "zombie.inventory.types.HandWeapon": "weapon handweapon gun",
    "zombie.entity.components.fluids.FluidContainer": "fluidcontainer",
    "zombie.characters.BodyDamage.BodyDamage": "bodydamage",
    "zombie.characters.BodyDamage.BodyPart": "bodypart",
    "zombie.iso.objects.IsoGenerator": "generator",
    "zombie.iso.objects.IsoStove": "stove",
    "zombie.iso.objects.IsoDeadBody": "deadbody corpse",
    "zombie.iso.objects.IsoTree": "tree",
    "zombie.iso.objects.IsoWindow": "window",
    "zombie.iso.objects.IsoDoor": "door",
    "zombie.iso.objects.IsoFireplace": "fireplace",
    "zombie.iso.objects.IsoBarbecue": "bbq barbecue",
    "zombie.iso.objects.IsoFeedingTrough": "trough feedingtrough",
    "zombie.iso.objects.IsoHutch": "hutch",
    "zombie.iso.IsoCell": "cell",
    "zombie.scripting.entity.components.crafting.CraftRecipe": "recipe craftrecipe",
    "zombie.entity.components.crafting.CraftLogic": "craftlogic",
    "zombie.ui.TextManager": "textmanager",
    "zombie.radio.devices.DeviceData": "devicedata",
    "zombie.core.textures.Texture": "texture tex",
    "zombie.characters.animals.AnimalData": "animaldata",
    "zombie.characters.SurvivorDesc": "desc survivordesc",
    "zombie.inventory.types.Clothing": "clothing",
    "zombie.inventory.types.Food": "food",
    "zombie.iso.areas.DesignationZoneAnimal": "zone",
    "zombie.iso.sprite.IsoSprite": "sprite",
    "zombie.core.properties.PropertyContainer": "props",
    "zombie.vehicles.VehicleDoor": "door_",
    "zombie.util.list.PZArrayList": "_",
}
BY_NAME = {n: c for c, l in NAMES.items() for n in l.split()}
GLOBAL_T = {}
for (c, n), t in list(returns.items()):
    if c == "zombie.Lua.LuaManager$GlobalObject":
        GLOBAL_T[n] = norm(t)
if not GLOBAL_T:  # not in the exposed list: ask for it
    t = subprocess.run(["javap", "-public", "-cp", str(game / "projectzomboid.jar"), "zombie.Lua.LuaManager$GlobalObject"],
                       capture_output=True, text=True).stdout
    for m in re.finditer(r"  public static (?:<.*?> )?(\S.*?) (\w+)\(", t):
        GLOBAL_T.setdefault(m[2], norm(m[1]))
# overloads whose first form javap lists returns something less useful
GLOBAL_T["getSpecificPlayer"] = GLOBAL_T["getPlayer"] = (P, None)

strip_re = re.compile(r"--\[(=*)\[.*?\]\1\]|--[^\n]*|\"(?:\\.|[^\"\\\n])*\"|'(?:\\.|[^'\\\n])*'|\[(=*)\[.*?\]\2\]", re.S)


def strip(s):
    def f(m):
        t = m[0]
        if t.startswith("--"):
            return "\n" * t.count("\n")
        if re.fullmatch(r"[\"'][\w.]{1,40}[\"']", t):
            return '"' + t[1:-1] + '"'
        return '""'

    return strip_re.sub(f, s)


files = [(str(f.relative_to(game / "media/lua")).replace("\\", "/"), strip(f.read_text(encoding="utf-8", errors="replace")))
         for f in sorted((game / "media/lua").rglob("*.lua"))]
lua_defined = set()
lua_globals = set()
for _, t in files:
    lua_defined |= set(re.findall(r"\bfunction\s+[\w.]+[.:](\w+)\s*\(", t)) | set(re.findall(r"[\w\]]\.(\w+)\s*=\s*function\b", t))
    lua_globals |= set(re.findall(r"(?m)^\s*function\s+(\w+)\s*\(", t))
    lua_globals |= set(re.findall(r"(?m)^(\w+)\s*=\s*(?!=)", t))
lua_globals -= globals_

TOK = re.compile(r'"[^"\n]*"|\w+|\.\.|[^\s\w]')


def balance(toks, i):
    """toks[i] opens a bracket: the index after its close"""
    d = 0
    while i < len(toks):
        if toks[i] in "([{":
            d += 1
        elif toks[i] in ")]}":
            d -= 1
            if d == 0:
                return i + 1
        i += 1
    return i


calls = collections.defaultdict(lambda: collections.Counter())
KEYW = set("and break do else elseif end false for function if in local nil not or repeat return then true until while".split())
SELFISH = re.compile(r"^(IS|Mechanic|MO|S|C)[A-Z]")


def name_type(n):
    c = BY_NAME.get(n.lower())
    return (c, None) if c else None


for path, text in files:
    if arg("--in") and arg("--in") not in path:
        continue
    toks = TOK.findall(text)
    env = [{}]
    fields = {}
    depth_kinds = []
    i, n = 0, len(toks)

    def lookup(v):
        for e in reversed(env):
            if v in e:
                return e[v]
        return "none"

    def expr(i):
        """The type of the prefix expression that starts at toks[i], and the index after it. Records its calls."""
        t = toks[i]
        typ = None
        if t == "(":
            j = i + 1
            typ, j2 = expr(j) if j < n and (re.match(r"[A-Za-z_(]", toks[j])) and toks[j] not in KEYW else (None, j)
            end = balance(toks, i)
            scan(j2, end - 1)
            i = end
            if j2 != end - 1:
                typ = None
        else:
            i += 1
            v = lookup(t)
            is_local = v != "none"
            if i < n and toks[i] == "(" and not is_local:
                if t in globals_ and t not in lua_globals:
                    calls[("G", "_G", t)][path] += 1
                    typ = GLOBAL_T.get(t)
                end = balance(toks, i)
                scan(i + 1, end - 1)
                i = end
            elif t in simple and not is_local:
                g = t
                while i + 1 < n and toks[i] == "." and g + "." + toks[i + 1] in static_owner:
                    g += "." + toks[i + 1]
                    i += 2
                c = static_owner[g]
                if i + 2 < n and toks[i] == "." and toks[i + 2] == "(" and toks[i + 1] in statics[g]:
                    calls[("S", c, toks[i + 1])][path] += 1
                    typ = (c, None) if toks[i + 1] == "new" else norm(returns.get((c, toks[i + 1])))
                    end = balance(toks, i + 2)
                    scan(i + 3, end - 1)
                    i = end
                elif i + 1 < n and toks[i] == "." and re.match(r"[A-Za-z_]", toks[i + 1]):
                    typ = (c, None) if toks[i + 1] in ("instance", "INSTANCE") else None
                    i += 2
            else:
                typ = v if is_local and v else name_type(t) if t != "self" else ("self", None)
        while i < n:
            if toks[i] == "." and i + 1 < n and re.match(r"[A-Za-z_]", toks[i + 1]):
                f = toks[i + 1]
                i += 2
                if i < n and toks[i] == "(":
                    typ = None
                    end = balance(toks, i)
                    scan(i + 1, end - 1)
                    i = end
                else:
                    typ = fields.get(f) or name_type(f)
            elif toks[i] == ":" and i + 2 < n and re.match(r"[A-Za-z_]", toks[i + 1]) and toks[i + 2] in ("(", '""', "{"):
                m = toks[i + 1]
                if typ and typ[0] in methods:
                    c = typ[0]
                    if m in methods[c]:
                        calls[("M", c, m)][path] += 1
                    else:
                        have = [s for s in subs[c] if m in methods[s]]
                        if have:
                            # the topmost subclasses that have it
                            top = [s for s in have if not any(x in have for x in all_supers(s)[1:])]
                            for s in top:
                                calls[("M", s, m)][path] += 1
                        elif m in of_name and m not in lua_defined:
                            calls[("M?", "?", m)][path] += 1
                    typ = ret_type(typ, m) if m in methods[c] else next((ret_type((s, None), m) for s in subs[c] if m in methods[s]), None)
                else:
                    if m in of_name and not (typ and typ[0] == "self") and m not in lua_defined:
                        own = of_name[m]
                        roots = [s for s in own if not any(x in own for x in all_supers(s)[1:])]
                        if len(roots) == 1 and roots[0] != "java.lang.Object":
                            calls[("M", roots[0], m)][path] += 1
                            typ = ret_type((roots[0], None), m)
                        else:
                            calls[("M?", "?", m)][path] += 1
                            typ = None
                    elif m in of_name and not (typ and typ[0] == "self"):
                        calls[("L?", "?", m)][path] += 1
                        typ = None
                    else:
                        typ = None
                if toks[i + 2] == "(":
                    end = balance(toks, i + 2)
                    scan(i + 3, end - 1)
                    i = end
                else:
                    i += 3
            elif toks[i] == "[":
                end = balance(toks, i)
                scan(i + 1, end - 1)
                i = end
                typ = None
            elif toks[i] == "(":
                end = balance(toks, i)
                scan(i + 1, end - 1)
                i = end
                typ = None
            else:
                break
        return typ, i

    def scan(i, end):
        while i < end:
            t = toks[i]
            if t == "function":
                env.append({})
                i += 1
                while i < end and toks[i] != "(":
                    i += 1
                j = balance(toks, i)
                for p in toks[i + 1 : j - 1]:
                    if re.match(r"[A-Za-z_]", p):
                        env[-1][p] = name_type(p)
                i = j
            elif t == "local" and i + 1 < end and toks[i + 1] != "function":
                names = []
                i += 1
                while i < end and re.match(r"[A-Za-z_]", toks[i]):
                    names.append(toks[i])
                    i += 1
                    if i < end and toks[i] == ",":
                        i += 1
                    else:
                        break
                if i < end and toks[i] == "=" and i + 1 < end and re.match(r"[A-Za-z_(]", toks[i + 1]) and toks[i + 1] not in KEYW:
                    typ, i = expr(i + 1)
                    after = toks[i] if i < end else ""
                    if after in ("..", "+", "-", "*", "/", "<", ">", "=", "~", "%", "and"):
                        typ = None
                    env[-1][names[0]] = typ or name_type(names[0])
                    for x in names[1:]:
                        env[-1][x] = name_type(x)
                else:
                    for x in names:
                        env[-1][x] = name_type(x)
            elif re.match(r"[A-Za-z_]", t) and t not in KEYW:
                if t == "instanceof" and i + 4 < end and toks[i + 1] == "(" and toks[i + 3] == "," and toks[i + 4].startswith('"'):
                    c = simple.get(toks[i + 4][1:-1])
                    calls[("G", "_G", "instanceof")][path] += 1
                    if c and re.match(r"[A-Za-z_]", toks[i + 2]) and lookup(toks[i + 2]) != "none":
                        for e in reversed(env):
                            if toks[i + 2] in e:
                                e[toks[i + 2]] = (c, None)
                                break
                    i += 6
                    continue
                start = i
                typ, i = expr(i)
                if i < end and toks[i] == "=" and i + 1 < end and toks[i + 1] != "=" and (toks[i - 1] not in ("=", "~", "<", ">")):
                    lhs = toks[start:i]
                    if re.match(r"[A-Za-z_(]", toks[i + 1]) and toks[i + 1] not in KEYW:
                        typ, i = expr(i + 1)
                        if i < end and toks[i] in ("..", "+", "-", "*", "/", "<", ">", "and"):
                            typ = None
                        if typ and len(lhs) == 1 and lookup(lhs[0]) != "none":
                            for e in reversed(env):
                                if lhs[0] in e:
                                    e[lhs[0]] = typ
                                    break
                        elif typ and len(lhs) >= 3 and lhs[0] in ("self", "o") and len(lhs) == 3 and typ[0] != "self":
                            fields[lhs[2]] = typ
                    else:
                        i += 1
                elif i == start:
                    i += 1
            else:
                i += 1

    sys.setrecursionlimit(20000)
    scan(0, n)


def debug_only(p):
    return bool(re.search(r"DebugUIs|/Tests?/|Debug|/AdminPanel|/Tutorial/|Tests/", p))


ORDER = "client server shared".split()
rows = []
ok = n_missing = 0
for (kind, c, m), where in calls.items():
    if kind == "G":
        good = f"G {m}" in written
        lacking = []
    elif kind == "S":
        good = f"S {c} {m}" in written
        lacking = []
    elif kind == "M":
        good = f"M {c} {m}" in written
        lacking = sorted(s for s in subs[c] if m in methods[s] and f"M {s} {m}" not in written)
    else:
        own = of_name[m]
        lacking = sorted(s for s in own if f"M {s} {m}" not in written)
        good = len(lacking) < len(own)
    play = {p: k for p, k in where.items() if not debug_only(p)}
    rows.append((kind, c, m, good, sum(play.values()), sum(where.values()), lacking, sorted(where, key=lambda p: (debug_only(p), -where[p]))))
rows.sort(key=lambda r: (-r[4], -r[5], r[1], r[2]))
out = arg("--tsv") or str(root / "target/oracle/missing.tsv")
with open(out, "w", encoding="utf-8", newline="\n") as f:
    for kind, c, m, good, play, total, lacking, where in rows:
        f.write("\t".join([kind, c, m, "ok" if good else "--", str(play), str(total), ",".join(lacking), ";".join(where)]) + "\n")
for k in ("G", "S", "M", "M?", "L?"):
    r = [x for x in rows if x[0] == k]
    b = [x for x in r if not x[3]]
    print(k, "called", len(r), "missing", len(b), "of them in play", sum(1 for x in b if x[4]))
