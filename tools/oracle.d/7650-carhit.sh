# carhit: a zombie of the ORIGINAL (ZombieAiProbe `ragdoll=1`) that a car drives into: BaseVehicle.checkNetworkCollision,
# hitCharacter and VehiclePedestrianContactTracking on the car's side, IsoZombie.onHitByVehicle, the vehicleCollision states
# and the ragdoll on the zombie's; slow, fast, sideways, from behind and driven over; the car has no body in the physics
# library, so its push on the ragdoll's bones is not here
sel carhit && server_case carhit ZombieAiProbe \
  "zai:21:300:1.5:0:force:ragdoll=1:car=20,0.4,-6,0,10" "zai:22:300:1.5:0:force:ragdoll=1:car=20,0.4,-6,0,3" \
  "zai:23:400:-6.0:0.5:force:ragdoll=1:car=20,-6,0.4,14,0" "zai:24:300:1.5:0:force:ragdoll=1:car=20,0.4,-6,0,16,d" \
  "zai:25:300:1.5:0:hit10@Base.BaseballBat@0.1:ragdoll=1:car=60,0.8,-6,0,6,d" "zai:26:300:1.5:0:force:car=20,0.4,-6,0,7,d"
