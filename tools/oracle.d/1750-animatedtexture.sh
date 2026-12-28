# animatedtexture: the loading screen's walking man. The ORIGINAL ImageData(InputStream) decode of an APNG (PNGDecoder's
# decodeFrame: every frame composited with its dispose and blend ops: width, height, frame count, each frame's fcTL fields
# and the CRC32 of its whole RGBA buffer) for media/ui/Progress/{MaleWalk2,MaleSprint06,MaleDoor}.png and three synthetic
# APNGs (every dispose/blend op, delay 0 and a zero denominator), then the ORIGINAL AnimatedTexture.render's frame selection
# (renderTimeMs, lastRenderTimeMs, msPerTick, the clamp) over a fixed sequence of render times. AnimatedTextureAgent replaces,
# inside AnimatedTexture only, System.currentTimeMillis by the probe's clock and the GL draw by a log line; the TextureIDs'
# GL upload and the asset loader's threads are not covered. See the header of tests/original_probe/AnimatedTextureProbe.java.
if sel animatedtexture; then
  mkdir -p target/original-probe/animclock && javac -nowarn -encoding UTF-8 -cp "$ROOT/projectzomboid.jar" -d target/original-probe/animclock tests/original_probe/AnimatedTextureAgent.java \
    && printf 'Premain-Class: AnimatedTextureAgent\n' >target/original-probe/animclock.mf \
    && jar --create --file target/original-probe/animclock.jar --manifest target/original-probe/animclock.mf -C target/original-probe/animclock . \
    && { jvm_agent="$HERE_J/target/original-probe/animclock.jar"; game_case animatedtexture AnimatedTextureProbe; jvm_agent=; } \
    || { echo "FAIL animatedtexture (AnimatedTextureAgent)"; fail=1; }
fi
