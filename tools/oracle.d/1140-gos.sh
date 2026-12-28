# Global object systems (gos_*.bin): the player's five real files, a file the ORIGINAL writer makes and hand-made broken
# ones; the second argument is the folder the probe (re)writes those crafted files into (tests/gos_crafted, our own
# data, committed) for the Rust side to read
sel gos && server_case gos GosProbe "$PZ_SAVE" "$HERE/tests/gos_crafted"
