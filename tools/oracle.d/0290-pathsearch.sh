# seeded path requests answered by the ORIGINAL Java PolygonalMap2 (HLAStar over chunk regions and staircases, VGAStar over
# squares, cleanPath, smoothPath for players, fixPathZ): zombie, crawler and player movers, random points and walkable squares
# (:sq) up to 24 squares and 2 levels apart; every node as Float.toString plus its flags
sel pathsearch && server_case pathsearch PathProbe \
  "psearch:1033:1457:1038:1462:100:7:zombie" "psearch:1033:1457:1038:1462:100:8:player" \
  "psearch:1033:1457:1038:1462:150:21:zombie:sq" "psearch:1033:1457:1038:1462:150:22:player:sq" \
  "psearch:1033:1457:1038:1462:100:23:crawler:sq" "psearch:1008:1448:1015:1455:150:24:player:sq" \
  "psearch:1008:1448:1015:1455:150:25:zombie:sq"
