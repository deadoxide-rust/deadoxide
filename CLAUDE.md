# Zomboid-rs: a map for agents

Project Zomboid 42.21.0 (Steam build 25485521) as a compatible Rust runtime over the player's **own** install in `..`
(same idea as Horizon for Minecraft). The real game is the specification. Reply to the user in Brazilian Portuguese (pt-BR).
Status and every measured/UNKNOWN fact: [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md); plan: [docs/PORT.md](docs/PORT.md).

Location (since 2026-12-05): the game is at `C:\Program Files (x86)\Steam\steamapps\common\ProjectZomboid` and the repo
is a real folder inside it (`.../ProjectZomboid/project_zomboid_rust`). Not a junction: cargo canonicalizes the
workspace root, so `CARGO_MANIFEST_DIR/../../..` must really be the game folder; and junctions from another drive into the
game break `ZomboidFileSystem.init` (it relativizes `./` against the canonical `media`). `../pz-rosetta` is a junction
to the old copy on `E:`. Goldens that print a repo path (`luagame`: the probe's scratch dir) hold for this location only.

## Rules that bite

- **Platforms: Windows and Linux only** (user's decision, 2026-11-27). No macOS support: do not add macOS paths, builds,
  CI jobs or `.macos.sha256` hashes. The game's own macOS branches (`isSystemMacOS`, the `optionMacos*` options) stay
  ported literally: they are game behaviour, not platform support.
- **Never commit the game's files**: `media/`, `projectzomboid.jar`, the Java text in `decompiled/`, the `profile/` folder, or oracle dumps (`target/oracle/`); only their sha256 goes in `tests/golden/engine/`.
- **Method since 2026-11-12 (user's decision): port the decompiled Java directly**, class by class, into `crates/zomboid-engine` (`sh tools/decompile.sh` → `./decompiled`, git-ignored). Keep algorithms, operation order, int/float widths and RNG draws literal; restructure only ownership (handles instead of object references, explicit values instead of singletons). Then prove it: a Java probe runs the ORIGINAL class headless, `pz-dump` prints the Rust state in the same format, `sh tools/oracle.sh` must report them byte-identical.
- **Fidelity before short code** (user's decision, 2026-12-20): in `crates/zomboid-engine`, never simplify, merge or drop anything the original does,
  even when it looks useless (a discarded RNG draw, a repeated check, a bug). "Smallest change" rules such as the Ponytail plugin's apply only outside
  the port: `zomboid-client`, tools, scripts, site, launcher.
- **Isolate runs from real player data**: the game always starts with `-cachedir=<repo>/profile`. Ask before launching it (window focus); capture the client area only; kill only by exact PID. See the `zomboid-oracle` skill.
- **No claim without an oracle diff.** "Matches" needs a command you ran and the conditions it covers (zoom, floor, time of day, position). Write UNKNOWN when unmeasured; correct wrong notes in place.
- **Screenshots go to `screenshots/`.**
- No `unsafe`; no `unwrap()` on I/O; no wall clock or global RNG in the simulation core (30 Hz fixed step, `sim::Rng`).
- Placeholder behaviour (zombie speed/vision/wander) is labelled PLACEHOLDER in the code until measured.
- Open each ported fn doc with the Java class/method it follows (`/// zombie.iso.IsoGridSquare.getRoom: ...`).

## Parallel work: one worktree per slice

Several agents (or you, in several terminals) can port different slices at once. Each gets its own git worktree, always a
**sibling of the repo** (`../zomboid-rs-<name>`): `tools/oracle.sh` and `oracle_hashes.rs` find the game folder as the
parent of the repo, and a worktree elsewhere cannot see `media/` or `projectzomboid.jar`.

```sh
sh tools/worktree.sh add <name> <branch> [base]   # symlinks decompiled/ and profile/, copies the luaexpose measurement
sh tools/worktree.sh rm <name>                    # after the branch is merged; then git branch -d <branch>
sh tools/worktree.sh ls
```

- A slice agent works only in its own worktree, builds only `-p zomboid-engine`, runs only its own oracle cases, commits to
  its branch and does **not** push, regenerate `docs/CLASS_LEDGER.md` / `site/progress.json` or run the full gate.
- A new oracle case touches only new files: `tools/oracle.d/<NNNN>-<case>.sh` (next free number; see the header of `tools/oracle.sh`),
  `crates/zomboid-engine/src/bin/pz-dump/cases/<case>.rs` plus one sorted line in its `mod.rs` list, the Java probe, and (for a
  save-based case) `tests/original_probe/SaveProbeBase.java` as the base. A new exposed Lua class: a file in
  `tools/lua_expose_classes.d/` (see `tools/gen_lua_expose.py`).
- One integrator merges the branches into `main` in the main checkout: resolve the doc conflicts and the shared lists
  (both sides add a case: keep both), re-run the oracle cases of every module the branches share, then
  `sh tools/engine_check.sh`, regenerate the ledger and progress, commit and push.
- Never use bare `git stash` (the stash is shared by all worktrees); never edit `decompiled/` or `profile/` through the symlinks.
- Disk: each worktree builds its own `target/` (0.2-0.5 GB for `-p zomboid-engine` release); the main one is ~11 GB.
  `worktree.sh add` points a new worktree at sccache (git-excluded `.cargo/config.toml`) when `sccache` is on PATH.

Supervised flow (user's decision, 2026-12-10): a supervisor (Opus) cuts the work into slices **by Java package**
(`iso/fboRenderChunk`, `iso/weather`, `core/textures`...: slices in different packages barely touch), runs at most 2-3
agents at once, and for each slice has a **Haiku agent map first** (dependencies, callers, what already exists in Rust,
with file:line) before a **Sonnet agent ports**. The **oracle is the gate**: the supervisor reviews a slice only after its
case prints `OK` and clippy adds no findings in its files; the review then looks at structure and at what stayed PLACEHOLDER,
not at hunting bugs. Agents get worktrees from `worktree.sh`, never the Agent tool's own isolated worktree (outside the game
folder `media/` and the jar are invisible).

## Skills (in `.claude/skills/`, adapted from Horizon)

| Skill | Use |
|---|---|
| `zomboid-parity` | fix a gap so the port behaves like the real game: ledger → measurement → port the original way → record |
| `zomboid-oracle` | launch/drive the real game in the isolated profile and capture screenshots, logs, player position |

## Crates

| Crate | Owns |
|---|---|
| `zomboid-engine` | The direct port. `src/zombie/**` mirrors the Java packages (`zombie.iso.IsoWorld` → `zombie/iso/iso_world.rs`); `src/java.rs` holds JDK semantics (String.trim, parseInt, java.util.Random); `src/bin/pz-dump.rs` (main) routes to one module per oracle case in `src/bin/pz-dump/cases/` (shared helpers: `pz-dump/common.rs`) and prints state for oracle diffs. New gameplay code goes here; the older crates below get rewired onto it. |
| `zomboid-content` | Real-file readers: `lot` (LOTH/LOTP), `pack` (PZPK), `atlas` (sprite atlas), `script` (script blocks), `tiledefs`, `zones` (objects.lua). Window-free. |
| `zomboid-scene` | Window-free `scene.rs` (engine chunks → instances, collision, overlays) and `sim.rs` (deterministic world, collision, RNG); shared by desktop and browser. |
| `zomboid-web` | wasm-bindgen entry points for `site/play/` (files mounted from the player's folder into `zomboid_engine::vfs`; WebGL2 drawing in `site/play/render.js`). Build + Node check: `sh tools/build_web.sh`. |
| `zomboid-client` | `main.rs` + `shader.wgsl` (wgpu window and offscreen `--shot`). |
| `zomboid-lua` | Lua 5.1 harness over the game's own `media/lua`: PZ-style `require`, `prelude.lua` (Java stubs), `scripts.rs` (ScriptManager, Events), `text.rs` (translations). Runs the real `doMapZones`. |
| `zomboid-ctl` | Inspection/oracle CLI: `check lots hist packs resolve tiledefs scripts render zones imgdiff`. |

## Commands

```sh
export PATH="$HOME/.cargo/bin:$PATH"
sh tools/decompile.sh        # once per jar: Vineflower -> ./decompiled (checks the jar hash against reference.lock.json)
sh tools/oracle.sh [case]    # Java original vs Rust port, byte-for-byte; refreshes tests/golden/engine/<case>.<os>.sha256 (windows/linux); one file per case in tools/oracle.d/
node tools/class_ledger.mjs  # docs/CLASS_LEDGER.md: which Java classes/methods the Rust code cites
node tools/version_upgrade.mjs decompiled-42.21 decompiled-42.22  # ONLY once 42.21 is 100% ported: docs/VERSION_UPGRADE.md
cargo test -q --release
sh tests/lua_require_parity.sh
cargo run -q --release -p zomboid-lua -- .. run
cargo run -q --release -p zomboid-client -- .. 32_45 --shot screenshots/p.png -216704 639720 1.0 1920 1050 --player 8303.5 11689.5 --level 2 [--zones TownZone] [--lit-room] [--save profile/Saves/Sandbox/<name>]
cargo run -q --release -p zomboid-ctl -- imgdiff .. screenshots/game.png screenshots/p.png 650 300 1280 600
```

## Reading aid (not an oracle)

`../pz-rosetta/rosetta/` (outside the repo, shared by every worktree; a shallow clone of PZ-Umbrella/pz-rosetta-source, CC-BY-4.0, never committed)
holds community notes per Java member: `java/<package path>/<Class>.yml` (378 of the 2501 `zombie/*` classes have notes; the biggest:
`IsoGameCharacter`, `Item`, `GameTime`, `BodyDamage`, `InventoryItem`) and `events.yml` (282 Lua events with context server/singleplayer and
parameters). `grep` it for a class before porting it. It only describes; behaviour still comes from the decompiled Java and the oracle diff.
ZomboidDecompiler (demiurgeQuantified) is the same Vineflower as `tools/decompile.sh` plus Javadoc comments, so it is not used.
REA (github.com/morluto/rea, MIT, an MCP + CLI over Ghidra/IDA/Hopper for native binaries, JS/Electron, .NET, Android) does
not cover Java jars, so it is not used for the port. Possible use: reading the game's native libraries in `natives/`
(LWJGL, FMOD, Bullet, assimp) when a native behaviour is unclear; a reading aid only, the proof is still a probe that runs the
real library (as `ai_case` does). Installed on the desktop with Ghidra 12.2; usage in the `zomboid-parity` skill (section 1c).

## Known traps (found the hard way)

- Windows shell: Bash heredocs lose backslashes; use the Write tool for files. `cargo` may be missing from PATH: `$HOME/.cargo/bin`.
- `iso()` of a fractional position is already the tile centre (feet); sprites use the tile's top vertex.
- `.5`-style numbers occur in `objects.lua`; Kahlua accepts `0.0f` literals and Java String methods on Lua strings.
- Lua `require` lookups and load order are case-insensitive in the real client.
- Vineflower prints a float/double `v += c` or `v -= c` with `1 < c < 2` as `v++` / `v--` (`(int) c == 1`). Check `javap -c` before porting a float `++`/`--`.
  The whole jar has 8 such methods (scan of 2026-12-01): `ClimbOverFenceState.execute` and `ClimbThroughWindowState.execute` (`+= 1.1F`, ported from the class file),
  `GrappledThrownOutWindowState.execute`, `GrappledThrownOverFenceState.execute` (`+= 1.1F`), `VirtualZombieManager.AddBloodToMap`, `IsoChunk.AddCorpses`,
  `IsoGridSquare.addCorpse` (`-= 1.5F`), `RandomizedVehicleStoryBase.callVehicleStorySpawner` (`+= (float) (Math.PI / 2)`); the last six were not ported then.

## Write tests with signal (from Horizon)

- Test observable behaviour, not words in docs, comments or source. Keep checks for machine-consumed contracts.
- Use independent expected values or an oracle (the real game's file, the real Lua, a real screenshot); never derive the answer from the code under test.
  Examples here: zones count vs `#objects` from the real Lua; player square inside `livingroom`; Lua warnings vs the real client log.
- Test outcomes, not only calls to stubs. Skip trivial constants, derives and getters.
- Never delete the parity checks (`tests/lua_require_parity.sh`, the real-file tests): they are the spec.

## Build and test fast

```sh
sh tools/check.sh            # fmt, clippy -D warnings, all tests, Lua parity vs the real client log (paste its result in your report)
sh tools/check.sh --quick    # without the Lua parity run
play.cmd                     # build + open the Rust client (window); `play.cmd shot a.png` = headless screenshot into screenshots\
```

## Attribution (from Horizon, adapted)

Commits end with a `Co-Authored-By:` line for the agent that wrote them; PR bodies end with the agent's own "Generated with" line (use whatever the
session's instructions give). Anything an agent writes on someone's behalf says so (`🤖 Agent:` prefix on comments, "Opened by <person>'s AI agent" in a PR body).
Horizon's issue-claim workflow (`/claim`) and release labels do not apply here: there is no public tracker yet.
