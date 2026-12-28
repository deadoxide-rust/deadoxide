-- mapzones: zones over the west edge of the "Muldraugh, KY" map (x = 0, near y = 7800), so cutting the map's cells out
-- of them leaves pieces, and calls the vanilla handlers never make.
local world = getWorld()
local grid = world:getMetaGrid()
local function class(o) emit(o == nil and "nil" or "zone") end
local function fails(f) emit("ok=" .. tostring(pcall(f))) end

class(world:registerZone("edgeRect", "TestRect", -40, 7750, 0, 900, 700))
class(world:registerZone("outside", "TestRect", -500, -500, 0, 100, 100))
class(world:registerZoneNoOverlap("inside", "TestRect", 10, 7810, 1, 5, 5))
class(world:registerZone("empty", "TestRect", 30, 7830, 0, 0, 0))
class(grid:registerGeometryZone("poly", "TestPoly", 0, "polygon", {-100,7700, 200,7720, 260,7950, 40,8120, -90,8000}, nil))
class(grid:registerGeometryZone("polyCcw", "TestPoly", 0, "polygon", {-90,8000, 40,8120, 260,7950, 200,7720, -100,7700}, nil))
class(grid:registerGeometryZone("concave", "TestPoly", 0, "polygon", {-60,8200, 100,8200, 100,8500, -60,8500, 20,8350}, nil))
class(grid:registerGeometryZone("line", "TestLine", 0, "polyline", {-50,7820, 90,7860, 150,7770}, {LineWidth = 7}))
class(grid:registerGeometryZone("thin", "TestLine", 0, "polyline", {-50,7820, 90,7860}, nil))
class(grid:registerGeometryZone("points", "TestPoint", 0, "point", {12,7812, -12,7788}, nil))
class(grid:registerGeometryZone("path", "Animal", 0, "polyline", {-20,7810, 300,7840}, {Action = "Follow", AnimalType = "deer"}))
class(world:registerVehiclesZone("edge", "ParkingStall", -20, 7780, 0, 60, 60, {Direction = "N", FaceDirection = true}))
class(world:registerVehiclesZone("other", "NotVehicle", 1, 1, 0, 5, 5, nil))
class(world:registerMannequinZone("m", "Mannequin", -5, 7805, 0, 10, 10, {Female = true, Direction = "E", Outfit = "Nurse", Pose = "pose01"}))
fails(function() world:registerAnimalZone("a", "Animal", -5, 7805, 0, 300, 10, {Action = "Eat"}) end) -- the original has no such method
class(grid:registerWorldGenZone("w", "WorldGen", -5, 7805, 0, 300, 10, {Rocks = false}))
world:registerRoomTone("t", "RoomTone", 700, 700, 0, 1, 1, {RoomTone = "Generic", EntireBuilding = true})
world:registerSpawnOrigin(-1, 5, 5, 5, nil)
world:registerWaterFlow(-10.7, 20.9, 400, 0.3)
world:registerWaterZone(20, 20, 10, 10, 2, 0)
fails(function() world:registerVehiclesZone("bad", "Vehicle", 1, 1, 0, 5, 5, {Direction = "Up"}) end)
fails(function() Basements.getAPIv1():addAccessDefinitions(" ", {}) end)
fails(function() Basements.getAPIv1():addBasementDefinitions("test", {b = {width = 3}}) end)
Basements.getAPIv1():addSpawnLocations(" test ", {{x = 1.9, y = 2, stairDir = "N", choices = {" a ", " ", 3}, access = "x"}, {x = 3, y = 4, z = -1}})
world:checkVehiclesZones()
world:removeZonesForLotDirectory("no such map")
world:removeZonesForLotDirectory("muldraugh, ky")
