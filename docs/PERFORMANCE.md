# Streaming and rendering performance

The desktop renderer still draws original sprites and depth maps. It does
not replace them with approximate meshes or reduce the simulation tick rate.

This file is the port's performance record: the plan and status first (what is being done, what comes later), then the
older measurement rounds. Same rule as the rest of the repo: no claim without a measurement you ran, and the real game
is the specification. A change that only moves *when* or *where* work runs (a thread, a cache) must leave the oracle
cases byte-identical; a change that alters what a frame shows (a held re-bake, a budget) is an opt-in switch whose
"off" is the original behaviour, and says so here.

Ideas credited to **PZ_Optimization** come from github.com/xD3I/PZ_Optimization (class overrides for the Java game, by
xD3I). That repository has no licence: only the ideas are used, never its code or text. Its numbers are for the Java
game on 42.22 and do not transfer; every number in this file is the port's own.

## Plan and status

### Window baseline (2026-12-13, Windows 11, RX 9070 XT, 165 Hz Fifo, release, `32_45 --no-zombies`, 1500 frames, standing)

```sh
zomboid-client .. 32_45 --no-zombies --profile --profile-frames 1500 --profile-output fp.csv --memory-profile-output mem.csv
```

(Run a copy of the exe from a temp folder when other sessions build in the same `target/`: a running exe cannot be
overwritten on Windows and their build fails.)

| Configuration | mean fps | p50 | p95 | max |
|---|---|---|---|---|
| default | 81 | 6.3 ms | 28.3 ms | 79 ms |
| `--no-light` | 96 | 7.4 ms | 26.7 ms | 59 ms |
| `ZOMBOID_NO_CUTAWAY=1` | 84 | 6.3 ms | 28.5 ms | 85 ms |
| `--no-light` + `ZOMBOID_NO_CUTAWAY=1` | **165** (vsync) | 6.1 ms | 6.5 ms | 9 ms |

- The cost is CPU in the `draw` phase (GPU wait 0): ordinary frames ~6 ms, one frame in 3-4 at 25-30 ms.
- Cause: `CutawayView::update` (`crates/zomboid-scene/src/cutaway_view.rs`) runs on the render thread every frame: the
  whole-window vision pass (`LightingState::update`) whenever `vis_key` changes (exact bits of the look vector, cone and
  perception distance), then the colour pass and `check_lights` (a HashMap of every square of the window), then the
  re-render of every chunk whose light changed, all in that frame. The original runs this in `zombie.iso.LightingThread`
  (its own thread, `Thread.sleep(13L)` between passes) and the render never waits for it.
- Memory: steady after load, no leak over 75 s of walking: ~2.2 GB working set, 3.7 GB private. Accounted by the
  client: GPU pages 785 MB (budget 1.5 GB), decoded texture pages 256 MB (budget full), atlas 73 MB, FBOs 103 MB, the
  4065 lot headers 56 MB, depth caches ~67 MB. Not accounted: Lua states, animation clips, WorldGen, the population
  grid, the world held twice (streamer worker + scene mirror).

### In progress: lighting and cutaway off the render thread (branch `feat/perf-lighting-load`)

| Step | Origin | Kind | Status |
|---|---|---|---|
| Vision + colour lighting pass on a worker; the frame uses the last finished pass | the original's `LightingThread` | parity: same results, the original's timing | **done** (window only; `--no-lighting-thread` keeps it inline) |
| Lighting-only chunk re-renders spread over frames (a budget per frame) | PZ_Optimization `lightingRebakeBudget` | opt-in (old light for a few frames) | planned |
| View-cone polygon (`VisibilityPolygon2`) on the worker | PZ_Optimization `visPolyAsync` | parity | planned |
| Buildings-in-front scan every N frames while square and facing are unchanged; wall visits within a radius | PZ_Optimization `gridStackInterval`, `cutawayRadius` | opt-in | planned |

The lighting thread (`CutawayView::set_lighting_thread`, called by the window with `PerformanceSettings.lightingFps` =
15): the main thread hands it a job (a new window's fed squares, the player, the sky and the `checkLights` lights) at
most every 1000/15 ms and only when an input changed; the thread runs the vision pass, the seen-square diff, the colour
pass and the changed-chunk diff of the light map, and publishes a `VisSnapshot` (the flag bytes the cutaway reads) and
the light map. The frame never waits, except for the very first pass of a session, so the first frame is lit as
before. `--shot`, `pz-dump` and the tests do not call it and stay on the inline path, byte for byte.

Measured (same build, same setup as the baseline above, 1500 frames standing):

| Mode | mean fps | p50 | p95 | p99 | max | `CutawayView::update` mean / p95 / max |
|---|---|---|---|---|---|---|
| inline (`--no-lighting-thread`) | 104 | — | 22.1 ms | — | 78 ms | 5.81 / 17.4 / 26.8 ms (colour pass 4.5 ms mean, vision 0.4 ms) |
| lighting thread | **164** (vsync) | 6.06 ms | 8.46 ms | 8.98 ms | 19.9 ms | 1.18 / 2.94 / 6.5 ms |

- The colour pass was the cost, not the vision pass. What is left on the render thread is feeding a job
  (`check_lights` over the window, up to 4.5 ms when it runs) and the cutaway walk (~0.9 ms).
- The chunk re-render after a light change (`refresh_cutaway`) measured ~0 ms standing (max 2 ms), so the re-bake budget
  stays planned until a measurement (walking, a lamp toggled, lightning) shows it matters.
- Image check: frames 300-302 at 1280x720, thread vs inline, differ in ~1,700 pixels (0.19%): the player sprite and
  single pixels along the view-cone edge. Two inline runs differ in ~850-1,400 pixels in the same places (the cone and
  the animation already depend on the frame clock), so the thread adds about one 15 Hz step of cone lag, the
  original's own behaviour. No cell lit differently was found.

### In progress: load time (click to first world frame ~11 s, docs/PORT.md "Start-of-world timing")

| Step | Origin | Kind | Status |
|---|---|---|---|
| Cache of the parsed `.X` clip names and durations: a memo for the process plus a file on disk | PZ_Optimization `animClipCache` | parity (keyed by path, size, mtime; `animclips` oracle OK) | **done**, small gain (below) |
| Texture pack page index | PZ_Optimization `packIndex` | parity | measure first |
| Lua chunks compiled once, in parallel, cached by name + contents | PZ_Optimization `luaPrecompile` | parity | measure first |
| Script comment stripping in one pass (the original is quadratic) | PZ_Optimization `scriptParserFast` | parity, script oracle | measure first |
| Chunk square recalculation in parallel, published in queue order | PZ_Optimization `parallel`/`workers` | parity, chunk oracles | measure first |

The clip cache (`animation_clips.rs`): before, the 2,209 `.X` files of `Human` (508 MB) were parsed for their clip names
and durations by every `AnimationClips::load` of a start (player, zombie renderer, menu avatar), and the take-once
preparse made the later loads parse again. Now one memo serves the whole process and `x_animations.v1.bin` (320 KB;
`%LOCALAPPDATA%\zomboid-rs` on Windows, `$XDG_CACHE_HOME/zomboid-rs` on Linux, `ZOMBOID_RS_CACHE` overrides it, empty
turns it off) serves the next start. Any file whose size or mtime changed is parsed again; a damaged cache file is
ignored. Measured (window, `32_45 --no-zombies --start-phases`): `PlayerLocomotionAssets::load` 1.90 s -> 1.65 s; launch to
first world frame 16.0-17.4 s off vs 15.4-15.8 s warm (2 runs each, noisy). The rest of that phase is the on-demand
keyframe parse (`with_keyframes`), not cached yet: the next candidate here, measured first.

### The original's loaded circle, and the port beside it (2026-12-23)

*Resposta curta (pt-BR):* o círculo de chunks em volta do jogador **não é só textura nem só zumbi: é o mundo vivo**.
O jogo carrega do disco todos os quadrados e objetos dessa área, liga colisão, caminhos, luz e física, e atualiza cada
chunk a cada quadro. As **texturas** de chunk são feitas só para o que está **na tela**. Os **zumbis** só existem de
verdade dentro da área; fora dela viram registros leves de uma simulação nativa separada.

Read from the decompiled Java of 42.23; nothing in this list was timed in the original.

- **Size**: `IsoChunkMap.CalcChunkWidth` = `(int) (13 * max(w / 1920, h / 1080, at most 1) * 1.5)`, made odd, at most 19:
  19x19 chunks from 1920x1080 up, 13x13 at 1280x720.
- **Loading**: the `World Streamer` thread reads the chunk (`WorldStreamer.threadLoop`, `DoChunk`, `IsoChunk.LoadChunk`); the
  main thread takes `1 + queue * 3 / gridWidth` of them a frame (`IsoChunkMap.updateInternal`) and finishes them
  (`IsoChunk.doLoadGridsquare`: objects, erosion, the Lua `LoadGridsquare`, collision, population, paths, room lights).
- **Every frame**: every chunk of the grid is updated; the light covers the whole grid (`LightingThread`, `lightingFps`
  15, native `LightingJNI`).
- **Textures**: `FBORenderCell.checkNewlyOnScreenChunks` makes a colour + depth texture per chunk and pair of levels only for
  chunks on the screen, draws it again when dirty, and `FBORenderLevels.freeFBOsForLevel` lets it go.
- **Zombies**: real inside the grid; outside, virtual records of `ZombiePopulationManager`, updated on
  `MapCollisionData.MCDThread` (10 times a second). What the native library computes for them is **UNKNOWN**.
- **UI**: with `UIManager.useUiFbo` (option `uiRenderOffscreen`, on by default) `Core.StartFrameUI` draws the UI at most
  `uiRenderFPS` (60) times a second and shows the last picture between.

**The port's area is the original's since 2026-12-26** (`calc_chunk_width`; `--stream-radius` changes it; the light and cutaway window has the
same size). Runs without the menu keep 9x9. The rows below are older: 9x9 unless they say otherwise. The present numbers and the original's:
`COMPATIBILITY.md`, "The original's 19x19 map in less memory".

### CPU, RAM, VRAM and load round (2026-12-23, branch `feat/perf`)

Conditions: Ryzen 7 5700X, RX 9070 XT, 16 GB, Windows 11; `tools/perf_run.py` over a copy of the save
`Apocalypse/2026-12-23_16-33-06` (indoors, **no zombies**: a continued save has no population yet), 60 fps cap, sound muted,
the Survival Guide and the character window open as the save starts them; 10 s standing, 30 s walking, 8 s with the inventory.
"Work" is the CPU time of a frame without the wait for the cap. "Private" counts the video card's memory mapped into the
process; the RAM really held is the working set (WS).

```sh
python tools/perf_run.py --exe <zomboid-client.exe> --save <save folder> --name <run> --size 1280x720 --fps 60 [-- client args]
```

| Run | first world frame | standing: work mean / p95 / p99 / max | walking: work mean / p95 / p99 / max | CPU cores standing / walking | WS standing / walking | VRAM walking | GPU |
|---|---|---|---|---|---|---|---|
| 1280x720 before | 24.8 s | 11.84 / 13.1 / 14.5 / 1244 ms | 9.98 / 16.4 / 22.4 / 26.7 ms | 0.81 / 1.10 | 1735 / 1803 MiB | 1614 MiB | 1.7 % |
| 1280x720 before, nothing beside it | 22.0 s | 7.49 / 10.6 / 12.6 / 13.6 ms | 8.93 / 14.7 / 19.4 / 27.7 ms | 0.78 / 0.99 | 1734 / 1800 MiB | 1592 MiB | 1.8 % |
| 1280x720 after | 17.4 s | 6.16 / 10.0 / 12.2 / 13.4 ms | 6.92 / 13.5 / 18.3 / 26.7 ms | 0.70 / 0.90 | 1417 / 1465 MiB | 1636 MiB | 1.6 % |
| 2560x1440 before | 30.9 s | 13.45 / 14.9 / 18.2 / 1138 ms | 10.07 / 15.5 / 19.9 / 28.5 ms | 1.03 / 1.06 | 1776 / 1836 MiB | 2195 MiB | 3.8 % |
| 2560x1440 before, second run | 23.2 s | 8.36 / 11.3 / 13.5 / 14.9 ms | 10.92 / 18.4 / 23.8 / 44.7 ms | 0.76 / 1.12 | 1771 / 1848 MiB | 2121 MiB | 3.7 % |
| 2560x1440 after | 18.3 s | 6.55 / 9.8 / 11.9 / 14.6 ms | 8.41 / 15.0 / 21.0 / 29.2 ms | 0.70 / 0.98 | 1457 / 1522 MiB | 2133 MiB | 3.7 % |
| 2560x1440 after, second run | 19.4 s | 5.82 / 8.5 / 11.0 / 138 ms | 6.70 / 13.2 / 16.9 / 24.6 ms | 0.63 / 0.88 | 1453 / 1532 MiB | 2129 MiB | 3.5 % |
| 1280x720 after, the original's 13x13 (`--stream-radius 6`) | 18.9 s | 5.85 / 8.5 / 9.8 / 11.9 ms | 8.29 / 15.6 / 21.4 / 31.6 ms | 0.62 / 1.09 | 1470 / 1550 MiB | 1774 MiB | 1.6 % |
| 2560x1440 after, the original's 19x19 (`--stream-radius 9`) | 20.6 s | 5.98 / 8.6 / 10.7 / 11.2 ms | 8.30 / 16.1 / 22.0 / 61.9 ms | 0.64 / 1.00 | 1601 / 1700 MiB | 2369 MiB | 3.6 % |

- Other sessions' `rustc`/`java` ran beside every run except the marked one, so load times and worst frames are noisy; WS is not. The
  1.1-1.2 s standing maximum of "before" is the frame after the click; it falls in the phase or just before it.
- The "second run" pair asked for an uncapped rate and still ran at 60 fps: the uncapped rate is **not measured**.
- One 2560x1440 "after" run is left out: `draw` went from 1.7 to 8.5 ms within 0.6 s in the middle of the walk and stayed there
  (GPU 19 %, VRAM +0.5 GB). It did not come back in the three other 2560x1440 "after" runs. Likely the mouse wheel zoomed the window out (it covers the
  screen); the zoom was not recorded, so the cause is not proven.
- The original was **not** measured again; its one earlier figure is 5127 MiB WS (2026-12-21), with ZGC and zombies.

What was changed; the loaded area, the simulation rate and what is drawn are the same:

| Cost found by the profiler | Change | Effect |
|---|---|---|
| The game's three copies of the map's cells (`IsoMetaGrid`: 4065 cells, a 16 KB chunk table each) | shared, copied only when one is written (`Arc::make_mut`) | WS about -200 MB |
| A second Lua inventory made for the old `I` window in a menu session, which never shows it | not made there | about 2.1 s of load, with its RAM |
| The character figure read back from the GPU and sent again each time it moved: the CPU waited for the GPU | the picture stays on the GPU | the wait is gone; figure identical at the same animation time |
| First frame after the click: the game folder listed again, scripts and animations read again by each user | `init_again`, `AnimationClips::shared_with_keyframes`, one table of model scripts | 1229 -> 135 ms |
| Source pages decoded on one thread, one page sent per loading-screen frame | four threads; as many as fit in 8 ms while loading (one per frame in the game, as before) | 2.1 -> 1.0 s |
| Buildings in front of the player searched again every frame | kept per square, as `IsoGridOcclusionData` does | walking and standing work |
| UI drawn above `uiRenderFPS` | the original's limit ported (`Core.StartFrameUI`) | only above 60 fps |
| One GPU draw per UI sprite | neighbours with the same state are one draw | UI draw time |

Checks: oracle cases `metagrid mapzone mapzones mapmeta zoneoutlines animalzones cellload worldinit cutaway cutawaymask ingame menudraw luavm
luastring luacompile luagame msstartup mods animclips humanpose playermove clothingitems gos newgamesave` identical; `--shot` of two places
(1920x1080 level 2, 1280x720) byte-identical before and after; the tests of the three crates pass, except `luagame` and `msstartup` in
`oracle_hashes` in a worktree (their output holds the folder's path; the oracle itself is OK there).

Not done, largest first: the source pages in VRAM (130-150 original pages, uncompressed, as the original with its default
`textureCompression=false`; a compressed mode would change the picture, so opt-in); the menu's own start and `IsoWorld.init`
(about half of the load); the chunk texture draw when chunks enter the screen (the worst walking frames).

### Later (parts of the game the port has not ported yet)

When each of these is ported, port it the original way first (oracle), then consider the idea:

- **Puddles**: packed puddle vertices kept per chunk level, re-sent only on light change, chunk edge or re-bake
  (PZ_Optimization `puddleCache`); early-depth puddle shaders without a `gl_FragDepth` write (`puddleEarlyZ`).
- **Rain**: splash starts by geometric skipping instead of one RNG draw per idle square per frame (`rainSplashesFast`;
  changes the RNG stream, opt-in only); rain particles packed once per screen cell (`rainTiles`).
- **Lightning**: spread a strike's light-only re-bakes over frames; the original stalls 50-90 ms five times a strike.
- **Heavy fog**: one pass into a quarter-size fog buffer instead of one screen rectangle per tile row per level (`fogPass`).
- **Zombies**: bone math, action states, skinning palettes and draw preparation on worker threads (`frameThreads`,
  `charDrawPrep`); simulation level of detail by distance (opt-in).
- **Player line of sight**: an identity set beside the remembered-objects stack (`playerLosFast`).
- **World sound / house alarms**: memoise the square walk quadratic in the radius (`worldSoundFast`).
- **Ambient sound zones**: reuse the 80x80 zone scan while the listener's square is unchanged (`soundZoneCache`).
- **Hot save**: the original serialises meta grid, time, world map and entities whenever the chunk save queue drains;
  throttle it (`hotsaveIntervalSec`, opt-in: changes save timing).
- **Chunk hand-off**: at most 1 + queue/8 new chunks a frame (`chunkHandoffDivisor`).
- **Camera zoom**: keep chunk textures inside the widest zoom's rect, plan the bakes a zoom reveals over frames
  (`zoomRetain`).
- **Trees and translucent tiles baked into the chunk texture** (`treesInChunkTexture`): changes draw order, opt-in only.
- **Memory**: lower the decoded-page and GPU-page budgets; drop the second copy of the world (streamer + mirror).

### Known problems found while measuring

- Fixed 2026-12-23: a fresh world without `--no-zombies` did not start on Windows. Zombies now run there. Standing in a West Point street,
  `--no-vsync`, 1280x720, Radeon RX 9070 XT, a build without LTO, about 15-18 s of play each:

  | | mean fps | frame p50 | p95 | p99 | max | simulation p99 |
  |---|---|---|---|---|---|---|
  | 53 zombies | 121 | 7.2 ms | 13.2 ms | 17.9 ms | 21.2 ms | 7.1 ms |
  | `--no-zombies` | 195 | 5.0 ms | 6.7 ms | 8.0 ms | 10.4 ms | 0.4 ms |

  The population's `java.exe` takes 240 MB of private memory, beside about 2.7 GB of the client.

## Run and diagnose

```sh
cargo build -p zomboid-client
PZ_ROOT="$HOME/GOG Games/Project Zomboid/game/projectzomboid"
RUST_LOG=warn,zomboid_scene=debug,zomboid_client=debug \
  target/debug/zomboid-client "$PZ_ROOT" 32_45 \
  --player 8284.5 11658.5 --stream-radius 6 --no-zombies \
  --equipment-demo --profile --profile-output target/frame-profile.csv
```

`--profile` records frame intervals, CPU phases, simulation ticks, commits,
upload sizes, draw submission, surface acquisition, presentation, UI and
position. Intervals include pacing; CPU phases are wall-clock measurements,
not GPU timestamps. Close the window normally to flush the CSV and print
nearest-rank percentiles (excluding the first interval).

```sh
target/debug/zomboid-client "$PZ_ROOT" 32_45 \
  --player 8284.5 11658.5 --stream-radius 6 --no-zombies \
  --stream-benchmark 720 --profile-output target/stream-benchmark.csv
```

This benchmark uses the actual async stream publication scheduler and GPU
world renderer at 1280x720, an automated camera route in the reported problem
area, 60 Hz pacing and a final 60 stationary frames. GPU completion is
explicitly waited for; it excludes player input, simulation, animation,
window presentation and UI. It is not an interactive FPS benchmark.

## Implemented

- TextureCatalog decoded-page LRU (128 MiB per catalog), indexed source pages,
  decode reuse, global packing and bounded adjacent patch coalescing.
- Depth preparation on a dedicated worker. FIFO snapshots cannot become
  visible before color uploads and their actual depth data are ready.
- Color staging batches capped at 2 MiB aligned bytes / 128 rectangles
  (one larger indivisible rectangle is permitted). R8 depth transfers are
  batched too. The default 4 ms publication budget is soft: an atomic commit
  or GPU operation can exceed it.
- GPU texture growth copies the previous array on the GPU. In async desktop
  mode only the initial RGBA prefix remains on the CPU, while subsequent
  layers retain compact alpha-hit masks (one bit per pixel). Full CPU
  storage remains available on worker/offline/synchronous paths. The async
  consumer deliberately refuses synchronous streaming with partial CPU
  storage and stops on failed publication instead of drawing stale data.
- Bounded completion backlog; worker and foreground preserve FIFO and
  mutation order. Removed chunks are moved rather than cloned.
- Incremental presentation bands, reused GPU buffers and a bounded
  32 MiB/32-buffer recycle pool. Conservative viewport culling uses actual
  sprite rectangles, including overhangs.
- Visual interpolation at render frequency from the two last 30 Hz poses.
  Parent transforms and equipment are rebuilt from the same interpolated
  pose. Simulation, collisions and event timing remain authoritative.
- Optional per-band render-command bundles (`--depth-bundles`), disabled
  by default. This is not a framebuffer image cache.
- Default layered rendering uses original texture-pack page residency and
  a GPU chunk framebuffer cache, rather than the repacked GPU color atlas.
  `--direct-depth` selects the previous renderer for diagnostics.
- Source-page identity is the pack and PNG range, independent of physical
  GPU residence. Color uses the original hardware dimensions, source UVs,
  premultiplied RGBA8 and the ImageData mip chain. R8 depth is aligned to
  the source rectangles. A bounded asynchronous decode queue prepares the
  complete prospective working set before FIFO publication. Generations,
  active/staged pins, and LRU eviction prevent stale page references.
- Each admitted 8x8 chunk/two-level group is rasterized into its own
  premultiplied color and local-depth textures. Geometry and depth changes
  dirty the affected cache groups; unchanged frames reuse the actual
  framebuffer pixels. World items and translucent objects remain separate
  passes. Zoom-dependent rasters, color mipmaps, Depth16 local attachments,
  and a recycle pool are backed by real GPU resources.
- The original dry floor and ordinary W/N wall seam masks, preset maps
  and roof join metadata produce extra local raster draws. Parent depth
  maps use stable slots in a separately bounded R8 atlas. Classification
  caches square-local owner metadata by chunk revision; roof links are
  translated to the current global instance indices on each publication.
  Neighbor changes invalidate dependencies, while unaffected metadata
  survives streaming. Removed chunk metadata is pruned.

`--stream-budget-ms N` sets a positive soft publication budget.
`--no-interpolation` disables presentation interpolation for diagnostics.
`--no-async-stream` retains the synchronous diagnostic path.

## Original architecture and remaining differences

Original Java references include Texture, TextureIDAssetManager,
TexturePackDevice, TileDepthTextures.loadDepthTextureImages,
RenderThread.flushInvokeQueue, FBORenderChunk, FBORenderLevels,
FBORenderChunkManager and FBORenderCell.performRenderTiles.

GPU page residency is bounded by `DEADOXIDE_GPU_PAGE_MIB` (default 1536
MiB), accounting for all color mip levels and the aligned R8 depth level.
The active and prospective sets must fit together; otherwise publication
reports a budget error rather than evicting live references. The FBO cache
has a separate 256 MiB budget, including transient raster space. The packed
parent-depth cache is separately bounded. These are Rust-side budget policy
choices, not measured limits from the Java renderer. Driver overhead and
CPU-side caches are not included in these GPU byte counts.

The CPU atlas remains for placement and picking compatibility; its packed
color image is not uploaded in the default page path. Depth crop/result
caches and CPU presentation data can still grow. Initial upload and atomic
snapshot publication can exceed the soft frame budget. Geometry extending
beyond admitted chunk bounds uses the explicit direct fallback instead of
being clipped. The current world presentation does not implement all Java
dynamic cutaway, lighting, water, wind, and model-dependent render branches.
NW split-wall and water shoreline seams, vegetation flattening and some
generic sprite offsets/scaling likewise remain outside the admitted static
path. The legacy diagnostic atlas does not implement supplemental inherited
depth and seam draws. Source pack selection follows the original 2x mount
precedence, with unmounted packs retained only as a compatibility fallback.
This is not a claim of complete pixel parity with the original game.

To verify actual cache reuse, mutation and zoom on installed map assets:

```sh
target/debug/zomboid-client "$PZ_ROOT" 32_45 \
  --player 8284.5 11658.5 --stream-radius 6 --no-zombies --fbo-trace
```

The trace reads GPU pixels back, checks stable frame identity, and checks
opaque and translucent door mutations separately. It also renders a
high-resolution zoom variant. The ignored GPU tests in `gpu_pages` check
source-page uploads, mip readback, incremental R8 upload and generation-safe
eviction, including sharing a color texture across conflicting depth generations.

## Measured result (RX 7600, debug profile with optimization)

The initial interactive log contained a 267 ms frame and a 251.1 ms
render-upload peak. The first automated route after async preparation and
batching completed 103 commits in 780 frames; P99 interval was 17.0 ms,
maximum 59.2 ms. Instrumentation then isolated the remaining atlas expansion:
48.22 ms to expand the foreground RGBA backing from one layer to two.

After retaining only alpha bits for the new foreground layers, the expansion
on the same automated route took 0.26 ms. The route again completed 103
commits in 780 frames. Interval P50/P95/P99 were 16.74/16.77/16.98 ms,
maximum 17.50 ms; CPU phase total maximum 10.86 ms, combined color and
depth/instance update maximum 6.15 ms, and zero intervals above 33 ms.
Results are in `target/stream-benchmark-alpha.csv` and
`target/stream-benchmark-alpha.log`. The earlier interactive observation
is not a controlled baseline for the automated route.

With original source pages, local FBO depth and packed inherited-depth
slots enabled, the same 780-frame route completed 101 publications, with
21,319 cache hits, 76 persistent raster builds, 36 transient rasters and
46 cached raster evictions. No group required the direct fallback. The
final source-page working set contained 172 resident / 151 pinned pages,
approximately 1,089 MiB, and the FBO pool accounted for 227 MiB. At a
deliberately tighter 1,050 MiB source-page budget the route still completed
with seven source-page evictions and 165 resident / 151 pinned pages.
The default-budget run measured intervals P50/P95/P99 of
16.74/40.75/50.76 ms (including first-frame startup outliers). This version
therefore reduces repeated raster work but regresses streaming-frame
latency relative to the earlier direct renderer: classification and
geometry preparation remain CPU work on snapshot publication. Logs:
`target/stream-benchmark-fbo-packed.*` and
`target/stream-benchmark-fbo-pressure.*`. These measurements preceded the
subsequent seam rendering and per-chunk metadata cache work.

The consolidated build (seams, original pack precedence and chunk
metadata revisions) completed the route again with 101 publications,
21,414 cache hits, 76 persistent builds, 36 transient rasters and zero
direct fallbacks. It reused 1,172,963 square classifications and recomputed
107,126, with median classification time 4.69 ms. P50/P95/P99 frame
intervals were 16.74/33.13/46.16 ms; the cold first raster was responsible
for the maximum interval of 292.93 ms. The 1,150 MiB source-page budget
contained 172 resident / 151 pinned pages at the end (no evictions on
this run). The previous tighter-budget eviction run and explicit GPU
eviction/readback tests validate the eviction path separately. The final
route still has publication-latency regressions versus the earlier direct
renderer; the FBO is not an unconditional speedup. See
`target/stream-benchmark-fbo-consolidated.*` and
`target/fbo-trace-consolidated.log`.

### Shared depth regression and zoom-out cap (2026-11-30)

The character render pass now stores shared world depth rather than
leaving its contents undefined before the FBO translucent pass. Private
character depth can still be discarded. The real-asset RX 7600 FBO trace
at (8284.5, 11658.5) compares the world-only image to the image with the
3D player: 331 changed pixels inside the model region and zero outside.
Opening an ordinary window changed 2371 pixels; the door mutation and
zoom checks also passed (`FBO TRACE OK`, `target/window-fbo-fixed.log`).
The corrected image is `target/fbo-world-with-player.png`.

Desktop scroll zoom now caps zoom-out at reciprocal scale 0.5 (200%
original world-pixel zoom), rather than 0.05 (2000%). The installed Java
`MultiTextureFBO2` configured with `Core.initOptionsINI`'s default 2x zoom
levels returned maximum 2.0, including after 100 zoom-out requests. The
Rust scroll-limit test passed. Continuous scrolling, the existing zoom-in
limit and explicit diagnostic screenshot zoom are unchanged. Optional
original 225%/250% settings and exact stepped zoom behavior are not
implemented by this change. No new interactive FPS measurement is claimed.

### Incremental FBO geometry and source remapping (2026-11-30)

The interactive release profile `target/performance-novo.csv` recorded 7,726
frames, 93 stream publications, P50/P95/P99 of 16.67/16.96/28.21 ms,
and a median 21.48 ms in depth/instance synchronization on publication
frames after startup. This is CPU synchronization time, not a GPU timestamp.

The FBO now retains immutable chunk-local sprite metadata and placement
summaries keyed by scene revision. Roof joins identify square+sprite ordinal,
not moving global indices. Stream publication merges prospective depth usage
without sorting the entire sprite stream. A per-placement index preserves
first-occurrence depth fallback in global painter order. Geometry sync replaces
only dirty chunks, including removal of absent opaque and dynamic groups.
Dependencies include changed source page generations, recycled parent-depth
slots, and cross-chunk roof joins. Exact geometry comparisons still decide
whether cached rasters are dirty. Source UV/depth remaps are reused only while
name, kind, placement, and active residency generation match; parent texture
bindings are created once per page. This does not change render quality,
stream radius, simulation rate or the configured FBO/page budgets.

A controlled release baseline at 1280x720, 200% zoom-out, radius 6 and
1,150 MiB source-page budget (`target/stream-benchmark-release-before-incremental.*`)
completed 780 frames / 103 commits, with P50/P95/P99 of 16.74/27.19/31.34 ms.
Median publication depth/instance sync was 21.70 ms. The first incremental
version (`target/stream-benchmark-release-incremental.*`) completed the same
780 frames / 103 commits and identical FBO builds/hits and source uploads.
Its P50/P95/P99 were 16.74/16.81/21.05 ms, median publication sync 8.66 ms.
It rebuilt 6.82% of resident sprite geometry across steady-state publications;
median 1,554 of 24,511 sprites and 10 dirty chunks. Median geometry batching
fell from 7.14 to 0.52 ms. Seven release FBO-trace PNGs were byte-identical to
the saved pre-change release trace, including the player, doors, windows
and high-resolution zoom. The comparison establishes port-to-port regression
coverage, not original Java pixel parity. Cold startup and interactive FPS
require separate measurement.

The final incremental version (`target/stream-benchmark-release-incremental-final.*`)
completed 780 frames / 103 publications with the same 21,414 FBO hits,
76 builds, 46 raster evictions, 36 transient rasters, zero direct fallbacks,
and identical source-page upload counts. P50/P95/P99 were
16.74/16.76/16.96 ms; median publication depth/instance sync fell to
6.50 ms (70.1% lower than the controlled release baseline). Median geometry
batching was 0.45 ms; remapping 1.49 ms. Excluding the first three frames,
maximum interval was 19.97 ms (baseline 34.69 ms). The cold maximum was
140.49 ms; this is not a zero-hitch startup claim. A tighter 1,050 MiB budget
completed all 103 publications with seven source-page evictions, no direct
fallback, and P99 18.12 ms (`target/stream-benchmark-release-incremental-pressure.*`).
The final release `--fbo-trace` again produced seven byte-identical PNGs
compared with the original Rust release baseline. Scene tests: 66 passed,
10 ignored; client tests: 47 passed, 5 ignored. Final release build and
`git diff --check` passed. Interactive player simulation and zoom changes
are excluded from this controlled offscreen benchmark and must be reprofiled
in a normal desktop run.

### Streamed collision correctness follow-up (2026-11-30)

Incremental publication previously omitted the aggregate square property pass
performed by initial loading. Affected resident chunks now recalculate properties
after WorldGen postprocessing and before publishing their collision matrices.
This is confined to the existing affected-chunk set, not an additional per-frame
world scan or global rendering rebuild. The original-asset regression now blocks
movement against streamed authored fences, solid furniture and walls; the two
existing batching/presentation equivalence tests also pass. The cost of the
additional property pass has not yet been profiled interactively.

### Character preparation and native population profiling (2026-12-03)

The interactive release capture (`perf.data`, 14,182 samples) showed the
main client, World Streamer and source-page decoder accounting for 66.50%,
22.68% and 7.66% of sampled CPU cycles. Java/JIT/javac together accounted
for 2.99%; this does not measure off-CPU IPC waits. The companion
`target/frame-profile-baseline.csv` preserves the user's original capture:
2,549 intervals after excluding the first, P50/P95/P99/P99.9
16.676/19.536/44.156/240.970 ms, worst interval 1,533.897 ms. Draw wall
time P99 was 23.866 ms, with a 1,507.225 ms maximum. Neither draw wall
time nor surface acquisition is a GPU timestamp.

- Character meshes decode immutable vertex attributes and bone indices once,
  reuse deformation buffers, and share the render pipeline with equipment.
  CPU skinning retains the original engine arithmetic and validates all
  bone indices, including those associated with zero weights.
- The original zombie body meshes are prepared at startup. A bounded visual
  worker composes authentic outfits and damage textures outside the frame;
  at most one completed outfit is uploaded per interactive redraw. Initial
  resident appearances are prepared before the first frame. A new actor
  may await its first complete model, and existing actors retain the last
  ready appearance during recomposition, following the readiness policy in
  Java `ModelSlotRenderData.checkReady/canRender/getModelData`. Descriptor
  identity and exact current visual inputs reject results for recycled slots.
- Same-size image blending and mask sampling avoid redundant coordinate
  work, transparent stain masks skip sampling, and original body PNGs are
  cached. Mipmap generation retains the previous integer averaging and
  transparent-pixel exclusion behavior.
- The streaming desktop shares a session-local 256 MiB decoded-RGBA LRU
  between the foreground atlas, World Streamer and source-page worker.
  Per-key reservations coalesce concurrent decoding of retained pages;
  unrelated pages can decode concurrently. The budget covers cache-owned
  pixels, not transient decoded data, GPU storage or all process memory.
  Pack files must remain unchanged during a session. Java bucket ordering
  of attachment names is retained without quadratic insertion.
- Native thump publication no longer synchronously waits for the streamer.
  The existing FIFO publication barrier remains authoritative. Impacts
  earned against a foreground snapshot can be applied to the exact parked
  chunk if the worker has already unloaded it. Object identity and before
  state must still match; no stale target is silently accepted. Recently
  detached clean disk-backed chunks also use the bounded parked cache.
- PZPopMan continues to use the installed native library through the
  Java/JNI host. New CSV columns `population_ms`, `population_ipc_ms` and
  `population_requests` report per-frame wall time and request count.
  IPC time is included in population time, which is included in simulation
  time. `zombie_prepare_ms` measures foreground scheduling/upload work
  within draw, not CPU composition on the worker; `zombie_uploads`,
  `zombie_rendered` and `zombie_pending` count uploads, draws and the
  single outstanding visual job.

Validation: 29 content, 253 engine, 76 scene and 60 client unit tests passed.
Reference comparisons cover prepared skinning, blend/stain and mipmaps
byte-for-byte. Additional installed-asset regressions passed for parked
window thump damage, FIFO publication, original outfits/body damage and
native population unload/reload (33 of 33 original native identities).
The headless GPU page upload/readback/eviction regression also passed.
These are correctness checks, not an interactive frametime comparison.

The debug-symbol release build passed. A sequential 420-frame offscreen
terrain comparison on the RX 7600 used the original capture's executable
and the new release (`target/performance-terrain-{baseline,after}.*`). Both
completed 61 publications, 138 color and 1,416 depth uploads, with zero
direct fallbacks and identical GPU residency bytes. Initial cell load was
6.71 s versus 5.52 s; P99 frame interval was 17.007 versus 16.937 ms.
P95 increased from 16.757 to 16.895 ms and the cold maximum increased
from 125.236 to 127.957 ms. Neither run had an interval over 33.33 ms
after the first three frames. This single-run result shows comparable
terrain performance, not a proven interactive speedup or improved worst
frame. Character preparation and native IPC require the desktop capture.

Reprofile the same desktop route without overwriting the baseline:

```sh
PZ_ROOT="$HOME/GOG Games/Project Zomboid/game/projectzomboid"
target/release/zomboid-client "$PZ_ROOT" 32_45 \
  --profile --profile-output target/frame-profile-after.csv
```

### GPU skinning, initial frame warmup and reduced streaming transfers

The subsequent interactive capture recorded 4,304 intervals: P50/P95/P99/
P99.9 = 16.677/17.380/19.301/32.511 ms, maximum 154.004 ms. Only the
first two intervals after the initial redraw exceeded 50 ms. Maximum
depth/instance update was 16.508 ms. Native population IPC averaged 0.055 ms.

- Immutable mesh attributes and four bone indices/weights now live in a
  static vertex buffer. The vertex shader evaluates the original weighted
  transforms using a storage-buffer palette (48 bytes per required bone).
  Rigid equipment uses its model transform. Animation and gameplay remain
  CPU-authoritative. GPU floating-point contraction can differ from the
  scalar reference; this is not a bit-exact Java pixel-parity guarantee.
- Dirty FBO groups reuse the existing geometry buffer and upload only the
  changed contiguous range. Stable sprite remaps retain their allocation;
  dirty raster marking is performed in one pass. The original painter order,
  depth fallback, generation checks and dependency invalidation remain.
- The first authoritative World Streamer snapshot is accepted before GPU
  allocation and native actor creation. Two real offscreen draws warm the
  initial pipelines and targets before the simulation clock starts. This
  shifts cold driver work into startup, not a promise of faster total loading.
- Source page padding expands in place, opaque and transparent alpha cases
  avoid unnecessary multiplication, and texture staging writes directly to
  mapped GPU buffers instead of a separate padded CPU allocation. Existing
  decoded-cache and GPU residency budgets remain unchanged.

The default present mode remains FIFO. `--no-vsync` explicitly prefers
Immediate, then Mailbox if supported, and rejects a FIFO-only surface. The
selected mode and adapter are logged. Mailbox can still be compositor paced;
submitted frames per second are not necessarily displayed frames per second.
For a bounded desktop diagnostic, `--profile-frames N` closes after N
submitted frames (fresh nonpersistent world only). Normal interactive use:

```sh
target/release/zomboid-client "$PZ_ROOT" 32_45 \
  --no-vsync --profile --profile-output target/frame-profile-round2-uncapped.csv
```

Use a separate output path without `--no-vsync` for the paced comparison.

Validation on the RX 7600: the release build passed, as did the two ignored
GPU source-page readback/eviction tests. A 1280x720 real-player screenshot
at the same position, camera and 1.5 zoom was byte-identical to the saved
round-one executable (`target/perf-round2-player-{old,new}.png`). This is
one visual regression, not a full animation/equipment pixel oracle.

Sequential offscreen terrain runs completed 420 frames and 61 publications
each, with identical FBO/cache counts, residency and upload byte counts.
Excluding the initial three frames, maximum interval fell from 19.570 to
16.926 ms. Across publication frames, depth/instance P50/P95/max fell from
4.136/6.200/7.637 to 3.574/5.329/6.917 ms; color upload P95/max fell from
3.178/4.229 to 2.382/2.829 ms. The cold offscreen maximum increased from
129.45 to 150.49 ms; this benchmark does not use desktop warmup.
Logs: `target/perf-round2-terrain-{old,new}.{csv,log}`.

Two stationary desktop captures of 600 frames used native populations of
27 (FIFO) and 33 (Mailbox) records, with 12 and 16 rendered zombies at peak.
Warmup took 0.14/0.15 s; neither first interactive frame published a new
initial region. FIFO submitted 60.07 FPS, interval P99/max 23.50/32.41 ms.
Mailbox submitted 534.22 FPS, P99/max 4.75/13.37 ms. The latter only covered
1.121 s of measured gameplay and 33 simulation ticks, and the populations
were different. Neither is a matched long-running gameplay or horde test.
Logs: `target/perf-round2-{fifo,uncapped}.log` and corresponding
`target/frame-profile-round2-{fifo,uncapped}.csv`.

## Round 3: simulation, GPU timestamps and memory

The original round-2 gameplay capture had 1,826 simulation ticks (mean
1.960 ms, p99 5.708 ms, max 22.320 ms). The worst 23.314 ms interval followed
a 22.320 ms simulation frame. That identifies the phase, not the individual
function that caused the spike.

- Resident navigation now has an exclusive PolygonalMap2 worker, original
  20 Hz cadence and two searches per update, aggro priority, a 256-request
  bound, unique request IDs, cancellation and direct routing to actor slots.
  Scene/FBO revisions are only conservative candidate-change signals;
  exact collision bits, costs, level bounds and slopes determine whether
  the navigation topology changes. A cosmetic publication does not
  invalidate paths. Already running searches can finish but stale answers
  are rejected. Async result delivery follows worker scheduling.
- Single-player snapshots share immutable collections; chunk membership
  is indexed without changing iteration order. Crowd queries use an exact
  native distance predicate with spatial candidates for 64+ positions.
  LOS and shelter caches are local to each tick; LOS direction is retained.
  Population residency sets are reused; unchanged resident actors no longer
  need full native-record export each tick.
- Identical prepared vertex/index data share GPU buffers via a weak,
  collision-checked registry. Each instance retains its own uniforms,
  bone palette and texture. Equipment's immutable CPU data share Arc
  allocations. Static lot headers and tile definitions are interned by
  exact equality between foreground and streamer, while mutable world
  state stays independent. This does not remove duplicate startup parsing.
- Disposable caches: outfit textures 128 MiB, body textures 32 MiB,
  equipment geometry 64 MiB; per depth decoder: sheets 96 MiB (max 3),
  tiles 64 MiB, crops 64 MiB. Entry limits also bound negative lookups.
  Budgets are accounted payload plus estimated entry/key bytes, not
  total allocator consumption; active external references can survive
  eviction. Dirty/pending-save chunks are not discarded to meet a budget.

### Recording

```sh
PZ_ROOT="$HOME/GOG Games/Project Zomboid/game/projectzomboid"
python3 tools/profile_memory.py --output target/memory-round3-gameplay.csv -- \
  target/release/zomboid-client "$PZ_ROOT" 32_45 --no-vsync --profile \
  --profile-output target/frame-profile-round3-gameplay.csv \
  --gpu-profile-output target/gpu-profile-round3-gameplay.csv \
  --memory-profile-output target/resources-round3-gameplay.csv
```

Choose new filenames for each run. The OS sampler refuses to overwrite its
CSV. It reads process-tree RSS/PSS/private/swap and DRM fdinfo (deduplicated
by device/client ID), plus global GPU usage as a separate field, once per
second. Missing driver or proc fields are empty, not zero. These metrics are
not a heap allocation trace; shared GPU allocations can still complicate
cross-client sums.

The resource CSV samples logical bytes/counts once a second: foreground
chunk residency, atlas capacities, decoded pages, GPU pages/FBO, depth
resources, mesh sharing, instance resources and each cache's budget and
eviction counters. Shared metadata counters are cumulative avoided
duplicate payload, not RSS. Cache and active-reference fields may overlap;
do not sum them as total process memory. Foreground chunk counts exclude
the worker's independently owned parked chunks.

CPU CSV adds phase timings and path counters. Analyze simulation only
on rows with ticks > 0. Path topology scan is nested in path service,
zombie update includes animation/hearing/AI, and player/combat includes
those subphases; worker timing is not foreground CPU time. Path counts
are cumulative counters or queue gauges, not per-frame deltas.

GPU CSV is keyed by the same redraw frame ID. A bounded ring of eight
query/readback slots resolves actual GPU timestamps asynchronously;
unsupported features, failed maps and full slots have explicit statuses.
The span covers the main render encoder (world, character, translucent/
marker regions); separate uploads, separate FBO work and UI submissions
are not measured. It is not total GPU busy time, and overlapping pipeline
work must not be interpreted as exclusive stage duration. The renderer
does not wait for query readback each frame; it drains on shutdown.
`gpu_wait_ms` in the CPU CSV is not a GPU timestamp.

No viewport-based simulation animation skipping has been introduced:
original maxAlpha depends on lighting/visibility/fading, not a camera
rectangle. The existing engine invisible-animation delay cannot be fed
a fabricated zero alpha without risking root motion and event changes.

### Round 3 validation (RX 7600 / RADV)

Release build succeeded; previous binary retained as
`target/zomboid-client-round2`. Engine 258, scene 76, client 67 regular
tests passed, plus four explicit asset/GPU tests (native pursuit and wound,
hearing footsteps, shared mesh with independent mutable resources, original
GPU page upload and eviction). Scene tests require PZ_ROOT for the water
fixture. Ignored tests were not all run. The fixed player screenshot
matches round 2 byte-for-byte (SHA-256
e7e6f3602ea237e6c219c7829ae1599db68b7e8e08577a332a92cebb634d1d99).

The new 1,800-submission FIFO run produced 1,800 valid timestamp samples
with no ring-full losses, frame IDs exactly matching CPU submissions.
Main encoder mean/p99/max: 0.293/0.496/1.505 ms. World mean 0.132 ms,
characters 0.124 ms, translucent/markers 0.037 ms.

The prior stationary baseline admitted 19 native actors; new run admitted
34 and reached 62 stream commits due to displacement during gameplay,
versus zero commits before. These are **not equivalent workloads**.
CPU simulation per tick mean/p99/max changed from 1.206/3.772/8.816 ms
to 1.921/4.330/16.626 ms. Foreground path service mean/p99/max was
0.033/0.521/0.632 ms; max measured worker time 10.057 ms. The 16.626 ms
simulation spike was outside the timed zombie-update/path/perception
subphases of player/combat. Another 14.647 ms tick included 14.088 ms
zombie update. The largest frame interval (66.259 ms) followed CPU draw
50.817 ms, acquire 13.194 ms and a main GPU encoder span of 0.935 ms.
This does not identify the exact CPU/driver/scheduler cause. The
per-tick LOS and full-position shelter cache recorded zero hits in
this run; no speedup from those caches is demonstrated.

Peak client PSS was 2719.15 MiB versus 2589.15 MiB in the previous
different workload; child PSS 131.70 MiB, DRM resident VRAM 1310.38 MiB
(previous 1310.14 MiB). No overall memory reduction or long-session
leak conclusion follows. The final resource sample measured 4065
shared lot headers, 59,020,653 header bytes and 50,000 tile definition
bytes avoided (56.33 MiB total), zero mismatches. Geometry buffers
521,500 bytes instead of 2,541,772 logical bytes without sharing
(79.48% fewer geometry bytes, not total VRAM). Sampled disposable cache
budgets were respected.

Controlled terrain benchmark: both builds rendered 420 frames with
61 commits, identical FBO/source-page residency and upload counts.
Publication depth P95 5.432 -> 4.912 ms; color upload P95 2.048 ->
2.040 ms; post-warmup maximum interval 41.699 -> 39.864 ms. Single run,
not a statistical performance guarantee.

Raw output:
`target/frame-profile-round3-stationary.csv`,
`target/gpu-profile-round3-stationary.csv`,
`target/resources-round3-stationary.csv`,
`target/memory-audit-round3-stationary.csv`,
`target/perf-round3-terrain-{old,new}.csv`.
Long interactive traversal/horde scaling and separate GPU upload/UI
timestamps remain unvalidated; full original visibility alpha and
allocation tracing are not implemented.

### Round 4: follow-up to interactive CPU-only capture

The user's interactive round-3 CPU-only run recorded 33,614 intervals,
856.06 submitted FPS, P95/P99 1.69/3.68 ms, and maximum interval
36.00 ms. That worst interval followed `acquire_ms=33.535`, not a
simulation tick. Separate 24.487 ms and 29.616 ms intervals had a large
`sim_player_combat_ms` span; the previous profiler did not attribute its
internal cost beyond `sim_zombie_update_ms` and perception/path service.

Eight opt-in disjoint CPU stage timings now accompany each frame CSV:
`sim_combat_setup_ms`, `sim_combat_actor_admission_ms`,
`sim_combat_marker_sync_ms`, `sim_combat_thump_ms`,
`sim_player_preparation_ms`, `sim_player_controller_ms`,
`sim_player_collision_ms`, `sim_player_attacks_ms`. These refine, not
replace, `sim_player_combat_ms` and `sim_zombie_update_ms`; the latter
measures the native actor tick and is part of the former. The CSV retains
its previous columns before these eight additions. On a 480-frame
stationary run with 33 admitted native actors, the largest player/combat
tick measured 11.515 ms, of which 11.080 ms was native zombie update;
controller was 0.093 ms. This is a startup sample, not the original
moving/combat hitch, which remains unresolved.

The default Mailbox swapchain latency remains 2. For controlled A/B,
`--mailbox-extra-image` opts into a latency budget of 3 in Mailbox only,
without changing FIFO or Immediate. This follows documented wgpu 30
Vulkan Mailbox latency behavior but is **not** a confirmed stall fix:
the short (240-frame, 29-actor) opt-in run encountered an 84.331 ms
surface acquisition during initial warmup; a separate 480-frame
default-latency run with 33 actors had a 4.024 ms maximum acquisition.
These workloads and initializations differ; do not infer a definitive
improvement or regression from them. Both completed successfully on the
RX 7600, and 68 regular client tests passed (37 ignored). The source
profiles are `target/frame-profile-round4-mailbox-240.csv` and
`target/frame-profile-round4-default-480.csv`.

For a genuine comparison, repeat the **same gameplay route** and use
separate CSV paths for each option. Neither unbounded frame submission
nor a wgpu timestamp for the main encoder proves visible-refresh FPS;
long CPU blocking inside `get_current_texture` may be caused by
driver/compositor scheduling rather than GPU shader work.

### New chunks while walking (2026-12-22, Windows, release build)

A chunk arriving no longer re-sends whole atlas pages, depth buffers or item scripts. Same save, same fixed walk
(9 `ISWalkToTimedAction` legs, 38 chunk commits, one window, no other build running), one run of each build:

| | commit 6d7fd3b | this change |
|---|---|---|
| frames shown over 30 ms apart | 22 of 2004 | 0 of 2000 |
| frames shown over 40 ms apart | 17 | 0 |
| longest gap | 50.5 ms | 29.3 ms |
| CPU per frame p50 / p95 / p99 | 4.33 / 9.99 / 15.46 ms | 4.18 / 8.92 / 13.34 ms |

`--stream-benchmark 720` (no window pacing), two runs each: frames over 8 ms 36/27 -> 4/7, p99 12.5/11.1 -> 7.0/7.3 ms.
A second, unscripted walk of the new build still showed 3 gaps over 30 ms (longest 45.9 ms).
UNKNOWN: the same walk in the original game; "faster than the original" is not measured.
