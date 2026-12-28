#!/bin/sh
# Compile the physics bridge's Java host (our own sources, no game class) into classes/, which the engine embeds: the
# game ships a JRE without javac. Run it after changing a source; `embedded_classes_are_current` checks the hash.
set -e
cd "$(dirname "$0")"
rm -rf classes
javac --release 17 -d classes BulletBridgeMain.java zombie/core/physics/Bullet.java zombie/debug/DebugLog.java zombie/core/skinnedmodel/model/SkeletonBone.java
cat BulletBridgeMain.java zombie/core/physics/Bullet.java zombie/debug/DebugLog.java zombie/core/skinnedmodel/model/SkeletonBone.java \
  | tr -d '\r' | sha256sum | cut -d' ' -f1 > classes/sources.sha256
