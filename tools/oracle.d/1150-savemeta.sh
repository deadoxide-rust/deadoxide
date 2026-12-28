# Small world-level files (map_worldgen.bin, map_symbols.bin, statistics.bin, metadata.bin): the real files, the ones the
# ORIGINAL writers make, hand-made broken ones and the writer file cut at every length (tests/savemeta_crafted)
sel savemeta && server_case savemeta SaveMetaProbe "$PZ_SAVE" "$HERE/tests/savemeta_crafted"
