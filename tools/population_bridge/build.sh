#!/bin/sh
# Compile the population bridge's Java host (our own sources, no game class) into classes/, which the client embeds: the
# game ships a JRE without javac. Run it after changing a source; `embedded_classes_are_current` checks the hash.
set -e
cd "$(dirname "$0")"
rm -rf classes
javac --release 17 -d classes PopulationBridgeMain.java zombie/MapCollisionData.java zombie/popman/ZombiePopulationManager.java
cat PopulationBridgeMain.java zombie/MapCollisionData.java zombie/popman/ZombiePopulationManager.java \
  | tr -d '\r' | sha256sum | cut -d' ' -f1 > classes/sources.sha256
