# cutawaymask: the ORIGINAL IsoGridSquare.DoCutawayShader / DoCutawayShaderSprite (which cutaway texture and source rectangle
# masks a wall), hasCutawayCapableWallNorth / West and calculateCutawayOutlineAlpha over the REAL tile definitions: the GL calls
# in the two methods' bytecode are rewritten to a logging probe, every other call is the original's own. Arg: a scratch cache dir.
sel cutawaymask && run_case cutawaymask CutawayMaskProbe "$HERE_J/target/oracle/cutawaymask-scratch"
