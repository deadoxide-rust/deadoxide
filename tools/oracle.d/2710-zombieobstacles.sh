# E65o: zombie obstacle branches — cognition=1 door/window opening (incl. vanilla 42.21.0 ToggleDoorActual NPE),
# lungeThroughDoor (LosUtil.lineClearCollide), sheet-metal & metal-bar barricade damage/destruction, sprinter fence
# climb, broken-glass blood in ClimbThroughWindowState, crawler BrokenFences.destroyFence, and BentFences.bendFence
sel zombieobstacles && server_case zombieobstacles ZombieAiProbe \
  "zai:401:115:7.0:-6.5:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=0" \
  "zai:402:260:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=0" \
  "zai:403:2400:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=1:strength=1:crowd=20,8287.5,11665.8" \
  "zai:404:900:7.0:-6.3:none:at=8287.5,11665.4:thump=5,8287,11665:lock=1:strength=1:crowd=20,8287.5,11665.8" \
  "zai:405:450:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:cognition=1:lock=0" \
  "zai:406:600:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:metal=1,0,2508" \
  "zai:407:700:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:metal=1,0,6" \
  "zai:408:700:-6.0:3.0:none:at=8284.4,11667.5:thump=5,8284,11667:metal=2,0,6" \
  "zai:409:450:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5:speed=1" \
  "zai:410:340:5.0:-1.0:force:at=8285.5,11670.5:open=1:glass=1:thump=100000,8285,11669:move=12,8285.5,11667.5" \
  "zai:301:950:3.0:13.0:hit20@Base.BaseballBat@1.0@ck:chunks=1034,1460:at=8283.5,11686.2:crowd=8,8283.5,11685.6:walk=450,8283,11683:thumpobj=100000,8283,11685:objdmg=2" \
  "zai:412:300:28.0:34.0:force:chunks=1038,1462:at=8308.5,11706.6:thumpobj=5,8308,11706:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8307,11706" \
  "zai:413:300:18.0:-1.0:force:chunks=1036,1458:at=8298.5,11671.6:thumpobj=5,8298,11671:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8297,11671" \
  "zai:414:400:28.0:34.0:force:chunks=1038,1462:at=8308.5,11706.8:walk=15,8308,11704:thumpobj=100000,8308,11706:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8307,11706"
