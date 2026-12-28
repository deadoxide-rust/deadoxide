# the same requests answered by libPZPathFind (PathfindNative.useNativeCode = true, the game's default; x86-64
# float arithmetic): the chunk rectangle 1033..1038 x 1457..1462 (zombie, player, crawler movers) and the native square bits.
# Multi-level requests of the region 1008..1015 x 1448..1455 differ in a tie of the last nodes (11 of 800): not in this case
sel pathfindnative && server_case pathfindnative PathProbe \
  "nbits:1033:1457:1038:1462" \
  "psearch:1033:1457:1038:1462:100:8:player:native" "psearch:1033:1457:1038:1462:150:21:zombie:sq:native" \
  "psearch:1033:1457:1038:1462:150:22:player:sq:native" "psearch:1033:1457:1038:1462:100:23:crawler:sq:native"
