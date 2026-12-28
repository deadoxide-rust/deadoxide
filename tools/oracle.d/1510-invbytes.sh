# the same item and container code over the bytes the real game wrote (E67): every container and item that the port's chunk, vehicle
# and player loaders find in the isolated profile's save (`pz-dump invcorpus` writes them as rawitem/rawcont cases; nothing of the save
# is committed), loaded by the original and by the port, their state printed, and saved again (equal to the game's bytes or not)
if sel invbytes; then
  if [ -f "$PZ_SAVE/players.db" ] \
     && ./target/release/pz-dump invcorpus "$ROOT" "$PZ_SAVE" >target/oracle/invbytes.cases 2>target/oracle/invbytes.corpus.err; then
    server_case invbytes InventoryProbe "$HERE/target/oracle/invbytes.cases" "$PZ_SAVE"
  else
    echo "FAIL invbytes: no corpus (the isolated profile's save, or pz-dump invcorpus)"; fail=1
  fi
fi
