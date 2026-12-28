# storyselect: the ORIGINAL story selection of zombie.randomizedWorld with the story bodies skipped (StoryTraceAgent):
# every building and dead survivor story's isValid on real BuildingDefs, RandomizedBuildingBase.ChunkLoaded, RBBasic's
# dead survivor pick, IsoChunk.canAddRandomCarCrash and RandomizedVehicleStoryBase.doRandomStory with every vehicle
# story's isValid, over tests/story_select_scenarios.txt. See the header of tests/original_probe/StorySelectProbe.java.
if sel storyselect; then
  mkdir -p target/original-probe/storytrace && javac -nowarn -encoding UTF-8 -d target/original-probe/storytrace tests/original_probe/StoryTraceAgent.java \
    && printf 'Premain-Class: StoryTraceAgent\n' >target/original-probe/storytrace.mf \
    && jar --create --file target/original-probe/storytrace.jar --manifest target/original-probe/storytrace.mf -C target/original-probe/storytrace . \
    && { jvm_agent="$HERE_J/target/original-probe/storytrace.jar"; server_case storyselect StorySelectProbe "$HERE_J/tests/story_select_scenarios.txt"; jvm_agent=; } \
    || { echo "FAIL storyselect (StoryTraceAgent)"; fail=1; }
fi
