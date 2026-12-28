# zombie.characters.action.ActionContext: the real context of an action group on a scripted owner, a seeded random walk
# over the variables and events its conditions test (state, child states, previous state, peekNextState, callbacks,
# canTransitionToState); the clip table of the human skeleton (clips); the real AdvancedAnimator (AnimLayer, LiveAnimNode,
# node selection, transitions, blends, track events) of an animation set on a scripted character, a seeded random walk over
# the variables its conditions read and the states (anim:<set>:<seed>:<ticks>[:state,..]), and the real zombie ticked alone
# with its ActionContext and animator (zanim:<seed>:<ticks>); see ActionContextProbe
sel actioncontext && server_case actioncontext ActionContextProbe \
  "ctx:zombie:11:4000" "ctx:zombie:12:4000" "ctx:zombie-crawler:13:3000" "ctx:player:14:6000" "ctx:player:15:6000" \
  "ctx:player-vehicle:16:3000" "ctx:rabbit:17:2000" "clips" \
  "zanim:12345:1200" "zanim:7:600" \
  "anim:zombie:51:1500" "anim:zombie:52:1500:idle,lunge,staggerback,staggerback-knockeddown,getup,getup-fromonback,getup-fromonfront,getup-fromsitting,walktoward,attack,hitreaction" \
  "anim:zombie-crawler:61:1200" \
  "anim:player:41:1500:idle,aim,aim-strafe,run,sprint,strafe,movement,melee,ext" "anim:player:43:1500" \
  "anim:player:45:1500:idle,movement,run,sprint,strafe,melee,actions,aim,aim-strafe,ext,sneak" "anim:player-vehicle:62:1200"
