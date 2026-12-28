# cutaway: the ORIGINAL FBORenderCutaways (wall cutaway of the FBO chunk renderer), IsoCell.SetCutawayRoomsForPlayer /
# GetBuildingsInFrontOfCharacter / GetSquaresAroundPlayerSquare, IsoGridOcclusionData and the IsoGridSquare cutaway flags
# over the chunk window of chunkload, then a player walking the positions of tests/cutaway_walk.txt (fixed clock through
# ClockAgent, visibility all false). See the header of tests/original_probe/CutawayProbe.java.
if sel cutaway; then
  mkdir -p target/original-probe/clock && javac -nowarn -encoding UTF-8 -d target/original-probe/clock tests/original_probe/ClockAgent.java \
    && printf 'Premain-Class: ClockAgent\n' >target/original-probe/clock.mf \
    && jar --create --file target/original-probe/clock.jar --manifest target/original-probe/clock.mf -C target/original-probe/clock . \
    && { jvm_agent="$HERE_J/target/original-probe/clock.jar"; server_case cutaway CutawayProbe "$PZ_SAVE" 8036 11561 19 0 0 77 62 "$HERE_J/tests/cutaway_walk.txt"; jvm_agent=; } \
    || { echo "FAIL cutaway (ClockAgent)"; fail=1; }
fi
