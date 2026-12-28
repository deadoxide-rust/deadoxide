# chunkresave: the port reads every chunk of a save and writes it again unchanged (the rule of a continued game); the
# original must make the same bytes of the port's files as of the save's own. The port's bytes are not compared with the
# original's: it keeps an unchanged item's bytes, where the original adds `customName` to the item's modData on load.
# No golden hash: the save is not in the repository. PZ_RESAVE_SAVE names another save.
sel chunkresave && {
  out=target/oracle/chunkresave
  rm -rf "$out"; mkdir -p "$out"
  save=${PZ_RESAVE_SAVE:-$PZ_SAVE}
  if ! javac -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -sourcepath tests/original_probe -d target/original-probe tests/original_probe/ChunkResaveProbe.java 2>"$out.javac"; then
    cat "$out.javac"; echo "FAIL chunkresave (javac)"; fail=1
  elif ! ./target/release/pz-dump chunkresave "$ROOT" "$save" "$out" >"$out.kept.txt"; then
    echo "FAIL chunkresave (pz-dump)"; fail=1
  elif [ -s "$out.kept.txt" ]; then
    echo "FAIL chunkresave: chunks the port does not write back:"; head -6 "$out.kept.txt"; fail=1
  elif ! (cd "$ROOT" && java "-Dline.separator=$NL" $JENV -Djava.awt.headless=true $FFM -Djava.library.path="$PZ_NATIVES" -Xmx4g -cp "$HERE_J/target/original-probe${CPS}projectzomboid.jar" ChunkResaveProbe "$HERE/target/oracle/pz-oracle-chunkresave" "$save" "$HERE_J/$out" "$HERE_J/$out.rust.txt" >"$HERE/$out.java.txt" 2>"$HERE/$out.java.err"); then
    tail -5 "$out.java.err"; echo "FAIL chunkresave (server probe)"; fail=1
  elif cmp -s "$out.java.txt" "$out.rust.txt" && ! grep -q FAIL "$out.java.txt"; then
    echo "OK   chunkresave: $(wc -l <"$out.java.txt" | tr -d ' ') chunks read alike by the original"
  else
    echo "FAIL chunkresave: first differences:"; diff "$out.java.txt" "$out.rust.txt" | cut -c1-200 | head -6; fail=1
  fi
}
