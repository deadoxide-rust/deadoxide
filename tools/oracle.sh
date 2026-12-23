#!/bin/sh
# Differential check of the direct port: run a Java probe on the ORIGINAL jar and `pz-dump` on the Rust port over the
# same install, and compare the two outputs byte for byte. Nothing game-derived is committed; only sha256 of the
# oracle output is kept in tests/golden/engine/<case>.sha256 so `cargo test` can check the port without Java.
#   sh tools/oracle.sh            all cases
#   sh tools/oracle.sh tiledefs   one case
#   PZ_ROOT=/path/to/game sh tools/oracle.sh tiledefs   separate game directory
cd "$(dirname "$0")/.." || exit 2
if [ -x "$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/cargo" ]; then
  export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"
else
  export PATH="$HOME/.cargo/bin:$PATH"
fi
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) IS_WIN=1; CP_SEP=";" ;;
  *) IS_WIN=0; CP_SEP=":" ;;
esac
npath() {
  if [ "$IS_WIN" = 1 ]; then cygpath -m "$1"; else printf '%s\n' "$1"; fi
}
sha256_of() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    sha256sum "$1" | cut -d' ' -f1 | sed 's/^\\//'
  fi
}
ROOT=$(npath "$(cd "${PZ_ROOT:-${PZ_GAME_ROOT:-..}}" && pwd)") || exit 2
HERE=$(npath "$(pwd)")
SAVE=$(npath "${PZ_PROFILE_SAVE:-$HERE/profile/Saves/Sandbox/2026-11-07_22-34-13}")
# Prefer a JDK 25+ javac/java (needed for --release 25 probes and the 42.21.0 jar).
JAVAC=${JAVAC:-javac}
JAVA=${JAVA:-java}
if [ "$IS_WIN" = 1 ] && ! "$JAVAC" --release 25 -version >/dev/null 2>&1; then
  for d in "/c/Program Files/Eclipse Adoptium"/jdk-25*/bin "/c/Program Files/Java"/jdk-25*/bin "/c/Program Files/Microsoft"/jdk-25*/bin; do
    if [ -x "$d/javac.exe" ] && [ -x "$d/java.exe" ]; then
      JAVAC="$d/javac.exe"; JAVA="$d/java.exe"; break
    fi
  done
fi
LF='
'
run_java() {
  if [ "$IS_WIN" = 1 ]; then
    "$JAVA" -Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8 "-Dline.separator=$LF" "$@"
  else
    "$JAVA" "$@"
  fi
}
mkdir -p target/oracle target/original-probe tests/golden/engine
cargo build -q --release -p zomboid-engine || exit 1
fail=0
# JDK 26+ recognizes this option; JDK 25 rejects it. Preserve the opt-in
# where available without preventing the older runtime from starting probes.
java_with_final_field_mutation() {
  if "$JAVA" --enable-final-field-mutation=ALL-UNNAMED -version >/dev/null 2>&1; then
    run_java --enable-final-field-mutation=ALL-UNNAMED "$@"
  else
    run_java "$@"
  fi
}
# case <name> <ProbeClass> [probe args...]   (pz-dump gets: <name> <root> [args...])
run_case() {
  name=$1; probe=$2; shift 2
  "$JAVAC" -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  (cd "$ROOT" && run_java -cp "$HERE/target/original-probe${CP_SEP}projectzomboid.jar" "$probe" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (java probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256_of target/oracle/$name.java.txt >tests/golden/engine/$name.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# jre_case <name> <ProbeClass> [probe args...]: like run_case, on the game's own bundled JRE (the JDK library
# behaviour the game really has: UTF-8 decoding, Double.parseDouble), the probe compiled for it.
if [ -z "${PZ_JRE:-}" ]; then
  if [ "$IS_WIN" = 1 ] && [ -x "$ROOT/jre64/bin/java.exe" ]; then
    PZ_JRE="$ROOT/jre64/bin/java.exe"
  elif [ -x "$ROOT/jre64/bin/java" ]; then
    PZ_JRE="$ROOT/jre64/bin/java"
  fi
fi
PZ_JRE=${PZ_JRE:-"$HOME/Library/Application Support/Steam/steamapps/common/ProjectZomboid/Project Zomboid.app/Contents/PlugIns/jre-$( [ "$(uname -m)" = arm64 ] && echo aarch64 || echo x86_64 )/Contents/Home/bin/java"}
jre_case() {
  name=$1; probe=$2; shift 2
  [ -x "$PZ_JRE" ] || { echo "FAIL $name: no game JRE at $PZ_JRE (set PZ_JRE)"; fail=1; return; }
  "$JAVAC" -nowarn --release 25 -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe-jre "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  if [ "$IS_WIN" = 1 ]; then
    run_jre() { "$PZ_JRE" -Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8 "-Dline.separator=$LF" "$@"; }
  else
    run_jre() { "$PZ_JRE" "$@"; }
  fi
  (cd "$ROOT" && run_jre -cp "$HERE/target/original-probe-jre${CP_SEP}projectzomboid.jar" "$probe" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (java probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256_of target/oracle/$name.java.txt >tests/golden/engine/$name.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# server_case <name> <ProbeClass> [args...]: the probe runs INSIDE the fully booted original (ServerHarness.java): a
# headless dedicated server from the pinned jar, natives for this OS from $PZ_NATIVES, fresh scratch cache dir, fixed seed.
# Prefer the native libraries beside the player's game jar (Linux/GOG/Windows installs),
# while preserving the macOS bundle fallback and explicit environment overrides.
if [ -z "${PZ_NATIVES:-}" ]; then
  if [ -d "$ROOT/natives" ]; then
    PZ_NATIVES="$ROOT/natives"
  elif [ "$IS_WIN" = 1 ]; then
    PZ_NATIVES="$ROOT"
  else
    PZ_NATIVES="$HOME/Library/Application Support/Steam/steamapps/common/ProjectZomboid/Project Zomboid.app/Contents/Java"
  fi
fi
PZ_NATIVES=$(npath "$PZ_NATIVES")
server_case() {
  name=$1; probe=$2; shift 2
  [ -d "$PZ_NATIVES" ] || { echo "FAIL $name: no natives in $PZ_NATIVES (set PZ_NATIVES)"; fail=1; return; }
  "$JAVAC" -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe tests/original_probe/ServerHarness.java "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  (cd "$ROOT" && java_with_final_field_mutation -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe${CP_SEP}projectzomboid.jar" "$probe" "$HERE/target/oracle/pz-oracle-$name" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { echo "FAIL $name (server probe): Java stack trace and recent logs:"; tail -n 40 "target/oracle/$name.java.err"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256_of target/oracle/$name.java.txt >tests/golden/engine/$name.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# server_case_x86 <name> <ProbeClass> [args...]: like server_case, on the game's bundled x86_64 JRE with the x86_64 slice
# of its natives (under Rosetta on an arm64 Mac). The port follows the x86-64 build of `libjassimp`: on arm64 some
# rotation keys of the animation clips are one ulp off, which a turning zombie passes on to its look angle.
if [ -z "${PZ_JRE_X86:-}" ]; then
  if [ "$IS_WIN" = 1 ] && [ -x "$ROOT/jre64/bin/java.exe" ]; then
    PZ_JRE_X86="$ROOT/jre64/bin/java.exe"
  elif [ "$(uname -m)" = x86_64 ] && [ -x "$ROOT/jre64/bin/java" ]; then
    PZ_JRE_X86="$ROOT/jre64/bin/java"
  fi
fi
PZ_JRE_X86=${PZ_JRE_X86:-"$HOME/Library/Application Support/Steam/steamapps/common/ProjectZomboid/Project Zomboid.app/Contents/PlugIns/jre-x86_64/Contents/Home/bin/java"}
server_case_x86() {
  name=$1; probe=$2; shift 2
  [ -d "$PZ_NATIVES" ] && [ -x "$PZ_JRE_X86" ] || { echo "FAIL $name: no natives or x86_64 JRE (set PZ_NATIVES, PZ_JRE_X86)"; fail=1; return; }
  "$JAVAC" -nowarn --release 25 -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe-x86 tests/original_probe/ServerHarness.java "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  if [ "$(uname -m)" = arm64 ]; then
    run_x86() { arch -x86_64 "$PZ_JRE_X86" "$@"; }
  elif [ "$IS_WIN" = 1 ]; then
    run_x86() { "$PZ_JRE_X86" -Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8 "-Dline.separator=$LF" "$@"; }
  else
    run_x86() { "$PZ_JRE_X86" "$@"; }
  fi
  (cd "$ROOT" && run_x86 -Djava.awt.headless=true --enable-native-access=ALL-UNNAMED -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe-x86${CP_SEP}projectzomboid.jar" "$probe" "$HERE/target/oracle/pz-oracle-$name" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { grep -n 'ORACLE\|Exception' target/oracle/$name.java.err | tail -5; echo "FAIL $name (server probe, x86_64)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256_of target/oracle/$name.java.txt >tests/golden/engine/$name.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# game_case <name> <ProbeClass> [args...]: the probe runs parts of the ORIGINAL game standalone (no server): the pinned
# jar with this OS's natives, from the game root; its first argument is a fresh scratch cache dir, then the args.
# A probe may use another probe's code (javac finds it in tests/original_probe).
game_case() {
  name=$1; probe=$2; shift 2
  [ -d "$PZ_NATIVES" ] || { echo "FAIL $name: no natives in $PZ_NATIVES (set PZ_NATIVES)"; fail=1; return; }
  "$JAVAC" -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  scratch="$HERE/target/oracle/pz-oracle-$name"; rm -rf "$scratch"
  (cd "$ROOT" && java_with_final_field_mutation -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe${CP_SEP}projectzomboid.jar" "$probe" "$scratch" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (game probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$scratch" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256_of target/oracle/$name.java.txt >tests/golden/engine/$name.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# game_measure <name> <ProbeClass> [args...]: a game probe whose output is input data for a generator (no Rust side).
game_measure() {
  name=$1; probe=$2; shift 2
  "$JAVAC" -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  scratch="$HERE/target/oracle/pz-oracle-$name"; rm -rf "$scratch"
  (cd "$ROOT" && java_with_final_field_mutation -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe${CP_SEP}projectzomboid.jar" "$probe" "$scratch" "$@" >"$HERE/target/oracle/$name.txt" 2>"$HERE/target/oracle/$name.err") \
    || { tail -5 target/oracle/$name.err; echo "FAIL $name (game probe)"; fail=1; return; }
  echo "MEASURED $name: target/oracle/$name.txt ($(wc -l <target/oracle/$name.txt | tr -d ' ') lines)"
}
# ai_case <name> <ProbeClass> [args...]: the probe calls the game's NATIVE assimp (libjassimp through jassimp.Jassimp). The
# x86-64 slice of the library is the reference (the arm64 slice contracts multiply-add and differs in the last bit of
# some rotation keys): on an arm64 Mac the x86-64 JRE of the game bundle runs the probe under Rosetta (PZ_JRE_X86).
ai_case() {
  name=$1; probe=$2; shift 2
  [ -d "$PZ_NATIVES" ] || { echo "FAIL $name: no natives in $PZ_NATIVES (set PZ_NATIVES)"; fail=1; return; }
  [ -x "$PZ_JRE_X86" ] || { echo "FAIL $name: no x86-64 JRE at $PZ_JRE_X86 (set PZ_JRE_X86)"; fail=1; return; }
  "$JAVAC" -nowarn --release 25 -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe-jre "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  if [ "$(uname -m)" = arm64 ]; then
    run_x86() { arch -x86_64 "$PZ_JRE_X86" "$@"; }
  elif [ "$IS_WIN" = 1 ]; then
    run_x86() { "$PZ_JRE_X86" -Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8 "-Dline.separator=$LF" "$@"; }
  else
    run_x86() { "$PZ_JRE_X86" "$@"; }
  fi
  (cd "$ROOT" && run_x86 --enable-native-access=ALL-UNNAMED -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe-jre${CP_SEP}projectzomboid.jar" "$probe" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (assimp probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256_of target/oracle/$name.java.txt >tests/golden/engine/$name.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
want=${1:-all}
sel() { [ "$want" = all ] || [ "$want" = "$1" ]; }
sel tiledefs && run_case tiledefs TileDefsProbe
# every media/fonts/**/*.fnt (and media/*.fnt) through AngelCodeFont, and TextManager.Init per language and font size
sel fonts && game_case fonts FontsProbe
sel sandbox && run_case sandbox SandboxProbe "$SAVE/map_sand.bin"
sel lotheaders && run_case lotheaders LotHeadersProbe "Muldraugh, KY"
sel worlddictionary && run_case worlddictionary WorldDictionaryProbe "$SAVE/WorldDictionary.bin"
sel lotpack && run_case lotpack LotPackProbe "Muldraugh, KY" 30 43 34 47
# the whole map (4.2 GB of lotpacks, minutes): sh tools/oracle.sh lotpack-all
[ "$want" = lotpack-all ] && run_case lotpack LotPackProbe "Muldraugh, KY" 0 0 99 99
sel metagrid && server_case metagrid MetaGridProbe "Muldraugh, KY" 30 43 34 47
# not in the default run until it matches (first gap: one Rand draw for crafted_01_29, a water-collector entity)
sel chunkobjects && server_case chunkobjects ChunkObjectsProbe 1036 1460 1039 1463
# a whole cell (1,024 chunks): sh tools/oracle.sh chunkobjects-cell
[ "$want" = chunkobjects-cell ] && server_case chunkobjects ChunkObjectsProbe 1024 1440 1055 1471
sel collide && server_case collide CollideProbe 1036 1460 1039 1463
sel entitysprites && server_case entitysprites EntitySpritesProbe
sel specialcollide && server_case specialcollide SpecialCollideProbe 129 182
sel basements && server_case basements BasementsProbe 30 43 34 47
# every chunk of the isolated profile's save, loaded by the original server and by the port
sel chunksave && server_case chunksave ChunkSaveProbe "$SAVE"
# the save's basements (map_basements.bin, seeded into the server's save) and map_meta.bin, read by IsoMetaGrid.load
sel mapmeta && server_case mapmeta MapMetaProbe "$SAVE"
# the save's zones (map_zone.bin) read by IsoMetaGrid.loadZone into the booted world's meta grid
sel mapzone && server_case mapzone MapZoneProbe "$SAVE"
# the same plus the outline of every wide polyline zone (native ClipperOffset + the Clipper64 union, ported Clipper2)
sel zoneoutlines && server_case zoneoutlines MapZoneProbe "$SAVE" outlines
# the same plus Zone.getTotalArea of every zone: the native Clipper union and earcut triangles of polygons and outlines
sel zonetriangles && server_case zonetriangles MapZoneProbe "$SAVE" triangles
# the save's metagrid/metacell_*.bin (IsoMetaCell.load) and map_animals.bin (IsoMetaGrid.loadAnimalZones)
sel animalzones && server_case animalzones AnimalZonesProbe "$SAVE"
# the save's map_t.bin (GameTime.load with ClimateManager.load) as a single-player game reads it
sel gametime && server_case gametime GameTimeProbe "$SAVE"
# the original ClimateManager (with ClimateValues, ClimateForecaster, WeatherPeriod, ThunderStorm) stepped over simulated days
# inside the booted dedicated server; scenarios seed:year:month:day:hour:days[:options]: a summer week; spring storms with
# running thunder clouds; a winter blizzard; a tropical storm; then the sandbox options (Rain, ClimateCycle, FogCycle,
# DayNightCycle) and the game modes that change the weather
sel climate && server_case climate ClimateProbe 1984:1993:6:8:9.0:6 12:1995:2:10:6.0:4 8:1995:0:10:6.0:4 8:1995:5:5:6.0:5 \
  "5:1995:1:3:6.0:2:climate=6,fog=1" "5:1995:4:3:6.0:2:climate=3,fog=3,rain=5" "5:1995:4:3:6.0:2:climate=2,fog=2,rain=1" \
  "5:1995:5:3:6.0:2:climate=5" "5:1995:10:3:6.0:5:mode=Winter is Coming" "5:1995:5:3:6.0:3:mode=The Descending Fog" \
  "5:1995:7:3:6.0:2:mode=A Storm is Coming" "5:1995:5:3:6.0:1:daynight=2" "5:1995:5:3:6.0:1:daynight=3"
# the original erosion system (ErosionMain with ErosionWorld, the eight categories, ErosionObj*, ErosionIceQueen, ErosionSeason)
# run by the booted server over chunks of the real map: chunk load, LoadGridsquare/ChunkLoaded, then simulated days of 144
# EveryTenMinutes; scenarios x1,y1,x2,y2:year:month:day:days:dumps[:options] (chunk coordinates; month and day 0-based; dump days
# separated by "/"; options speed, edays, apo, temp = the sandbox ErosionSpeed, ErosionDays, TimeSinceApo, Temperature, and
# keep=1 = start from the erosion.ini the previous scenario wrote): the load of a small stretch of Rosewood; a winter into
# spring over the same; the flowerbeds' chunks and a town through spring into summer; default options over 400 days; every
# option; and a chain that reads the ini back
sel erosion && server_case erosion ErosionProbe \
  "1033,1457,1038,1462:1993:6:8:0:0:speed=1" \
  "1033,1457,1038,1462:1993:9:20:200:40/80/120/160/200:speed=1" \
  "1017,1418,1020,1421:1993:3:10:100:20/50/100:speed=1" \
  "1327,1285,1332,1290:1993:3:10:100:20/50/100:speed=1" \
  "1034,1458,1036,1460:1993:6:8:400:100/200/300/400" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:speed=2" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:speed=4" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:speed=5" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:edays=30" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:edays=-1" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:apo=7" \
  "1034,1458,1036,1460:1993:6:8:20:0/20:apo=13,speed=5" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:temp=1" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:temp=2" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:temp=4" \
  "1034,1458,1036,1460:1993:6:8:40:0/40:temp=5" \
  "1034,1458,1036,1460:1993:6:8:3:0/3:speed=1" \
  "1034,1458,1036,1460:1993:6:11:4:0/4:speed=5,keep=1" \
  "1034,1458,1036,1460:1994:0:1:2:2:speed=3,apo=5,temp=1,keep=1"
# the original zombie.characters.IsoZombie, constructed headless inside the booted server over a fixed lore preset (the
# probe sets every ZombieLore option itself, so the server's own preset does not matter): scenarios seed:count:ticks[:Key=value,..]
# (the global Rand = java.util.Random(seed) with its draw counter at 0, OutfitRNG seeded likewise, Key = a ZombieLore option's
# name). Per zombie: the draw counter, the descriptor (names from the game's own name lists and translations), health,
# direction, palette, tints, the lore stats and speed, walk type, blood. The speed, strength, cognition, memory, sight, hearing
# and crawl-under-vehicle options each in every branch. A scenario with ticks > 0 makes ONE zombie, puts it alone on the square
# (8280, 11670, 0) of the loaded chunks 1034..1035 x 1458..1459 and runs preupdate/update/postupdate that many times (no
# player, no sound, no other zombie): the first state entry, the per-tick draw, the timers and the idle wander events
sel zombie && server_case zombie ZombieProbe \
  "12345:40:0" "1:40:0:Speed=4,SprinterPercentage=50" "2:30:0:Speed=1" "3:30:0:Speed=3" \
  "4:30:0:Speed=4,SprinterPercentage=0,Strength=4,Cognition=4,DoorOpeningPercentage=50" \
  "5:30:0:Memory=5,Sight=4,Hearing=4,CrawlUnderVehicle=2" \
  "6:30:0:Memory=6,Sight=5,Hearing=5,CrawlUnderVehicle=7,Strength=1,Cognition=1" \
  "7:30:0:Strength=3,Memory=1,CrawlUnderVehicle=1,Speed=4,SprinterPercentage=100" \
  "8:30:0:Memory=3,CrawlUnderVehicle=3,Sight=1,Hearing=3" "9:30:0:Memory=4,CrawlUnderVehicle=4,Sight=3,Hearing=1" \
  "10:30:0:CrawlUnderVehicle=6,Speed=2,Cognition=2" \
  "12345:1:9000" "1:1:12000" "2:1:9000:Speed=1" "3:1:9000:Speed=3" "4:1:6000:Speed=4" "5:1:15000" "6:1:9000" "7:1:9000" "8:1:9000"
# zombie.characters.action.ActionContext: the real context of an action group on a scripted owner, a seeded random walk
# over the variables and events its conditions test (state, child states, previous state, peekNextState, callbacks,
# canTransitionToState); the clip table of the human skeleton (clips); the real AdvancedAnimator (AnimLayer, LiveAnimNode,
# node selection, transitions, blends, track events) of an animation set on a scripted character, a seeded random walk over
# the variables its conditions read and the states (anim:<set>:<seed>:<ticks>[:state,..]), and the real zombie ticked alone
# with its ActionContext and animator (zanim:<seed>:<ticks>); see ActionContextProbe
sel actioncontext && server_case actioncontext ActionContextProbe \
  "ctx:zombie:11:4000" "ctx:zombie:12:4000" "ctx:zombie-crawler:13:3000" "ctx:player:14:6000" "ctx:player:15:6000" \
  "ctx:player-vehicle:16:3000" "ctx:rabbit:17:2000" "clips" \
  "zanim:12345:1200" "zanim:7:600" \
  "anim:zombie:51:1500" "anim:zombie:52:1500:idle,lunge,staggerback,staggerback-knockeddown,getup,getup-fromonback,getup-fromonfront,getup-fromsitting,walktoward,attack,hitreaction" \
  "anim:zombie-crawler:61:1200" \
  "anim:player:41:1500:idle,aim,aim-strafe,run,sprint,strafe,movement,melee,ext" "anim:player:43:1500" \
  "anim:player:45:1500:idle,movement,run,sprint,strafe,melee,actions,aim,aim-strafe,ext,sneak" "anim:player-vehicle:62:1200"
# the ORIGINAL zombie AI run headless in single-player mode (ZombieAiProbe: GameServer.server false, one player stand-in,
# zai:<seed>:<ticks>:<dx>:<dy>:<force|none>): the idle/face-target/lunge/attack/path-find/walk-toward states per tick with
# the animation variables, the draws and the angles; the first 24 scenarios end before the deferred (animation root) movement
# starts, the rest walk and lunge by it (E65a: keyframe root motion, collision, separate) and `zsq` prints the collide, path
# and vision matrices of the loaded squares
sel zombieai && server_case zombieai ZombieAiProbe \
  "zai:12345:200:0.6:0:force" "zai:1:60:0.6:0:force" "zai:2:60:0.6:0:force" "zai:3:60:0.6:0:force" \
  "zai:4:60:0.6:0:force" "zai:1:9:0:0.6:force" "zai:2:9:-0.6:0:force" "zai:3:9:0:-0.6:force" "zai:4:9:0.6:0.6:force" \
  "zai:5:9:2.0:0:force" "zai:6:9:0:2.0:force" "zai:7:9:-2.0:0:force" "zai:8:9:0:-2.0:force" "zai:9:9:3.0:0:force" \
  "zai:5:60:-1.0:-1.0:force" "zai:6:60:-2.0:2.0:force" "zai:12345:60:5.0:5.0:force" "zai:12345:2000:3.0:0:none" \
  "zai:7:2000:3.0:0:none" "zai:2:2000:3.0:0:none" "zai:12:2200:3.0:0:none" "zai:3:1389:3.0:0:none" \
  "zai:1:2269:3.0:0:none" "zai:9:1774:3.0:0:none" "zsq" \
  "zai:12345:200:2.0:0:force" "zai:1:200:0:2.0:force" "zai:2:200:-2.0:0:force" "zai:3:200:0:-2.0:force" \
  "zai:4:300:3.0:3.0:force" "zai:5:300:-3.0:1.0:force" "zai:12345:400:5.0:5.0:force" \
  "zai:3:3000:3.0:0:none" "zai:1:3000:3.0:0:none" "zai:9:3000:3.0:0:none" \
  "zai:6:300:-0.7:0:force" "zai:7:300:0.45:0.2:force" "zai:10:400:1.0:1.0:force" "zai:13:400:4.0:-3.0:force" \
  "zai:10:300:0.3:0.3:force" "zai:2:3000:3.0:0:none"
# the ORIGINAL zombie.pathfind in the booted server over real chunks of Rosewood (PathProbe): LineClearCollideMain, the
# vanilla PolygonalMap2.lineClearCollide/canStandAt of seeded random segments (lcc:<cx1>:<cy1>:<cx2>:<cy2>:<n>:<seed>, chunk
# rectangles plus a one-chunk ring; floors 0..2, the four collision flags, short/long/anywhere targets, centred or not)
sel pathfind && server_case pathfind PathProbe \
  "lcc:1033:1457:1038:1462:4000:7" "lcc:1008:1448:1015:1455:4000:11"
# the pathfinder's own cache in JAVA mode (PathfindNative.useNativeCode = false): zombie.pathfind.Square bits/cost/sloped
# surface of every square of two chunk rectangles (SquareUpdateTask.getBits via ChunkUpdateTask), and the high-level data
# (HLChunkLevel regions with their edge masks, staircases, sloped surfaces) of every chunk level
sel pathgraph && server_case pathgraph PathProbe \
  "pgraph:1033:1457:1038:1462" "pgraph:1008:1448:1015:1455"
# seeded path requests answered by the ORIGINAL Java PolygonalMap2 (HLAStar over chunk regions and staircases, VGAStar over
# squares, cleanPath, smoothPath for players, fixPathZ): zombie, crawler and player movers, random points and walkable squares
# (:sq) up to 24 squares and 2 levels apart; every node as Float.toString plus its flags
sel pathsearch && server_case pathsearch PathProbe \
  "psearch:1033:1457:1038:1462:100:7:zombie" "psearch:1033:1457:1038:1462:100:8:player" \
  "psearch:1033:1457:1038:1462:150:21:zombie:sq" "psearch:1033:1457:1038:1462:150:22:player:sq" \
  "psearch:1033:1457:1038:1462:100:23:crawler:sq" "psearch:1008:1448:1015:1455:150:24:player:sq" \
  "psearch:1008:1448:1015:1455:150:25:zombie:sq"
# the ORIGINAL IsoZombie.Hit run headless in the same single-player harness (zai:<seed>:<ticks>:<dx>:<dy>:hit<N>[,<M>...]
# [@<weapon>[@<damage split>[@c]]]; `c` = critical hit): at those ticks the player stand-in hits the zombie with a bat, axe,
# hunting knife, lead pipe or bare hands (E65b): the hit's draws (the item creation, the body part, processHit, the blood),
# the damage, StaggerBackState after a plain hit within reach, and after a critical hit ZombieFallDownState,
# ZombieOnGroundState and ZombieGetUpState (the reanimate timer), from several directions, with repeated hits
sel zombiehit && server_case zombiehit ZombieAiProbe \
  "zai:11:150:2.0:0:hit20@Base.BaseballBat@1.0" "zai:11:150:2.0:0:hit20@Base.Axe@1.0" \
  "zai:11:150:2.0:0:hit20@Base.HuntingKnife@1.0" "zai:11:150:2.0:0:hit20@Base.LeadPipe@1.0" \
  "zai:11:150:2.0:0:hit20@Base.BareHands@1.0" "zai:11:150:0.5:0:hit20@Base.BaseballBat@1.0" \
  "zai:11:150:0.5:0:hit20@Base.Axe@1.0" "zai:11:150:0.5:0:hit20@Base.HuntingKnife@1.0" \
  "zai:11:150:0.5:0:hit20@Base.LeadPipe@1.0" "zai:11:150:0.5:0:hit20@Base.BareHands@1.0" \
  "zai:12:150:2.0:0:hit20@Base.BaseballBat@1.0" "zai:12:150:2.0:0:hit20@Base.Axe@1.0" \
  "zai:12:150:2.0:0:hit20@Base.HuntingKnife@1.0" "zai:12:150:2.0:0:hit20@Base.LeadPipe@1.0" \
  "zai:12:150:2.0:0:hit20@Base.BareHands@1.0" "zai:12:150:0.5:0:hit20@Base.BaseballBat@1.0" \
  "zai:12:150:0.5:0:hit20@Base.Axe@1.0" "zai:12:150:0.5:0:hit20@Base.HuntingKnife@1.0" \
  "zai:12:150:0.5:0:hit20@Base.LeadPipe@1.0" "zai:12:150:0.5:0:hit20@Base.BareHands@1.0" \
  "zai:21:200:2.0:0:hit20@Base.BaseballBat@1.0@c" "zai:21:200:2.0:0:hit20@Base.Axe@1.0@c" \
  "zai:21:200:2.0:0:hit20@Base.HuntingKnife@1.0@c" "zai:21:200:2.0:0:hit20@Base.LeadPipe@1.0@c" \
  "zai:21:200:2.0:0:hit20@Base.BareHands@1.0@c" "zai:31:400:3.0:0:hit20@Base.BaseballBat@1.0@c" \
  "zai:32:400:3.0:0:hit20@Base.Axe@1.0@c" "zai:33:400:3.0:0:hit20@Base.HuntingKnife@1.0@c" \
  "zai:34:400:3.0:0:hit20@Base.LeadPipe@1.0@c" "zai:35:400:3.0:0:hit20@Base.BareHands@1.0@c" \
  "zai:36:400:4.0:-3.0:hit30@Base.BaseballBat@1.0@c" "zai:41:200:0:2.0:hit20@Base.BaseballBat@1.0" \
  "zai:42:200:-2.0:0:hit20@Base.Axe@1.0" "zai:43:200:0:-2.0:hit20@Base.LeadPipe@1.0" \
  "zai:44:200:1.5:1.5:hit20@Base.HuntingKnife@1.0" "zai:45:200:-1.5:-1.5:hit20@Base.BareHands@1.0" \
  "zai:46:200:0:0.5:hit20@Base.BaseballBat@1.0@c" "zai:47:180:-0.5:0:hit20@Base.Axe@1.0@c" \
  "zai:48:200:3.0:3.0:hit25@Base.LeadPipe@1.0@c" "zai:51:250:2.0:0:hit20,60@Base.BaseballBat@1.0" \
  "zai:52:250:0.5:0:hit20,50,80,110,140@Base.LeadPipe@1.0" "zai:53:250:3.0:0:hit20,25,30,35,40@Base.BareHands@1.0" \
  "zai:54:250:2.0:0:hit20,60,100@Base.Axe@0.5" "zai:55:250:0.5:0:hit20,24@Base.HuntingKnife@0.5"
# E65c: a melee hit that kills (health <= 0): Kill, onKilled, DoDeath (the blood splat, giblet and sound draws), the fall,
# die() and the IsoDeadBody it leaves (a CORPSE line), from several directions and weapons, repeated hits to the kill
sel zombiekill && server_case zombiekill ZombieAiProbe \
 "zai:100:300:2.0:0:hit20@Base.BaseballBat@100.0" "zai:101:170:0.5:0:hit20@Base.BaseballBat@100.0@c" \
 "zai:102:200:0:-2.0:hit20@Base.BaseballBat@100.0" "zai:103:200:1.5:1.5:hit20@Base.BaseballBat@100.0@c" \
 "zai:110:300:2.0:0:hit20@Base.Axe@100.0" "zai:111:170:0.5:0:hit20@Base.Axe@100.0@c" \
 "zai:112:200:0:-2.0:hit20@Base.Axe@100.0" "zai:113:200:1.5:1.5:hit20@Base.Axe@100.0@c" \
 "zai:120:300:2.0:0:hit20@Base.HuntingKnife@100.0" "zai:121:170:0.5:0:hit20@Base.HuntingKnife@100.0@c" \
 "zai:122:200:0:-2.0:hit20@Base.HuntingKnife@100.0" "zai:123:200:1.5:1.5:hit20@Base.HuntingKnife@100.0@c" \
 "zai:130:300:2.0:0:hit20@Base.LeadPipe@100.0" "zai:131:170:0.5:0:hit20@Base.LeadPipe@100.0@c" \
 "zai:132:200:0:-2.0:hit20@Base.LeadPipe@100.0" "zai:133:200:1.5:1.5:hit20@Base.LeadPipe@100.0@c" \
 "zai:140:300:2.0:0:hit20@Base.BareHands@100.0" "zai:141:170:0.5:0:hit20@Base.BareHands@100.0@c" \
 "zai:142:200:0:-2.0:hit20@Base.BareHands@100.0" "zai:143:200:1.5:1.5:hit20@Base.BareHands@100.0@c" \
 "zai:200:300:3.0:0:hit20,60,100,140,180,220@Base.BaseballBat@3.0" \
 "zai:201:250:2.0:0:hit20,22@Base.Axe@100.0" "zai:202:400:3.0:0:hit5@Base.LeadPipe@100.0@c" \
 "zai:203:400:4.0:-3.0:hit30@Base.Axe@100.0"
# E65d: `isBeingSteppedOn` (the bone world positions of the headless animation player: every bone at the zombie's own
# position) with the player stand-in close to a lying zombie: the reanimate timer restarts, the get-up comes late
sel zombiestep && server_case zombiestep ZombieAiProbe \
  "zai:47:500:-0.5:0:hit20@Base.Axe@1.0@c" "zai:46:500:0:0.5:hit20@Base.BaseballBat@1.0@c" \
  "zai:71:500:0.5:0:hit20@Base.BaseballBat@1.0@c" "zai:72:500:0.2:0.2:hit20@Base.LeadPipe@1.0@c" \
  "zai:73:500:-1.0:0.3:hit20@Base.Axe@1.0@c" "zai:74:500:0.9:0:hit20@Base.HuntingKnife@1.0@c" \
  "zai:75:300:0.4:0:hit20@Base.BaseballBat@100.0"
# E65e: the crawler conversion (flag `k` forces `becomeCrawler` on the first hit: both sides set it before the hit; seed 351
# draws it itself, `NextBool(30)`): `ZombieOnGroundState`
# -> `setCrawler`, the switch to the zombie-crawler action group / animation set / AI states, `ZombieReanimateState`, the
# crawler's idle, wander and pathfind, hits on a crawler, the crawler's corpse
sel zombiecrawl && server_case zombiecrawl ZombieAiProbe \
  "zai:300:3400:3.0:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:300:600:3.0:0:hit20,300,330,360,390,420,450,480@Base.BaseballBat@1.0@ck" \
  "zai:301:400:3.0:0:hit20,150@Base.BaseballBat@1.0@ck" \
  "zai:302:400:3.0:0:hit20,108@Base.BaseballBat@1.0@ck" \
  "zai:303:300:0.5:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:351:700:3.0:0:hit20,400@Base.BaseballBat@1.0@c"
# E65e: the crawling zombie moves: `CrawlingZombieTurnState`, then its wander walk in `WalkTowardState` with the target
# (`pathToCharacter`, the turn direction), up to the attack (whose defence test is not ported)
sel zombiecrawlmove && server_case zombiecrawlmove ZombieAiProbe \
  "zai:301:2600:3.0:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:301:2540:3.0:0:hit20,2480@Base.BaseballBat@1.0@ck" \
  "zai:301:2590:0:-3.0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:301:2800:-3.0:0:hit20@Base.BaseballBat@1.0@ck" \
  "zai:301:2000:-2.0:-3.0:hit20@Base.BaseballBat@1.0@ck"
# E65f: `ThumpState` against map windows and doors and against plank barricades. Forced the same way on both sides: the
# thump target (`thump=`), a straight walk to a sound (`walk=`: the path finder's turn is switched off), the lore
# Strength, standing zombies beside a door, and the barricade with its planks' health
sel zombiethump && server_case zombiethump ZombieAiProbe \
  "zai:300:2760:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669" \
  "zai:300:600:-6.0:3.0:none:at=8285.5,11668.5:thump=5,8285,11669" \
  "zai:301:3200:-6.0:3.0:none:at=8284.6,11667.5:thump=5,8284,11667" \
  "zai:302:600:-6.0:3.0:none:at=8287.5,11669.5:thump=40,8287,11669" \
  "zai:303:600:2.0:-4.0:force:at=8285.5,11669.4:thump=5,8285,11669" \
  "zai:304:1500:5.0:3.0:none:at=8285.5,11668.5:thump=100000,8285,11669:walk=5,8285,11671" \
  "zai:305:700:5.0:3.0:none:at=8287.5,11664.4:thump=100000,8287,11665:walk=5,8287,11667" \
  "zai:300:2400:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:strength=1:crowd=20,8287.5,11665.8" \
  "zai:306:1100:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:barricade=2,0,6" \
  "zai:307:3300:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:barricade=1,1,6" \
  "zai:308:700:5.0:3.0:none:at=8285.5,11668.5:thump=100000,8285,11669:walk=5,8285,11671:barricade=4,1" \
  "zai:309:900:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:barricade=1,0,6" \
  "zai:310:700:-6.0:3.0:none:at=8284.4,11667.5:thump=5,8284,11667:barricade=3,0,3"
# the climbs of a lunging zombie over hoppable fences in all four directions and through an open or smashed window
# (ClimbOverFenceState, ClimbThroughWindowState), and a bumped zombie (BumpedState). The scenarios force what the same
# way on both sides: the player stand-in is moved (move=), a window starts open (open=1), the bump type is set (bump=).
# The probe's animation keys come from this machine's libjassimp: on arm64 some rotation keys differ by one ulp from the
# x86-64 build the port follows (see animscene), so the scenarios keep to clips without such a key.
sel zombieclimb && server_case zombieclimb ZombieAiProbe \
  "zai:320:700:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5" \
  "zai:321:600:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,100,8280.5,11677.5" \
  "zai:325:700:0.0:14.0:force:chunks=1034,1460:at=8280.5,11681.0:move=12,8280.5,11686.5,125,8280.5,11690.0" \
  "zai:350:700:-22.0:0.0:force:chunks=1032,1458:at=8256.5,11670.5:move=12,8261.5,11670.5,125,8265.5,11670.5" \
  "zai:351:700:-21.0:0.0:force:chunks=1032,1458:at=8261.5,11670.5:move=12,8256.5,11670.5,125,8252.5,11670.5" \
  "zai:330:500:5.0:-1.0:force:at=8285.5,11670.5:open=1:thump=100000,8285,11669:move=12,8285.5,11667.5" \
  "zai:333:600:5.0:-2.0:force:at=8285.5,11667.5:open=1:thump=100000,8285,11669:move=12,8285.5,11671.5,100,8285.5,11673.5" \
  "zai:300:3300:-6.0:3.0:force:at=8285.5,11669.4:thump=5,8285,11669:move=2645,8285.5,11672.0,2660,8285.5,11666.5,2900,8285.5,11664.5" \
  "zai:340:400:2.0:-0.5:force:at=8285.5,11669.4:bump=20,left,120,right"
# the zombie's attack carried to its end, and eating: the player's defence test, the damage and the body update from the
# front, behind and the side, a crawler's walk up and bites, the player's death and the zombie eating it, a lying corpse
# (beside the zombie, walked to, with two or three zombies already on its list). Forced the same way on both sides
# (`see=1`): the squares are visible, the zombie has seen its target for a second before every tick, the weather is
# fixed, the player's emitter is the game's dummy one; `hurt=` sets the body parts' health, `corpse=` lays the corpse
# there with a count of other zombies on its list (they are not ticked) and ends the wait before the corpse search.
# `hit...@e` hits a zombie that is not forced to target the player (eating its corpse, or walking to it); the scenarios
# end before the zombie answers the world sound of the hit (`RespondToSound` is not ported and the port refuses it).
# `speed=1` makes every zombie a sprinter: its bite slows the player (`slowFactor`, `slowTimer`, printed with the player).
# After a hit the outfit generator's position is compared too: the zombie's blood (BloodClothingType.addBlood) and a
# slashing weapon's damage texture (DamageModelDefinitions.OnHitZombie) draw from it.
sel zombieattack && server_case zombieattack ZombieAiProbe \
  "zai:360:600:0.6:0:force:see=1" \
  "zai:361:900:-0.6:0:force:see=1" \
  "zai:362:900:0:0.6:force:see=1" \
  "zai:360:600:0.6:0:force:see=1:hurt=40" \
  "zai:301:3600:3.0:0:hit20@Base.BaseballBat@1.0@ck:see=1" \
  "zai:301:25:3.0:0:hit20@Base.Axe@1.0:see=1" \
  "zai:301:25:3.0:0:hit20@Base.HuntingKnife@1.0:see=1" \
  "zai:301:25:3.0:0:hit20@Base.LeadPipe@1.0:see=1" \
  "zai:365:600:3.0:0:none:see=1:corpse=8280.5,11671.1" \
  "zai:367:600:3.0:0:none:see=1:corpse=8280.5,11671.1,2" \
  "zai:365:600:3.0:0:none:see=1:corpse=8280.5,11671.1,3" \
  "zai:368:900:3.0:0:none:see=1:corpse=8277.5,11670.5" \
  "zai:369:900:-3.0:0:none:see=1:corpse=8282.8,11670.5" \
  "zai:370:900:3.0:0:none:see=1:corpse=8280.5,11668.5" \
  "zai:365:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:366:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:367:470:3.0:0:hit200@Base.Axe@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:368:520:3.0:0:hit250@Base.HuntingKnife@1.0@ce:see=1:corpse=8280.5,11671.1,2" \
  "zai:369:480:3.0:0:hit200,205@Base.LeadPipe@1.0@e:see=1:corpse=8280.5,11671.1" \
  "zai:370:400:3.0:0:hit120@Base.BaseballBat@1.0@e:see=1:corpse=8277.5,11670.5" \
  "zai:360:600:0.6:0:force:see=1:speed=1" \
  "zai:361:900:-0.6:0:force:see=1:speed=1" \
  "zai:362:900:0:0.6:force:see=1:speed=1" \
  "zai:360:600:0.6:0:force:see=1:hurt=40:speed=1" \
  "zai:365:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1:speed=1" \
  "zai:374:600:0.6:0:force:see=1:attackers=2,8281.6,11670.5" \
  "zai:375:600:0.6:0:force:see=1:strength=1:attackers=1,8281.6,11670.5" \
  "zai:376:540:3.0:0:hit300@Base.BaseballBat@100.0@e:corpse=8280.5,11671.1"
# turning zombies of the attack, on the x86_64 JRE: the arm64 `libjassimp` gives some rotation keys one ulp off, so the
# arm64 JVM's `zai:363:900:0:-0.6:force:see=1` differs from the port in 10 lines (`look`, ticks 15-24) and the x86_64 one
# is byte-identical (`zombieattack` stays on the arm64 JVM)
sel zombieattackx && server_case_x86 zombieattackx ZombieAiProbe \
  "zai:363:900:0:-0.6:force:see=1" \
  "zai:371:700:0.5:0.5:force:see=1" \
  "zai:372:700:-0.5:-0.5:force:see=1" \
  "zai:373:700:0:0.7:force:see=1:hurt=40"
# WorldSoundManager + RespondToSound + ZombieTurnAlerted + spottedNew/spottedOld + ZombieGroupManager + ActiveOnly/makeInactive
sel zombiesense && server_case zombiesense ZombieSenseProbe
# BrokenFences + BentFences (destroyFence, damageAdjacent, addDebrisObject, addItems, bendFence, collapse, smashFence, unbendFence, resetFence, getThumpData)
sel fences && server_case fences FencesProbe
# E65o: zombie obstacle branches — cognition=1 door/window opening (incl. vanilla 42.21.0 ToggleDoorActual NPE),
# lungeThroughDoor (LosUtil.lineClearCollide), sheet-metal & metal-bar barricade damage/destruction, sprinter fence
# climb, broken-glass blood in ClimbThroughWindowState, crawler BrokenFences.destroyFence, and BentFences.bendFence
sel zombieobstacles && server_case zombieobstacles ZombieAiProbe \
  "zai:401:115:7.0:-6.5:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=0" \
  "zai:402:260:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=0" \
  "zai:403:2400:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=1:strength=1:crowd=20,8287.5,11665.8" \
  "zai:404:900:7.0:-6.3:none:at=8287.5,11665.4:thump=5,8287,11665:lock=1:strength=1:crowd=20,8287.5,11665.8" \
  "zai:405:450:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:cognition=1:lock=0" \
  "zai:406:600:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:metal=1,0,2508" \
  "zai:407:700:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:metal=1,0,6" \
  "zai:408:700:-6.0:3.0:none:at=8284.4,11667.5:thump=5,8284,11667:metal=2,0,6" \
  "zai:409:450:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5:speed=1" \
  "zai:410:340:5.0:-1.0:force:at=8285.5,11670.5:open=1:glass=1:thump=100000,8285,11669:move=12,8285.5,11667.5" \
  "zai:301:950:3.0:13.0:hit20@Base.BaseballBat@1.0@ck:chunks=1034,1460:at=8283.5,11686.2:crowd=8,8283.5,11685.6:walk=450,8283,11683:thumpobj=100000,8283,11685:objdmg=2" \
  "zai:412:300:28.0:34.0:force:chunks=1038,1462:at=8308.5,11706.6:thumpobj=5,8308,11706:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8307,11706" \
  "zai:413:300:18.0:-1.0:force:chunks=1036,1458:at=8298.5,11671.6:thumpobj=5,8298,11671:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8297,11671" \
  "zai:414:400:28.0:34.0:force:chunks=1038,1462:at=8308.5,11706.8:walk=15,8308,11704:thumpobj=100000,8308,11706:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8307,11706"
# the same requests answered by libPZPathFind (PathfindNative.useNativeCode = true, the game's default; the arm64 slice, FMA
# float arithmetic): the chunk rectangle 1033..1038 x 1457..1462 (zombie, player, crawler movers) and the native square bits.
# Multi-level requests of the region 1008..1015 x 1448..1455 differ in a tie of the last nodes (11 of 800): not in this case
sel pathfindnative && server_case pathfindnative PathProbe \
  "nbits:1033:1457:1038:1462" \
  "psearch:1033:1457:1038:1462:100:8:player:native" "psearch:1033:1457:1038:1462:150:21:zombie:sq:native" \
  "psearch:1033:1457:1038:1462:150:22:player:sq:native" "psearch:1033:1457:1038:1462:100:23:crawler:sq:native"
# the save's global_mod_data.bin (GlobalModData.load) and iTrack.bin (InstanceTracker.load, exported as text and CSV)
sel moddata && server_case moddata ModDataProbe "$SAVE"
# the outfits of media/clothing/clothing.xml (OutfitManager) and PersistentOutfits with the save's z_outfits.bin
sel outfits && server_case outfits OutfitsProbe "$SAVE"
# media/fileGuidTable.xml and every clothing item file through OutfitManager.getClothingItem
sel clothingitems && server_case clothingitems ClothingItemsProbe
sel outfitrandom && server_case outfitrandom OutfitRandomProbe
sel animsets && game_case animsets AnimSetsProbe
sel luacompile && jre_case luacompile LuaCompileProbe "$HERE/tests/lua_compile_cases.txt"
sel luavm && jre_case luavm LuaVmProbe "$HERE/tests/lua_vm_cases.txt"
sel luastring && jre_case luastring LuaVmProbe "$HERE/tests/lua_string_cases.txt"
sel luaos && jre_case luaos LuaVmProbe "$HERE/tests/lua_os_cases.txt"
sel javachars && jre_case javachars JavaCharsProbe
# zombie.core.Translator: Languages.init + loadFiles for every language, getText & co., the formatter and org.json
sel translator && game_case translator TranslatorProbe "$HERE/tests/translator_cases.txt"
sel fdlibm && jre_case fdlibm FdLibmProbe
# zombie.iso.weather.SimplexNoise 3D + zombie.iso.worldgen.WorldGenSimplexGenerator: seeds, offsets and selector
sel wgsimplex && run_case wgsimplex WorldGenSimplexProbe
# zombie.iso.worldgen.WorldGenReader + biomes: the registry the game's own Lua defines (loadBiomes' parent
# merge, the selections, priorities) and BiomeRegistry's picks over the stage-1 simplex, both Lua states
# loaded by LoadDirBase of shared and server
sel wgbiomes && game_case wgbiomes WorldGenBiomesProbe
# zombie.iso.worldgen.utils + enums + utils.triangulation: the coordinate records, Direction, CacheMap,
# AreaSquareVar and the Delaunay triangulation, pure computation (no game state)
sel wgutils && run_case wgutils WgUtilsProbe
# zombie.iso.worldgen.WorldGenReader's remaining loaders: loadStaticModules (with the inline loadBiome and
# loadPrefab), loadVeinsConfig, loadRoadConfig, loadAnimalsPath, loadBiomeMapConfig, and the zombie_voronoi
# entries, over the same Lua state as wgbiomes
sel wgconfigs && game_case wgconfigs WgConfigsProbe
# zombie.iso.worldgen.zombie: ZombieVoronoi.getVoronois over the game's zombie_voronoi Lua,
# evaluateCellNoise/evaluateCellCutoff, the cell cache, and HashUtil.hash2D
sel wgvoronoi && game_case wgvoronoi WgVoronoiProbe
# zombie.iso.worldgen.veins: Veins.get over the game's worldgen.veins config with WorldGenParams seeds, the
# getRandom chain, OreVein's draws and isValid
sel wgveins && game_case wgveins WgVeinsProbe
# zombie.iso.worldgen.roads: RoadGenerator over the game's worldgen.roads config inside the booted server,
# the real meta grid bounds, with sorted output (the Delaunay edge set and the HashSet orders behind it are
# identity-hash based and not reproducible between JVM runs)
sel wgroads && server_case wgroads WgRoadsProbe
# Direct WorldGenTile oracle: seeded feature selection and private getBiomeTile with
# synthetic biomes, pending 16x16 groups, error branches, and post-call RNG states.
sel wgtiles && game_case wgtiles WgTilesProbe
# WorldGenChunk constructor/public queries against the original dedicated server's state.
# Generated square object streams and blending are deliberately outside this oracle's scope.
sel wgchunk && server_case wgchunk WgChunkProbe
# BiomeMap automatic PNG loading: active-map order, band extraction, missing-entry caching,
# cache eviction, and refusal to fall through when the first existing PNG is corrupt.
sel wgbiomemap && server_case wgbiomemap WgBiomeMapProbe
# WorldGenChunk.genMapChunk: a 2x2 prepopulated chunk cache, real tile definitions and Lua
# biome entries, and a generated PNG indexed via the original game file system.
sel wgmapchunk && server_case wgmapchunk WgMapChunkProbe
# Blending.applyBlending: a loaded 3x3 server-map fixture; exact tree, floor and handshake stream.
sel wgblending && server_case wgblending WgBlendingProbe
# AttachmentsHandler: real sprite catalog, full/partial and missing-neighbour paths, floor overlays.
sel wgattachments && server_case wgattachments WgAttachmentsProbe
# WorldGenChunk.applyPrefab via generateChunks with a controlled 2x2 static-module schematic.
sel wgprefabs && server_case wgprefabs WgPrefabsProbe
# Real lotpack-backed LoadBrandNew (2x2 per request) + 3x3 loaded chunk update.
sel wgfullworld && server_case wgfullworld WgFullWorldProbe
# Native world v249 chunk bytes + IsoChunk.LoadFromDiskOrBuffer round trip.
sel wgsavereload && server_case wgsavereload WgSaveReloadProbe
# IsoChunkMap resident-window scheduling: one-step scroll, reverse, teleport, negative coords.
sel wgstreamwindow && server_case wgstreamwindow WgStreamWindowProbe
sel wgchunkbounds && run_case wgchunkbounds WgChunkBoundsProbe
# WorldGen zone Rocks, polygon and boundary semantics, including negative coordinates.
sel wgspecialzones && server_case wgspecialzones WgSpecialZonesProbe
# WorldGenChunk.generateChunks: a controlled empty 2x2 cache (one pre-existing object) on the
# booted original server, compared against the port using the same Lua tables and tile definitions.
sel wggenerate && server_case wggenerate WgGenerateProbe
sel luaload && game_case luaload LuaLoadEnvProbe shared
sel luaserver && game_case luaserver LuaLoadEnvProbe shared server
sel luaclient && game_case luaclient LuaLoadEnvProbe shared client
sel luaboot && game_case luaboot LuaBootProbe shared client
sel luagame && game_case luagame LuaGameProbe shared client
# the original ItemPickerJava on the game's own distribution Lua (shared + server, the distribution merge events, then
# Parse and InitSandboxLootSettings): the parsed tables sorted by key
sel loot && game_case loot LootProbe "@$HERE/tests/loot_scenarios.txt"
# measurement only (no Rust side): what the original LuaManager.init exposes, the input of tools/gen_lua_expose.py
[ "$want" = luaexpose ] && game_measure luaexpose LuaExposeProbe
sel doortoggle && { cp tests/golden/engine/specialcollide.sha256 target/oracle/sc.keep 2>/dev/null; server_case specialcollide SpecialCollideProbe 129 182 toggle; mv tests/golden/engine/specialcollide.sha256 tests/golden/engine/doortoggle.sha256 2>/dev/null; cp target/oracle/sc.keep tests/golden/engine/specialcollide.sha256 2>/dev/null; }
sel los && server_case los LosProbe 129 182
sel losdoors && { server_case los LosProbe 129 182 toggle; cp tests/golden/engine/los.sha256 tests/golden/engine/losdoors.sha256 2>/dev/null; server_case los LosProbe 129 182; }
sel stairs && server_case stairs StairsProbe 126 181
# mover: a character walked over two staircases; the Rust side is the scene crate's example, not pz-dump.
mover_case() {
  args="8118.5 11615.5 0 -0.1 45 8077.5 11612.5 -0.1 0 45"
  "$JAVAC" -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe tests/original_probe/ServerHarness.java tests/original_probe/MoverProbe.java 2>target/oracle/mover.javac || { echo "FAIL mover (javac)"; fail=1; return; }
  (cd "$ROOT" && java_with_final_field_mutation -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe${CP_SEP}projectzomboid.jar" MoverProbe "$HERE/target/oracle/pz-oracle-mover" 126 181 $args >"$HERE/target/oracle/mover.java.txt" 2>"$HERE/target/oracle/mover.java.err") || { echo "FAIL mover (server probe)"; fail=1; return; }
  cargo run -q --release -p zomboid-scene --example mover_walk -- "$ROOT" 31 45 $args >target/oracle/mover.rust.txt 2>target/oracle/mover.rust.err || { echo "FAIL mover (rust)"; fail=1; return; }
  if cmp -s target/oracle/mover.java.txt target/oracle/mover.rust.txt; then
    cp target/oracle/mover.java.txt tests/golden/mover_stairs.txt
    echo "OK   mover: $(wc -l <target/oracle/mover.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL mover: first differences:"; diff target/oracle/mover.java.txt target/oracle/mover.rust.txt | head -6; fail=1
  fi
}
sel mover && mover_case
# movercollide: objects pushed against the walls, doors and furniture of the spawn house (and up a staircase).
movercollide_case() {
  cell=$1; rc=$2; shift 2
  "$JAVAC" -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe tests/original_probe/ServerHarness.java tests/original_probe/MoverCollideProbe.java 2>target/oracle/mc.javac || { echo "FAIL movercollide (javac)"; fail=1; return; }
  (cd "$ROOT" && java_with_final_field_mutation -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE/target/original-probe${CP_SEP}projectzomboid.jar" MoverCollideProbe "$HERE/target/oracle/pz-oracle-mc" $cell "$@" >"$HERE/target/oracle/mc.java.txt" 2>"$HERE/target/oracle/mc.java.err") || { echo "FAIL movercollide (server probe)"; fail=1; return; }
  cargo run -q --release -p zomboid-scene --example mover_collide -- "$ROOT" $rc "$@" >target/oracle/mc.rust.txt 2>target/oracle/mc.rust.err || { echo "FAIL movercollide (rust)"; fail=1; return; }
  if cmp -s target/oracle/mc.java.txt target/oracle/mc.rust.txt; then
    cp target/oracle/mc.java.txt "tests/golden/mover_collide_$(echo $rc | tr ' ' '_').txt"
    echo "OK   movercollide $cell: $(wc -l <target/oracle/mc.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL movercollide $cell: first differences:"; diff target/oracle/mc.java.txt target/oracle/mc.rust.txt | head -6; fail=1
  fi
}
sel movercollide && movercollide_case "129 182" "32 45" 8303.5 11689.5 0.0697 0.0070 80 8303.5 11689.5 0.0617 0.0331 80 8303.5 11689.5 0.0443 0.0542 80 8303.5 11689.5 0.0202 0.0670 80 8303.5 11689.5 -0.0070 0.0697 80 8303.5 11689.5 -0.0331 0.0617 80 8303.5 11689.5 -0.0542 0.0443 80 8303.5 11689.5 -0.0670 0.0202 80 8303.5 11689.5 -0.0697 -0.0070 80 8303.5 11689.5 -0.0617 -0.0331 80 8303.5 11689.5 -0.0443 -0.0542 80 8303.5 11689.5 -0.0202 -0.0670 80 8303.5 11689.5 0.0070 -0.0697 80 8303.5 11689.5 0.0331 -0.0617 80 8303.5 11689.5 0.0542 -0.0443 80 8303.5 11689.5 0.0670 -0.0202 80 8288.5 11702.5 -0.05 0.01 40 8290.3 11698.2 0.06 0.06 80
sel movercollide && movercollide_case "126 181" "31 45" 8118.5 11615.5 0.001 -0.08 70
sel items && { python3 tools/gen_item_params.py >/dev/null; server_case items ItemsProbe "$HERE/target/oracle/item_fields.txt"; }
# every craftRecipe script (ScriptManager craftRecipe buckets: CraftRecipe.Load, OnScriptsLoaded, the ported part of
# OnPostWorldDictionaryInit) as the booted server holds it
sel recipes && server_case recipes RecipesProbe
# every vehicle script (VehicleScript.Load with its templates, Loaded) and vehicle template as the booted server holds it
sel vehicles && server_case vehicles VehiclesProbe
# the XUI scripts (xuiConfig, xuiSkin, ...) as ScriptManager loaded them, and XuiManager.ParseScripts' skins, styles, vars
sel xui && server_case xui XuiProbe
# mod loading over crafted mod folders in the probe's cache dir: ChooseGameInfo (mod.info, availability), the mod folders
# and their 42/42.x/common versions, ActiveMods, loadMods' order and the file map the mods' files shadow
sel mods && game_case mods ModsProbe "$HERE/tests/mods_cases.txt"
# every sound script (GameSoundScript.Load) and the GameSounds registry as the booted server holds them, then crafted
# Load bodies and GameSounds calls (tests/sounds_cases.txt); the second argument is the Rust side's scratch folder for
# the sounds.ini those commands write (the probe writes into the server's own cache folder)
sel sounds && server_case sounds SoundsProbe "$HERE/tests/sounds_cases.txt" "$HERE/target/oracle/pz-oracle-sounds-rust"
# Global object systems (gos_*.bin): the player's five real files, a file the ORIGINAL writer makes and hand-made broken
# ones; the second argument is the folder the probe (re)writes those crafted files into (tests/gos_crafted, our own
# data, committed) for the Rust side to read
sel gos && server_case gos GosProbe "$SAVE" "$HERE/tests/gos_crafted"
# Small world-level files (map_worldgen.bin, map_symbols.bin, statistics.bin, metadata.bin): the real files, the ones the
# ORIGINAL writers make, hand-made broken ones and the writer file cut at every length (tests/savemeta_crafted)
sel savemeta && server_case savemeta SaveMetaProbe "$SAVE" "$HERE/tests/savemeta_crafted"
# map_visited.bin (WorldMapVisited): the real file, the original's mutators and writer, and hand-made files of the current
# and the legacy formats (tests/visited_cases.txt); args: the commands, then the save folder for the real file
sel visited && server_case visited VisitedProbe "$HERE/tests/visited_cases.txt" "$SAVE"
# isoregiondata/datachunk_*.bin and RegionHeader.bin (the saved part of IsoRegions): IsoRegionWorker.loadSaveMap on the real folder
# and on the scenario folders of tests/isoregion_crafted (the ORIGINAL writer's files and hand-made ones, written by the probe)
sel isoregion && server_case isoregion IsoRegionProbe "$SAVE" "$HERE/tests/isoregion_crafted"
# erosion.ini (ErosionConfig.readFile/writeFile): the real file and the hand-made ones of tests/erosionini_crafted
sel erosionini && server_case erosionini ErosionIniProbe "$SAVE" "$HERE/tests/erosionini_crafted"
# map_t.bin's GMTM header and map_ver.bin (IsoWorld.readWorldVersion, GameWindow.ReadString(DataInputStream)): the real files and the pairs the probe writes to tests/mapver_crafted
sel mapver && server_case mapver MapVerProbe "$SAVE" "$HERE/tests/mapver_crafted"
# The radio (ZomboidRadio, RadioScriptManager, RadioChannel/Script/BroadCast/Line, RadioData.xml, RADIO_SAVE.txt, RadioTranslationData): the commands of tests/radio_cases.txt on the original and on the port; crafted files are in tests/radio_crafted, the 4th argument is the player's own save (its RADIO_SAVE.txt is read as @real)
sel radio && server_case radio RadioProbe "$HERE/tests/radio_cases.txt" "$HERE/tests/radio_crafted" "$SAVE"
# 3D models and animation clips (E59). The `.txt` models of media/models and the `.txt` animations of media/animsold through
# ModelLoader.loadTxt (pure Java) in several (static, reverse, skinnedTo) combinations: format, vertex floats, element
# indices, bones, matrices, clips, keyframes and the per-bone tables, section digests (full dumps: TxtModelsProbe full <file>)
sel txtmodels && run_case txtmodels TxtModelsProbe
# every .x of media/models_X and media/anims_X imported by the native assimp with NO post-processing step, as an aiScene
# (meshes, bones, nodes, animation channels): the port of XFileImporter (the game's own steps follow in xmodelscene/animscene)
sel xscene && ai_case xscene AiSceneProbe none x media/models_X media/anims_X
# the same files with the game's own flags (FileTask_LoadAnimation: MAKE_LEFT_HANDED, REMOVE_REDUNDANT_MATERIALS; FileTask_LoadMesh:
# FIND_INSTANCES, MAKE_LEFT_HANDED, LIMIT_BONE_WEIGHTS, TRIANGULATE, OPTIMIZE_MESHES, REMOVE_REDUNDANT_MATERIALS, JOIN_IDENTICAL_VERTICES)
sel animscene && ai_case animscene AiSceneProbe anim x media/anims_X
sel xmodelscene && ai_case xmodelscene AiSceneProbe mesh x media/models_X
# what the game's own Java does with those scenes (ProcessedAiScene.process: ImportedSkeleton, ImportedSkinnedMesh,
# ImportedStaticMesh): the models in Normal and StaticMesh mode, by mesh name, all meshes, and skinned to another skeleton;
# the animations as AnimationOnly, with the .fbx scale/rotation modifiers, and skinned to a skeleton. Skeleton (bone indices,
# hierarchy, bind/inverse/skin matrices), every clip's keyframes, vertex arrays, elements, bounds and transforms, section digests
sel xmodels && ai_case xmodels ProcessedSceneProbe Normal,StaticMesh,Normal:last,StaticMesh:all,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x mesh x media/models_X
sel animclips && ai_case animclips ProcessedSceneProbe AnimationOnly,AnimationOnly:fbx,AnimationOnly:skin=media/models_X/Skinned/Cow_Skeleton.x anim x media/anims_X
# zombie.characters.BodyDamage and the stat updates of IsoGameCharacter on a headless IsoPlayer in the booted server
sel body && server_case body BodyProbe "$HERE/tests/body_cases.txt"
sel playermove && server_case playermove PlayerMoveProbe
sel playeraim && server_case playeraim PlayerAimProbe
sel playercontext && server_case playercontext PlayerContextProbe
sel playerwindow && server_case playerwindow PlayerWindowProbe
sel playerwindowlock && server_case playerwindowlock PlayerWindowLockProbe
sel playerwindowinjury && server_case playerwindowinjury PlayerWindowInjuryProbe
sel playercollisioninjury && server_case playercollisioninjury PlayerCollisionInjuryProbe
sel playerclimb && server_case playerclimb PlayerClimbProbe
sel playercombat && server_case playercombat PlayerCombatProbe
sel playerfootinjury && server_case playerfootinjury PlayerFootInjuryProbe
sel playersneak && server_case playersneak PlayerSneakProbe
sel playerendurance && server_case playerendurance PlayerEnduranceProbe
sel playerdrink && server_case playerdrink PlayerDrinkProbe
sel playerconsumption && server_case playerconsumption PlayerConsumptionProbe
sel playerneeds && server_case playerneeds PlayerNeedsProbe
sel playerinventory && server_case playerinventory PlayerInventoryProbe
sel playerinit && server_case playerinit PlayerInitProbe
sel bonepose && run_case bonepose BonePoseProbe
sel maskedpose && ai_case maskedpose MaskedPoseProbe
sel adjustedpose && ai_case adjustedpose AdjustedPoseProbe
sel skinning && run_case skinning SkinningProbe
sel humanpose && ai_case humanpose HumanPoseProbe
# zombie.inventory item classes and containers (E67): InventoryItemFactory.CreateItem and what the item and container classes report, in the booted server
sel inventory && server_case inventory InventoryProbe "$HERE/tests/inventory_cases.txt"
# the same item and container code over the bytes the real game wrote (E67): every container and item that the port's chunk, vehicle
# and player loaders find in the isolated profile's save (`pz-dump invcorpus` writes them as rawitem/rawcont cases; nothing of the save
# is committed), loaded by the original and by the port, their state printed, and saved again (equal to the game's bytes or not)
if sel invbytes; then
  if [ -f "$SAVE/players.db" ] \
     && ./target/release/pz-dump invcorpus "$ROOT" "$SAVE" >target/oracle/invbytes.cases 2>target/oracle/invbytes.corpus.err; then
    server_case invbytes InventoryProbe "$HERE/target/oracle/invbytes.cases"
  else
    echo "FAIL invbytes: no corpus (the isolated profile's save, or pz-dump invcorpus)"; fail=1
  fi
fi
# the same for every .fbx of media/models_X and media/textures (2032 files, binary and ASCII): the port of assimp's FBX importer
# (FBXConverter: meshes, the $AssimpFbx$ chain nodes, skins, materials, animations). fbxscene: the importer alone (+mat also prints every
# material property: key, semantic, index, type, data); fbxmodelscene/fbxanimscene: after the game's own flags (TriangulateProcess,
# JoinIdenticalVertices, LimitBoneWeights, OptimizeMeshes, RemoveRedundantMaterials, FindInstances, MakeLeftHanded)
sel fbxscene && ai_case fbxscene AiSceneProbe none+mat fbx media/models_X media/textures
sel fbxmodelscene && ai_case fbxmodelscene AiSceneProbe mesh fbx media/models_X media/textures
sel fbxanimscene && ai_case fbxanimscene AiSceneProbe anim fbx media/models_X media/textures
# ProcessedAiScene.process over those: the models with the .fbx scale/rotation modifiers (FileTask_LoadMesh.loadFBX) in Normal and
# StaticMesh mode, by mesh name, all meshes and skinned to another skeleton; the animations (FileTask_LoadAnimation.loadFBX)
sel fbxmodels && ai_case fbxmodels ProcessedSceneProbe Normal:fbx,StaticMesh:fbx,Normal:last+fbx,StaticMesh:all+fbx,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x+fbx mesh fbx media/models_X media/textures
sel fbxanims && ai_case fbxanims ProcessedSceneProbe AnimationOnly:fbx,AnimationOnly:skin=media/models_X/Skinned/Cow_Skeleton.x+fbx anim fbx media/models_X media/textures
# FMOD sound banks (E64): the game's own FMODManager.init() headless (natives of this OS, game root as cwd) loads the four
# banks media/sound/banks/Desktop/{ZomboidSound.strings,ZomboidMusic,ZomboidSound,ZomboidSoundMP}.bank; the probe prints what the
# Studio API reports (FmodBanksProbe <mode>), pz-dump the same from a parse of the bank files, which are RE'd (no FMOD source)
sel fmodbanks && game_case fmodbanks FmodBanksProbe banks
# the string table (STDT of ZomboidSound.strings.bank): every event's path and GUID per bank in API list order, the VCAs, FMODManager's
# sorted event path list, its parameter names, and GetBus/GetVCA over candidate paths the Rust side writes from its own table
sel fmodstrings && { ./target/release/pz-dump fmodcandidates "$ROOT" >target/oracle/fmod_candidates.txt && game_case fmodstrings FmodBanksProbe strings "$HERE/target/oracle/fmod_candidates.txt"; }
# the event and parameter records: per event the sustain flag, length (ms) and parameters (name, id, flags) the API reports, the global
# parameter list and FMODManager's parameter table (globalIndex); the id of a parameter no event uses is UNKNOWN on both sides
sel fmodevents && game_case fmodevents FmodBanksProbe events
# the sample data: the FSB5 inside the SND chunk of each data bank: header numbers and names read by the probe, stream count, frequency, channels,
# length (PCM and ms) and format of every stream from FMOD core opening the same head (sparse file in the scratch dir); the Vorbis decoder is not ported
sel fmodsamples && game_case fmodsamples FmodBanksProbe samples
# the same for every .glb of media/models_X (59 files, glTF 2.0 binary): the port of assimp's glTF2 importer (the accessors with the
# vertex remapping table, skins, materials, animations in libc++ unordered_map order). glbscene: the importer alone (+mat also prints
# every material property); glbmodelscene/glbanimscene: after the flags of FileTask_LoadMesh.loadGLTF / FileTask_LoadAnimation.loadGLTF
sel glbscene && ai_case glbscene AiSceneProbe none+mat glb media/models_X
sel glbmodelscene && ai_case glbmodelscene AiSceneProbe mesh glb media/models_X
sel glbanimscene && ai_case glbanimscene AiSceneProbe anim glb media/models_X
# ProcessedAiScene.process over those: the models (scale 1.0, no rotation: FileTask_LoadMesh.loadGLTF) in Normal and StaticMesh mode,
# by mesh name, all meshes and skinned to another skeleton; the animations (FileTask_LoadAnimation.loadGLTF: the same scale 0.01 and
# -90 degree rotation as an .fbx) alone and skinned to a skeleton
sel glbmodels && ai_case glbmodels ProcessedSceneProbe Normal,StaticMesh,Normal:last,StaticMesh:all,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x mesh glb media/models_X
sel glbanims && ai_case glbanims ProcessedSceneProbe AnimationOnly:fbx,AnimationOnly:skin=media/models_X/Skinned/Cow_Skeleton.x+fbx anim glb media/models_X
# zombie.scripting.ScriptParser (readBlock, stripComments, parseTokens) over crafted text
sel scriptparser && jre_case scriptparser ScriptParserProbe "$HERE/tests/script_parser_cases.txt"
exit $fail
