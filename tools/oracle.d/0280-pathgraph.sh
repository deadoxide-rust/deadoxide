# the pathfinder's own cache in JAVA mode (PathfindNative.useNativeCode = false): zombie.pathfind.Square bits/cost/sloped
# surface of every square of two chunk rectangles (SquareUpdateTask.getBits via ChunkUpdateTask), and the high-level data
# (HLChunkLevel regions with their edge masks, staircases, sloped surfaces) of every chunk level
sel pathgraph && server_case pathgraph PathProbe \
  "pgraph:1033:1457:1038:1462" "pgraph:1008:1448:1015:1455"
