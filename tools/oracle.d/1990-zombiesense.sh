# the zombie's senses (upstream slice E65m): WorldSoundManager, RespondToSound (also behind a wall, with Math.random
# seeded), spotted (new and old logic), ZombieGroupManager and the active/inactive phases
if sel zombiesense; then
  jvm_extra="--add-opens=java.base/java.lang=ALL-UNNAMED"
  server_case zombiesense ZombieSenseProbe
  jvm_extra=
fi
