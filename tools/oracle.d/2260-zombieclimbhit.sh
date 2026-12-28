# IsoZombie.Hit on a zombie in ClimbOverFenceState / ClimbThroughWindowState (zombieclimb's scenarios with zombiehit's hits):
# checkClimbOverFenceHit, checkClimbThroughWindowHit and climbFenceWindowHit in the four directions, before the climb has
# started, during it and after the fall, and the `hitreaction-fencewindow` state it leads to
sel zombieclimbhit && server_case zombieclimbhit ZombieAiProbe \
  "zai:320:700:0.0:14.9:hit150@Base.BaseballBat@1.0:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5" \
  "zai:320:500:0.0:14.9:hit121@Base.LeadPipe@1.0:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5" \
  "zai:321:600:0.0:14.9:hit170,260@Base.BareHands@1.0:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,100,8280.5,11677.5" \
  "zai:325:500:0.0:14.0:hit190@Base.LeadPipe@1.0@c:chunks=1034,1460:at=8280.5,11681.0:move=12,8280.5,11686.5,125,8280.5,11690.0" \
  "zai:350:500:-22.0:0.0:hit130@Base.BaseballBat@1.0:chunks=1032,1458:at=8256.5,11670.5:move=12,8261.5,11670.5,125,8265.5,11670.5" \
  "zai:351:500:-21.0:0.0:hit190@Base.BaseballBat@1.0:chunks=1032,1458:at=8261.5,11670.5:move=12,8256.5,11670.5,125,8252.5,11670.5" \
  "zai:330:400:5.0:-1.0:hit100@Base.BaseballBat@1.0:at=8285.5,11670.5:open=1:thump=100000,8285,11669:move=12,8285.5,11667.5" \
  "zai:333:500:5.0:-2.0:hit110,300@Base.LeadPipe@1.0:at=8285.5,11667.5:open=1:thump=100000,8285,11669:move=12,8285.5,11671.5,100,8285.5,11673.5"
