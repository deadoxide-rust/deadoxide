# a save the port wrote with killed zombies in it, loaded by the original and by the port (every corpse's IsoDeadBody.save
# bytes too). The zombies are random, so there is no golden hash; PZ_CORPSE_SAVE names the save, made by the client test
# `population_soak` with PZ_SOAK_SAVE.
[ -n "$PZ_CORPSE_SAVE" ] && sel corpsesave && {
  server_case corpsesave ChunkSaveProbe "$PZ_CORPSE_SAVE"
  rm -f tests/golden/engine/corpsesave.*.sha256
}
