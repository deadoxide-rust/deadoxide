# the climbs of a lunging zombie over hoppable fences in all four directions and through an open or smashed window
# (ClimbOverFenceState, ClimbThroughWindowState), and a bumped zombie (BumpedState). The scenarios force what the same
# way on both sides: the player stand-in is moved (move=), a window starts open (open=1), the bump type is set (bump=).
# The probe's animation keys come from this machine's libjassimp: on arm64 some rotation keys differ by one ulp from the
# x86-64 build the port follows (see animscene), so the scenarios keep to clips without such a key.
sel zombieclimb && server_case zombieclimb ZombieAiProbe \
  "zai:320:700:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5" \
  "zai:321:600:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,100,8280.5,11677.5" \
  "zai:325:700:0.0:14.0:force:chunks=1034,1460:at=8280.5,11681.0:move=12,8280.5,11686.5,125,8280.5,11690.0" \
  "zai:350:700:-22.0:0.0:force:chunks=1032,1458:at=8256.5,11670.5:move=12,8261.5,11670.5,125,8265.5,11670.5" \
  "zai:351:700:-21.0:0.0:force:chunks=1032,1458:at=8261.5,11670.5:move=12,8256.5,11670.5,125,8252.5,11670.5" \
  "zai:330:500:5.0:-1.0:force:at=8285.5,11670.5:open=1:thump=100000,8285,11669:move=12,8285.5,11667.5" \
  "zai:333:600:5.0:-2.0:force:at=8285.5,11667.5:open=1:thump=100000,8285,11669:move=12,8285.5,11671.5,100,8285.5,11673.5" \
  "zai:300:3300:-6.0:3.0:force:at=8285.5,11669.4:thump=5,8285,11669:move=2645,8285.5,11672.0,2660,8285.5,11666.5,2900,8285.5,11664.5" \
  "zai:340:400:2.0:-0.5:force:at=8285.5,11669.4:bump=20,left,120,right"
