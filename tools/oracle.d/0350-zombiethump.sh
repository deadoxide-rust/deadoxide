# E65f: `ThumpState` against map windows and doors and against plank barricades. Forced the same way on both sides: the
# thump target (`thump=`), a straight walk to a sound (`walk=`: the path finder's turn is switched off), the lore
# Strength, standing zombies beside a door, and the barricade with its planks' health
sel zombiethump && server_case zombiethump ZombieAiProbe \
  "zai:300:2760:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669" \
  "zai:300:600:-6.0:3.0:none:at=8285.5,11668.5:thump=5,8285,11669" \
  "zai:301:3200:-6.0:3.0:none:at=8284.6,11667.5:thump=5,8284,11667" \
  "zai:302:600:-6.0:3.0:none:at=8287.5,11669.5:thump=40,8287,11669" \
  "zai:303:600:2.0:-4.0:force:at=8285.5,11669.4:thump=5,8285,11669" \
  "zai:304:1500:5.0:3.0:none:at=8285.5,11668.5:thump=100000,8285,11669:walk=5,8285,11671" \
  "zai:305:700:5.0:3.0:none:at=8287.5,11664.4:thump=100000,8287,11665:walk=5,8287,11667" \
  "zai:300:2400:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:strength=1:crowd=20,8287.5,11665.8" \
  "zai:306:1100:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:barricade=2,0,6" \
  "zai:307:3300:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:barricade=1,1,6" \
  "zai:308:700:5.0:3.0:none:at=8285.5,11668.5:thump=100000,8285,11669:walk=5,8285,11671:barricade=4,1" \
  "zai:309:900:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:barricade=1,0,6" \
  "zai:310:700:-6.0:3.0:none:at=8284.4,11667.5:thump=5,8284,11667:barricade=3,0,3"
