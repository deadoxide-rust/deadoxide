# isoregiondata/datachunk_*.bin and RegionHeader.bin (the saved part of IsoRegions): IsoRegionWorker.loadSaveMap on the real folder
# and on the scenario folders of tests/isoregion_crafted (the ORIGINAL writer's files and hand-made ones, written by the probe)
sel isoregion && server_case isoregion IsoRegionProbe "$PZ_SAVE" "$HERE/tests/isoregion_crafted"
