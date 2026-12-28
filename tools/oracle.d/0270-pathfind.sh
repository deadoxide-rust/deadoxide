# the ORIGINAL zombie.pathfind in the booted server over real chunks of Rosewood (PathProbe): LineClearCollideMain, the
# vanilla PolygonalMap2.lineClearCollide/canStandAt of seeded random segments (lcc:<cx1>:<cy1>:<cx2>:<cy2>:<n>:<seed>, chunk
# rectangles plus a one-chunk ring; floors 0..2, the four collision flags, short/long/anywhere targets, centred or not)
sel pathfind && server_case pathfind PathProbe \
  "lcc:1033:1457:1038:1462:4000:7" "lcc:1008:1448:1015:1455:4000:11"
