# zombie.iso.worldgen.roads: RoadGenerator over the game's worldgen.roads config inside the booted server,
# the real meta grid bounds, with sorted output (the Delaunay edge set and the HashSet orders behind it are
# identity-hash based and not reproducible between JVM runs)
sel wgroads && server_case wgroads WgRoadsProbe
