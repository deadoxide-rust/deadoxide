# continuedsave: a save of the original the port went on with (something built, looted, dropped and taken apart), loaded
# by the original and by the port. PZ_CONTINUED_SAVE names it, made by the zomboid-scene test `continued_world` with
# PZ_CONTINUED_OUT; without it the case is skipped. No golden hash: the save is not in the repository.
[ -n "$PZ_CONTINUED_SAVE" ] && sel continuedsave && {
  server_case continuedsave ChunkSaveProbe "$PZ_CONTINUED_SAVE"
  rm -f tests/golden/engine/continuedsave.*.sha256
}
