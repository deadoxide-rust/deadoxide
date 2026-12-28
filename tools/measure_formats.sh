#!/bin/sh
# Measures the site's "Reading the game's files" area: the 16 format families of tools/gen_progress.mjs, each proven by
# the oracle cases (original Java vs the Rust port, byte for byte: tools/oracle.sh) or real-file tests listed here, plus
# the lot header bytes the port reads and the map's tile names it finds. Writes docs/formats_measure.json, which
# gen_progress.mjs reads. A family counts only if every one of its checks passes on this run.
#   sh tools/measure_formats.sh              all families (an hour or more: the model cases import ~2,000 files)
#   FAMILIES="3 4" sh tools/measure_formats.sh   only those families (the others keep their previous result)
cd "$(dirname "$0")/.." || exit 2
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p target/oracle
LOG=target/oracle/measure_formats.log
: >"$LOG"
OUT=docs/formats_measure.json

# id|name|checks (oracle case names; test:<crate>:<test target>; lotbytes)
FAMILY_LIST='1|maps: lotheader (with rooms)|lotheaders
2|maps: lotpack (chunks)|lotpack
3|texture packs (.pack)|texturepacks
4|tile definitions|tiledefs tilenames
5|item scripts and blocks|scriptparser items
6|translations|translator
7|map zones (objects.lua)|test:zomboid-lua:objects_lua mapzone
8|save: players.db|chunksave
9|3D models and animations|txtmodels xscene animscene xmodelscene xmodels animclips fbxscene fbxmodelscene fbxanimscene fbxmodels fbxanims glbscene glbmodelscene glbanimscene glbmodels glbanims
10|FMOD sound banks|fmodbanks fmodstrings fmodevents fmodsamples
11|fonts (.fnt)|fonts
12|recipe and vehicle scripts|recipes vehicles
13|other save files (map_*.bin, chunks)|mapmeta worlddictionary sandbox mapver erosionini gos savemeta visited isoregion animalzones gametime
14|cell header tail|lotheaders lotbytes
15|UI layout and UI textures|xui texturepacks
16|mod loading|mods'

want=" ${FAMILIES:-1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16} "
cargo build -q --release -p zomboid-engine || exit 1

RAN=target/oracle/measure_formats.ran
: >"$RAN"
result() { # result <check>: OK or FAIL (each check runs once per measurement; called in a subshell, so cached in $RAN)
  c=$1
  hit=$(grep "^$c=" "$RAN" | head -1 | cut -d= -f2)
  [ -n "$hit" ] && { echo "$hit"; return; }
  case $c in
    test:*)
      crate=$(echo "$c" | cut -d: -f2); t=$(echo "$c" | cut -d: -f3)
      if cargo test -q --release -p "$crate" --test "$t" >>"$LOG" 2>&1; then r=OK; else r=FAIL; fi;;
    lotbytes)
      ./target/release/pz-dump lotbytes .. "Muldraugh, KY" >target/oracle/lotbytes.txt 2>>"$LOG"
      tail -1 target/oracle/lotbytes.txt >>"$LOG"
      if grep -q "^short" target/oracle/lotbytes.txt || ! grep -q "^lotheaders" target/oracle/lotbytes.txt; then r=FAIL; else r=OK; fi;;
    *)
      line=$(sh tools/oracle.sh "$c" 2>&1 | tee -a "$LOG" | grep -E "^(OK|FAIL) +$c\b" | tail -1)
      case "$line" in OK*) r=OK;; *) r=FAIL;; esac;;
  esac
  echo "$c $r" >>"$LOG"
  echo "$c=$r" >>"$RAN"
  echo $r
}

prev=$(cat "$OUT" 2>/dev/null)
fam_json=""
echo "$FAMILY_LIST" | {
  while IFS='|' read -r id name checks; do
    if [ "${want#* $id }" = "$want" ]; then
      # not measured now: keep the previous entry
      old=$(printf '%s' "$prev" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{const j=JSON.parse(s);const f=j.families.find(f=>f.id==+process.argv[1]);if(f)process.stdout.write(JSON.stringify(f))}catch{}})' "$id")
      [ -n "$old" ] && fam_json="$fam_json${fam_json:+,}$old"
      continue
    fi
    ok=true; detail=""
    for c in $checks; do
      r=$(result "$c")
      echo "family $id $c: $r"
      [ "$r" = OK ] || ok=false
      detail="$detail${detail:+,}{\"check\":\"$c\",\"result\":\"$r\"}"
    done
    fam_json="$fam_json${fam_json:+,}{\"id\":$id,\"name\":\"$name\",\"read\":$ok,\"checks\":[$detail],\"date\":\"$(date -u +%Y-%m-%d)\"}"
  done
  # the numbers inside the families
  ./target/release/pz-dump lotbytes .. "Muldraugh, KY" >target/oracle/lotbytes.txt 2>>"$LOG"
  lb=$(tail -1 target/oracle/lotbytes.txt)
  hread=$(echo "$lb" | sed -n 's/.*bytes read \([0-9]*\) of \([0-9]*\);.*/\1/p')
  htotal=$(echo "$lb" | sed -n 's/.*bytes read \([0-9]*\) of \([0-9]*\);.*/\2/p')
  hfiles=$(echo "$lb" | sed -n 's/^lotheaders \([0-9]*\) .*/\1/p')
  hfull=$(echo "$lb" | sed -n 's/.*read to the end \([0-9]*\) of.*/\1/p')
  tn=$(tail -1 target/oracle/tilenames.java.txt 2>/dev/null)
  tdistinct=$(echo "$tn" | sed -n 's/.* distinct \([0-9]*\) .*/\1/p')
  tfound=$(echo "$tn" | sed -n 's/.* found \([0-9]*\) .*/\1/p')
  tmissing=$(echo "$tn" | sed -n 's/.* missing \([0-9]*\) .*/\1/p')
  tsame=false; cmp -s target/oracle/tilenames.java.txt target/oracle/tilenames.rust.txt && tsame=true
  cat >"$OUT" <<EOF
{
  "date": "$(date -u +%Y-%m-%d)",
  "platform": "$(case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) echo windows;; *) echo linux;; esac)",
  "commit": "$(git rev-parse --short HEAD)",
  "command": "sh tools/measure_formats.sh",
  "families": [$fam_json],
  "lotheaderBytes": {"map": "Muldraugh, KY", "files": ${hfiles:-null}, "filesReadToEnd": ${hfull:-null}, "read": ${hread:-null}, "total": ${htotal:-null}},
  "tileNames": {"map": "Muldraugh, KY", "distinct": ${tdistinct:-null}, "foundByGame": ${tfound:-null}, "missingInGame": ${tmissing:-null}, "portIdenticalToGame": $tsame}
}
EOF
}
node -e 'const j=JSON.parse(require("fs").readFileSync(process.argv[1],"utf8"));console.log("families read:",j.families.filter(f=>f.read).length,"of",j.families.length);for(const f of j.families)console.log(f.read?"  OK  ":"  NO  ",f.id,f.name,f.checks.filter(c=>c.result!="OK").map(c=>c.check).join(" "))' "$OUT"
