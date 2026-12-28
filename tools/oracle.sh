#!/bin/sh
# Differential check of the direct port: run a Java probe on the ORIGINAL jar and `pz-dump` on the Rust port over the
# same install, and compare the two outputs byte for byte. Nothing game-derived is committed; only sha256 of the
# oracle output is kept in tests/golden/engine/<case>.<os>.sha256 (os = windows or linux: the outputs differ by
# platform, e.g. path separators) so `cargo test` can check the port without Java.
#   sh tools/oracle.sh            all cases
#   sh tools/oracle.sh tiledefs   one case
#   PZ_ROOT=/path/to/game sh tools/oracle.sh tiledefs   separate game directory
#
# Layout: this file holds the shared setup and the runners (run_case, jre_case, server_case, server_case_x86, game_case,
# game_measure, ai_case); every case lives in its own file tools/oracle.d/NNNN-<case>.sh, sourced at the end in file-name
# order (= the execution order of the old single file; a case may read an earlier case's output under target/oracle/).
# A case file holds the comment block that explains the case and its `sel <case> && <runner> <case> <Probe> args...`
# line(s), plus the variants of the case (<case>-edge, <case>-all) and any helper function only that case uses.
#
# ADD A CASE: create tools/oracle.d/<NNNN>-<case>.sh, NNNN = the next free number after the highest one present (files are
# numbered in steps of 10; a free number in a gap works too, but the order is the number, so a case that reads another's
# output must come after it). Nothing else in this file changes. Besides that: the Rust module under
# crates/zomboid-engine/src/bin/pz-dump/cases/ (see its mod.rs) and, so that `cargo test` checks the golden hash, a test in
# crates/zomboid-engine/tests/oracle_hashes.rs. The case name is what `sel` matches: `sh tools/oracle.sh <case>`.
cd "$(dirname "$0")/.." || exit 2
if [ -x "$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/cargo" ]; then
  export PATH="$HOME/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$PATH"
else
  export PATH="$HOME/.cargo/bin:$PATH"
fi
ROOT=$(cd "${PZ_ROOT:-${PZ_GAME_ROOT:-..}}" && pwd) || exit 2
HERE=$(pwd)
# java's own view of paths: on Windows (Git Bash) the classpath separator is ';' and paths are drive paths (E:/...).
CPS=:; HERE_J=$HERE
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) CPS=';'; HERE_J=$(cygpath -m "$HERE");; esac
# the golden hashes are kept per platform (crates/zomboid-engine/tests/oracle_hashes.rs reads the current one's)
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) OS=windows;; *) OS=linux;; esac
# --enable-final-field-mutation exists from JDK 26 on; an older java (the game's own JRE 25) rejects it, so pass it only
# when this java accepts it (no wrapper needed).
FFM=; java --enable-final-field-mutation=ALL-UNNAMED -version >/dev/null 2>&1 && FFM=--enable-final-field-mutation=ALL-UNNAMED
# The probe JVM's environment is a probe input, fixed so that it is the same on every OS and machine (every java/$PZ_JRE
# call below passes it): LF line ends (println writes line.separator, CRLF on Windows; NL is a real newline character),
# the en_US locale (Translator and InitDisplay take the language from user.language; a pt_BR machine changed
# items/recipes/xui/inventory), and UTF-8 stdout/stderr (a redirected stdout uses native.encoding otherwise, Cp1252 on a
# Western Windows). pz-dump prints LF and UTF-8.
NL='
'
JENV="-Duser.language=en -Duser.country=US -Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8"
mkdir -p target/oracle target/original-probe tests/golden/engine
cargo build -q --release -p zomboid-engine || exit 1
fail=0
# case <name> <ProbeClass> [probe args...]   (pz-dump gets: <name> <root> [args...])
run_case() {
  name=$1; probe=$2; shift 2
  javac -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  (cd "$ROOT" && java "-Dline.separator=$NL" $JENV -cp "$HERE_J/target/original-probe${CPS}projectzomboid.jar" "$probe" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (java probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256sum target/oracle/$name.java.txt | cut -d' ' -f1 >tests/golden/engine/$name.$OS.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# jre_case <name> <ProbeClass> [probe args...]: like run_case, on the game's own bundled JRE (the JDK library
# behaviour the game really has: UTF-8 decoding, Double.parseDouble), the probe compiled for it.
PZ_JRE=${PZ_JRE:-"$ROOT/jre64/bin/java"}
jre_case() {
  name=$1; probe=$2; shift 2
  [ -x "$PZ_JRE" ] || { echo "FAIL $name: no game JRE at $PZ_JRE (set PZ_JRE)"; fail=1; return; }
  javac -nowarn --release 25 -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe-jre "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  (cd "$ROOT" && "$PZ_JRE" "-Dline.separator=$NL" $JENV -cp "$HERE_J/target/original-probe-jre${CPS}projectzomboid.jar" "$probe" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (java probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256sum target/oracle/$name.java.txt | cut -d' ' -f1 >tests/golden/engine/$name.$OS.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# server_case <name> <ProbeClass> [args...]: the probe runs INSIDE the fully booted original (ServerHarness.java): a
# headless dedicated server from the pinned jar, natives for this OS from $PZ_NATIVES, fresh scratch cache dir, fixed seed.
# (the Windows Steam install keeps its DLLs in the game folder itself, there is no natives/ there)
[ -z "$PZ_NATIVES" ] && [ ! -d "$ROOT/natives" ] && [ "$OS" = windows ] && PZ_NATIVES=$ROOT
PZ_NATIVES=${PZ_NATIVES:-"$ROOT/natives"}
# the save the save-loading cases read (a Sandbox save of the isolated profile; their golden hashes hold for that save,
# so the default is the save this platform's hashes were made with; oracle_hashes.rs picks the same one)
SAVE_NAME=2026-11-07_22-34-13; [ "$OS" = windows ] && SAVE_NAME=2026-11-28_18-31-51
PZ_SAVE=${PZ_SAVE:-${PZ_PROFILE_SAVE:-"$HERE_J/profile/Saves/Sandbox/$SAVE_NAME"}}
# $javac_cp: another class path to compile the probe against (a case that puts a stand-in class before the jar).
server_case() {
  name=$1; probe=$2; shift 2
  [ -d "$PZ_NATIVES" ] || { echo "FAIL $name: no natives in $PZ_NATIVES (set PZ_NATIVES)"; fail=1; return; }
  javac -nowarn -encoding UTF-8 -cp "${javac_cp:-$ROOT/projectzomboid.jar}" -sourcepath tests/original_probe -d target/original-probe tests/original_probe/ServerHarness.java "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  (cd "$ROOT" && java "-Dline.separator=$NL" $JENV -Djava.awt.headless=true $FFM -Djava.library.path="$PZ_NATIVES" -Xmx4g ${jvm_agent:+"-javaagent:$jvm_agent"} $jvm_extra -cp "$HERE_J/target/original-probe${CPS}projectzomboid.jar" "$probe" "$HERE/target/oracle/pz-oracle-$name" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { grep -n 'ORACLE\|Exception' target/oracle/$name.java.err | tail -5; echo "FAIL $name (server probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256sum target/oracle/$name.java.txt | cut -d' ' -f1 >tests/golden/engine/$name.$OS.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# server_case_x86 <name> <ProbeClass> [args...]: like server_case, on the game's own x86-64 JRE (PZ_JRE_X86, default
# the game's jre64). The port follows the x86-64 build of `libjassimp` (an arm64 build gives some rotation keys of the
# animation clips one ulp off, which a turning zombie passes on to its look angle).
server_case_x86() {
  name=$1; probe=$2; shift 2
  jre=${PZ_JRE_X86:-"$PZ_JRE"}
  [ -d "$PZ_NATIVES" ] && [ -x "$jre" ] || { echo "FAIL $name: no natives or x86-64 JRE (set PZ_NATIVES, PZ_JRE_X86)"; fail=1; return; }
  javac -nowarn --release 25 -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe-x86 tests/original_probe/ServerHarness.java "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  (cd "$ROOT" && "$jre" "-Dline.separator=$NL" $JENV -Djava.awt.headless=true --enable-native-access=ALL-UNNAMED -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE_J/target/original-probe-x86${CPS}projectzomboid.jar" "$probe" "$HERE/target/oracle/pz-oracle-$name" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { grep -n 'ORACLE\|Exception' target/oracle/$name.java.err | tail -5; echo "FAIL $name (server probe, x86-64)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256sum target/oracle/$name.java.txt | cut -d' ' -f1 >tests/golden/engine/$name.$OS.sha256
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
  javac -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  scratch="$HERE/target/oracle/pz-oracle-$name"; rm -rf "$scratch" 2>/dev/null; golden=1
  # Windows can leave a scratch folder delete-pending (a handle held elsewhere) until a reboot: then run in a fresh
  # sibling. Java and Rust get the same folder, so the comparison holds; a case that prints the scratch path would
  # hash differently there, so the golden is not refreshed.
  if [ -e "$scratch" ]; then
    n=1; while rm -rf "$scratch.$n" 2>/dev/null; [ -e "$scratch.$n" ]; do n=$((n+1)); done
    echo "note $name: $scratch cannot be removed; running in $scratch.$n (golden not refreshed)"
    scratch="$scratch.$n"; golden=0
  fi
  (cd "$ROOT" && java "-Dline.separator=$NL" $JENV -Djava.awt.headless=true $FFM -Djava.library.path="$PZ_NATIVES" -Xmx4g ${jvm_agent:+"-javaagent:$jvm_agent"} $jvm_extra -cp "$HERE_J/target/original-probe${CPS}projectzomboid.jar" "$probe" "$scratch" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (game probe)"; fail=1; return; }
  # java_filter: a sed script for output the probe cannot keep out of its stdout (set per case below)
  [ -n "$java_filter" ] && sed -i "$java_filter" "target/oracle/$name.java.txt"
  # The Java challenge creates a save while the script runs. Reusing it from
  # frame zero makes Rust show LOAD and shifts all subsequent clicks.
  if [ "$name" = menuscreens ] || [ "$name" = menucharacter ]; then
    scratch="$scratch/rust"
    mkdir "$scratch" || { echo "FAIL $name (fresh Rust cache)"; fail=1; return; }
  fi
  ./target/release/pz-dump "$name" "$ROOT" "$scratch" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  # rust_filter: the same for what the port's session logs to stdout
  [ -n "$rust_filter" ] && sed -i "$rust_filter" "target/oracle/$name.rust.txt"
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    [ "$golden" = 1 ] && sha256sum target/oracle/$name.java.txt | cut -d' ' -f1 >tests/golden/engine/$name.$OS.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
# game_measure <name> <ProbeClass> [args...]: a game probe whose output is input data for a generator (no Rust side).
game_measure() {
  name=$1; probe=$2; shift 2
  javac -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  scratch="$HERE/target/oracle/pz-oracle-$name"; rm -rf "$scratch"
  (cd "$ROOT" && java "-Dline.separator=$NL" $JENV -Djava.awt.headless=true $FFM -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE_J/target/original-probe${CPS}projectzomboid.jar" "$probe" "$scratch" "$@" >"$HERE/target/oracle/$name.txt" 2>"$HERE/target/oracle/$name.err") \
    || { tail -5 target/oracle/$name.err; echo "FAIL $name (game probe)"; fail=1; return; }
  echo "MEASURED $name: target/oracle/$name.txt ($(wc -l <target/oracle/$name.txt | tr -d ' ') lines)"
}
# ai_case <name> <ProbeClass> [args...]: the probe calls the game's NATIVE assimp (libjassimp through jassimp.Jassimp). The
# x86-64 library is the reference (an arm64 build contracts multiply-add and differs in the last bit of some rotation
# keys), run on the game's own x86-64 JRE (PZ_JRE_X86, default the game's jre64).
PZ_JRE_X86=${PZ_JRE_X86:-"$PZ_JRE"}
ai_case() {
  name=$1; probe=$2; shift 2
  [ -d "$PZ_NATIVES" ] || { echo "FAIL $name: no natives in $PZ_NATIVES (set PZ_NATIVES)"; fail=1; return; }
  [ -x "$PZ_JRE_X86" ] || { echo "FAIL $name: no x86-64 JRE at $PZ_JRE_X86 (set PZ_JRE_X86)"; fail=1; return; }
  javac -nowarn --release 25 -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe-jre "tests/original_probe/$probe.java" 2>target/oracle/$name.javac \
    || { cat target/oracle/$name.javac; echo "FAIL $name (javac)"; fail=1; return; }
  run_x86() { "$PZ_JRE_X86" "$@"; }
  (cd "$ROOT" && run_x86 "-Dline.separator=$NL" $JENV --enable-native-access=ALL-UNNAMED -Djava.awt.headless=true -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE_J/target/original-probe-jre${CPS}projectzomboid.jar" "$probe" "$@" >"$HERE/target/oracle/$name.java.txt" 2>"$HERE/target/oracle/$name.java.err") \
    || { tail -5 target/oracle/$name.java.err; echo "FAIL $name (assimp probe)"; fail=1; return; }
  ./target/release/pz-dump "$name" "$ROOT" "$@" >target/oracle/$name.rust.txt 2>target/oracle/$name.rust.err \
    || { tail -5 target/oracle/$name.rust.err; echo "FAIL $name (pz-dump)"; fail=1; return; }
  if cmp -s target/oracle/$name.java.txt target/oracle/$name.rust.txt; then
    sha256sum target/oracle/$name.java.txt | cut -d' ' -f1 >tests/golden/engine/$name.$OS.sha256
    echo "OK   $name: $(wc -l <target/oracle/$name.java.txt | tr -d ' ') lines identical"
  else
    echo "FAIL $name: first differences:"; diff target/oracle/$name.java.txt target/oracle/$name.rust.txt | head -6; fail=1
  fi
}
want=${1:-all}
sel() { [ "$want" = all ] || [ "$want" = "$1" ]; }
# luagame's probe configuration: GlChecksAgent puts LWJGL's capability check in front of the native GL functions, so
# the original's first GL call without a window throws LWJGL's IllegalStateException instead of aborting the JVM.
# Its en_US locale comes from JENV, as for every probe ($jvm_extra adds more JVM options to a game_case).
gl_agent() {
  mkdir -p target/original-probe/glchecks && javac -nowarn -encoding UTF-8 -d target/original-probe/glchecks tests/original_probe/GlChecksAgent.java \
    && printf 'Premain-Class: GlChecksAgent\nCan-Set-Native-Method-Prefix: true\n' >target/original-probe/glchecks.mf \
    && jar --create --file target/original-probe/glchecks.jar --manifest target/original-probe/glchecks.mf -C target/original-probe/glchecks . \
    || { echo "FAIL $1 (GlChecksAgent)"; fail=1; return 1; }
}
# python3 is the Microsoft Store stub on a Windows without it; fall back to python
PY=python3; $PY -c '' 2>/dev/null || PY=python
for oracle_case_file in tools/oracle.d/[0-9]*.sh; do . "./$oracle_case_file"; done
exit $fail
