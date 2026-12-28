<p align="center"><img src="assets/icon-256.png" width="128" alt="DeadOxide"></p>

# DeadOxide

An unofficial compatible runtime for **Project Zomboid** in Rust, modelled on [Horizon](https://github.com/horizon-rust/horizon) for Minecraft.
It reads the files of your **own** copy of the game (Steam build 27379912, version 42.23.0, migration in progress). No game files are in this repository.

**Progress, comparison with the original and mod catalog:** https://deadoxide-rust.github.io/deadoxide/

The latest published-in-tree weighted progress estimate is **35.0%** (2026-12-03 audit, partial review 2026-12-07). This is a subjective, area-weighted engineering estimate, **not** a percentage of faithfully reproduced Java methods or complete gameplay. The site, `docs/GLOBAL_COVERAGE.md`, and `tools/gen_progress.mjs` document the methodology.

The Rust desktop client has a **limited playable prototype**, not a feature-complete replacement: streamed world rendering, animated player/zombies, a partial native combat and firearm loop, inventory interactions and Lua UI slices. Original behavior is still missing or intentionally rejected in many places, including full zombie population/corpses, complete wound/clothing effects, audio, mod interoperability, networking and much of the original user interface. The current limits are tracked in `docs/GLOBAL_COVERAGE.md`.

## Platforms

**Windows and Linux only.** macOS is not supported and will not be: there is no macOS build, launcher, CI job or
oracle hash (`tests/golden/engine/<case>.<os>.sha256` exists for `windows` and `linux` only). Older notes that say
"measured on macOS" record where a fact was measured, not a supported platform.

## Run

```sh
git clone https://github.com/deadoxide-rust/deadoxide    # place the folder inside your ProjectZomboid folder
cargo build --release
cargo run --release -p deadoxide-launcher           # launcher: play, mods, progress (GPUI)
```

Download the launcher (Windows; no Linux package yet) from https://github.com/deadoxide-rust/deadoxide/releases/latest and extract it into a folder of its own; it offers each newer release with one click.
The launcher finds the game through Steam (every library, on any disk) or the folder given with "Choose game folder", and starts the port only on the game version of `reference.lock.json`. Outside a checkout the port's saves go to `%APPDATA%\DeadOxide` (Linux: `~/.local/share/DeadOxide`).

The Lua harness defaults to English; set `ZOMBOID_LANG=RU` to load Russian translations over English fallback (other languages are supported experimentally). This does not yet change the client UI language.

For a checkout outside the game installation, set `PZ_ROOT` to the absolute directory containing `projectzomboid.jar` and `media/`. The launcher, decompiler, shell oracle and engine oracle hash tests accept this variable. On Linux, the shell oracle also detects the bundled `jre64/bin/java` and `natives/` directory. Pass `"$PZ_ROOT"` as the root argument when running the client directly.

```sh
export PZ_ROOT="/path/to/Project Zomboid/game/projectzomboid"
sh tools/decompile.sh
sh tools/oracle.sh tiledefs
cargo run --release -p zomboid-client -- "$PZ_ROOT" 32_45
```

Client without the launcher: `play.cmd`. The client can read a saved player position with `cargo run --release -p zomboid-client -- .. --save <save-folder>`; add `--shot screenshots/save.png` for an offscreen image. The player row is opened read-only through SQLite, including committed WAL data; SQLite may use transient sidecars. This reads the player position, floor and the supported save-time prefix; saved time advances in an experimental normal-speed clock when the sandbox day length is available; clock events are dispatched to explicitly loaded Lua handlers, but weather is not connected, and the rest of the saved world is not restored. To inspect time separately, use `cargo run --release -p zomboid-ctl -- save-time <save-folder>`. For a deterministic clock trace through the actual world step, use `cargo run --release -p zomboid-client -- .. --save <save-folder> --headless-ticks 100`; add `--trace-clock-events` to list the emitted signals. An experimental `--lua-script <path>` loads one script into the client event environment; most original game APIs and automatic script loading are not yet available. If a save contains `fishingData.bin`, the client exposes the partial `FishSchoolManager.getInstance():getTrashAbundance(x, y)` API using its saved trash seed; `--fishing-data <path>` selects a file explicitly. The partial API also supports `addChum` with the saved World clock; fish abundance works only where no nearby natural fish point requires saved zone state; unsupported queries return an error. Fish schools and the remaining fishing API are not yet implemented. For controlled experiments, `--rng-seed 12345678` attaches a seeded original-style RNG to daily fishing updates; the full shared game RNG stream is not connected. Checks: `sh tools/check.sh`; on Windows with PowerShell 7 and the Windows SDK, use `pwsh -NoProfile -File tools/check.ps1` (add `-Quick` to skip Lua log parity). The Windows script uses a local fxc wrapper for the GPUI shader include issue and leaves the installed dependency untouched.

## Mods

The catalog is `registry/index.json` (url, sha256). The launcher downloads the archive, verifies the sha256 and extracts it into `profile/mods`.
To add a mod, open a pull request with a catalog entry; the archive must be yours or published with the author's permission.

## Layout

See [CLAUDE.md](CLAUDE.md), [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) and [docs/PORT.md](docs/PORT.md).

Not affiliated with The Indie Stone. Screenshots of the original game in `screenshots/` and on the site are included as evidence for the comparison; they will be removed at the rights holder's request.
