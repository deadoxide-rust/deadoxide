# ParameterFootstepMaterial / ParameterFootstepMaterial2 (zombie.audio.parameters, calculateCurrentValue) of a player on
# crafted squares over the booted server's tile definitions: every FootstepMaterial / stairs / trash / leaves sprite
# alone on a square, then crafted combinations (last material object wins, stairs fall back to Wood, broken glass,
# trash before leaves, the puddle thresholds, the Upstairs test with one FMOD listener). FootstepProbe.java documents
# the lines; the Rust half is pz-dump footstep (crates/zomboid-engine/src/zombie/audio/footstep.rs).
sel footstep && server_case footstep FootstepProbe
