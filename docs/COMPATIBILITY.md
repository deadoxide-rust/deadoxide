## 42.23.0 migration (Windows x86-64, 2026-12-15 to 2026-12-19)

Steam build 27379912, jar pinned by `reference.lock.json`. Earlier measurements below refer to their original
builds. The initial 42.23 run had 118 matches and 62 failures. Linux parity is UNKNOWN.

Full suite, 2026-12-19 (`sh tools/oracle.sh`, every case, main checkout at 74b0d05, Windows 11, JDK 27 probes):
178 OK, 3 FAIL. The three, rechecked one by one:
- `fdlibm`: the known HotSpot intrinsic difference (below); not a port error.
- `msstartup`: pz-dump could not delete the scratch `version_ok/Logs` folder the Java side had just made (`os error
  145`, the folder delete-pending; the antivirus is the likely holder). Rerun alone: `OK msstartup: 123 lines identical`.
- `luagame`: 9 lines in NewGameScreen.calcViewDimensions (`previewHeight` 396.0 against 396.00000000000006):
  `PZMath.clamp(previewHeight, 0, height * 0.6)` reached the float overload in that JVM run, the port takes the double
  one. Not deterministic: the same case on the same JDK 27 matched (339,739 lines) in the worldmap worktree the same day,
  and the probe run by hand on the game's own JRE (`jre64`, Zulu 25.0.5.1, `java.library.path` = the game folder) gave
  396.00000000000006, the port's value (its only other difference is the scratch folder's name in a label). The
  real game runs on that JRE, so the port keeps the double overload; which overload MultiLuaJavaInvoker picks remains
  JVM-run dependent (see the note at `PZMath.clamp` in `exposed_boot.rs`).
- The previously divergent `invbytes inventory loot pathfind pathfindnative radio texturepacks zonetriangles` all match
  in this run; `radio` got its first Windows golden and `fmodstrings`' golden was refreshed (42.23 output, still
  byte-identical between Java and Rust).
- The menu scripts still click the 42.21 positions (SOLO 433, OPTIONS 553, MODS 605, CREDITS 655), and these hit the same
  buttons in 42.23: the main-menu labels measured on the port after the terms screen (`PZ_MENU_SCREENS_DEBUG=1 pz-dump
  menuscreens ...` prints each visible MainScreen child's absolute rect at the script's dump frames; 1280 x 720, no
  save) span TUTORIAL y 367-409, SOLO 409-451, MULTIPLAYER 451-493, HOST 493-535, OPTIONS 551-593, MODS 593-635,
  CREDITS 635-677, EXIT 693-735 (x 149-381). An earlier note here gave centres 47 px higher (from a guess, not a
  measurement) and called this a coverage gap; it was wrong: clicking y 606 opens ISModsNagPanel (MODS), as the
  probe agreed.
- `menucharacter` (opt-in diagnostic, no golden) now gets a fresh Rust cache like `menuscreens` (`tools/oracle.sh`):
  the Java challenge writes a save, and reading it gave the port a LOAD button from frame 0. With that, it agrees
  through frame 29 again; from frame 30 (CharacterCreationMain) headless Java throws in AnimatedModel.updateInternal
  (no ModelInstance without a GL model manager) and stops UIManager.render at 31 draws, the port draws 721.

The list below records individual reruns made during the migration, before that full run.

- Byte-identical on the inputs in `tools/oracle.d/` during migration (before the final regression run):
  `basements bink cellload cellload-edge choosegameinfo chunksave climate cutawaymask dictionaryscripts erosionini`,
  `fmodbanks fmodevents fmodsamples gameloading gos ingame itemcreate luaboot luaclient luagame luaload luaserver`,
  `menudraw menuinput menuload menuscreens metagrid mods msmain msrender msstartup newgamesave options playercontext`,
  `playerwindowlock recipes sounds visited wgsavereload worldinit zextents zombieai zombieattack zombieattackx`,
  `zombieclimb zombiecrawl zombiecrawlmove zombiehit zombiekill zombiestep zombiethump`,
  `zoneoutlines chunkload`.
- Pending verification or divergent: `fdlibm invbytes inventory loot pathfind pathfindnative`,
  `radio texturepacks zonetriangles`.
- World version 253 for new worlds. For probes that load saved items, preserve the isolated world's item IDs by
  seeding the scratch server from its WorldDictionary.bin and registering new vanilla scripts against that dictionary.
  The Windows profile used here includes a version 249 save. Other world versions are UNKNOWN.
- `invbytes` uses one seed per independent corpus block (its original index), preserving the draw order within
  each container. The probe omits unsupported scripts and their containing bags. Before isolation, two padlock
  IDs diverged after unsupported items consumed different draws. Cross-block RNG continuity is UNKNOWN.
  The isolated comparison produced 11,232 identical lines, including SKIPPED records. The report uses
  ItemContainer.getCapacity, which caps a detached container at 100 even when its stored capacity is higher.
- 2026-12-17, Windows, before the new tutorial and hosting bindings: `menuscreens` matched all 46,457 lines.
  This measures scripted Lua screens. OS focus switching, hosting a live server and joining one remain UNKNOWN.
- `menuscreens` starts each runtime with an empty cache. The Java challenge creates a save during the script.
  Reading that save from Rust at frame zero introduces a LOAD button and changes the click targets.
- `fdlibm` compares raw bits with the bundled JRE. Three repeated runs of FdLibmProbe reproduced the same Java
  output and 863 differing lines out of 64,016 (350 tanh, 168 exp, 129 log10, 102 tan, 71 pow, 43 log, including
  aggregate hashes). A separate diagnostic substituting StrictMath for these six calls reproduced all 64,016 Rust
  lines. The official probe still calls Math. Visual parity in a running game remains UNKNOWN.
- In Rosewood, the fence east of (8092,11640,0) has both Hoppable flags. The 42.23 facing-direction overload
  checks them independently. The native path test uses a 64-bit mask. Sign-extending the low 32 bits marked
  west walls as crops and changed eight player routes. For triangulation the x86-64 Clipper input rounds the
  float product before adding 0.5. Linux results for these native cases are UNKNOWN.

## Golden hashes per platform (2026-11-26)

`tools/oracle.sh` writes `tests/golden/engine/<case>.<os>.sha256` (`windows` under Git Bash, `linux`) and
`crates/zomboid-engine/tests/oracle_hashes.rs` reads the current platform's, skipping a case without one (`SKIPPED <case>:
no <os> golden hash yet`): the outputs differ by platform (path separators, the class of a `Path`). The 89 earlier
hashes, all measured on macOS, were dropped on 2026-11-27 (macOS is no longer a target; the measurements below that say
"macOS" record where a fact was measured, not a supported platform); the Linux ones are UNKNOWN until `sh tools/oracle.sh`
runs on a Linux install. `tools/oracle.sh` defaults to the Linux Steam layout (`$ROOT/jre64/bin/java`, `$ROOT/natives`)
and passes `--enable-final-field-mutation` only to a java that accepts it (JDK 26+). `luagame` and `menudraw` hold the path of their scratch
cache dir (the server settings label), so their test runs pz-dump on `tools/oracle.sh`'s own folder,
`<repo>/target/oracle/pz-oracle-<case>`, made fresh (checked: a fresh folder gives the probe's output byte for byte); their
hash holds for this checkout's location only.

Probe environment (since 2026-11-26, `tools/oracle.sh` `NL`/`JENV`, a probe input on every OS): every `java`/`$PZ_JRE`
call gets `-Dline.separator=<LF>` (a real newline character; checked with `od -c` on Windows: `println` then writes `\n`),
`-Duser.language=en -Duser.country=US` and `-Dstdout.encoding=UTF-8 -Dstderr.encoding=UTF-8` (a redirected stdout used
`native.encoding` before, Cp1252 on this Windows). The port's `System.lineSeparator()` is `zomboid_engine::java::line_separator`
(the platform's unless `set_line_separator` ran first, as `-Dline.separator`); `pz-dump` sets it to `\n` to match the probes
(used by `%n` in the formatter, `ConfigFile.write`, `LuaFileWriter.writeln`, `RADIO_SAVE.txt`). `ErosionIniProbe` sorts its
crafted files by name as a String (`File.compareTo` ignores case on Windows only: `debug_badday` came before `debug_True`).
Before these flags `body`, `climate`, `fmodbanks`, `lotheaders`, `luavm` differed in their CRLF line ends and `recipes`,
`xui` in Portuguese translations; all match now.

Windows 11 (JDK 27 for the probes, the game's `jre64` (Zulu 25) as `PZ_JRE`, JDK 27 x86-64 as `PZ_JRE_X86`, one case per
`sh tools/oracle.sh <case>` call, 2026-11-26): 55 cases identical and hashed: `tiledefs`, `lotheaders`, `lotpack`, `metagrid`,
`chunkobjects`, `collide`, `entitysprites`, `specialcollide`, `doortoggle`, `basements`, `los`, `losdoors`, `stairs`, `climate`,
`erosion`, `zombie`, `actioncontext`, `zombieai`, `pathfind`, `pathgraph`, `pathsearch`, `zombiehit`, `clothingitems`,
`outfitrandom`, `animsets`, `luacompile`, `luavm`, `luastring`, `luaos`, `javachars`, `translator`, `luaload`, `luaserver`,
`luaclient`, `luaboot`, `luagame`, `menudraw`, `recipes`, `vehicles`, `xui`, `sounds`, `erosionini`, `mapver`, `txtmodels`,
`xscene`, `animscene`, `animclips`, `glbmodels`, `glbanims`, `body`, `inventory`, `fmodbanks`, `fmodstrings`, `fmodevents`,
`scriptparser` (`mover`/`movercollide` identical too; they keep text goldens). Not hashed on Windows:
- No input on this machine: the cases over the isolated profile's save (`sandbox`, `chunksave`, `mapmeta`, `mapzone`,
  `zoneoutlines`, `zonetriangles`, `animalzones`, `gametime`, `moddata`, `outfits`, `items`, `gos`, `savemeta`, `visited`,
  `isoregion`, `invbytes`, `worlddictionary`; `radio`: pz-dump stops at `@real`, the save's `RADIO_SAVE.txt`), and `loot`
  (its argument list is longer than Windows' command line). `gos`, `savemeta`, `isoregion` and `animalzones` sort `File[]`
  with `File.compareTo` too: UNKNOWN whether that changes their order on Windows (only names differing by case would).
  UPDATE 2026-12-08: the Windows isolated profile now has a save (`2026-11-28_18-31-51`); `sandbox`, `chunksave`, `mapmeta`,
  `mapzone`, `animalzones`, `gametime`, `items` (after `tools/oracle.sh` falls back from the Microsoft Store `python3` stub
  to `python`), `gos`, `savemeta`, `visited`, `worlddictionary` and `isoregion` are identical and hashed on Windows. That
  save has no `isoregiondata/`: `IsoRegionProbe` and `pz-dump` now read a missing folder as empty (the `real` scenario is
  then the same as `none`; the crafted scenarios, written by the ORIGINAL writer, carry the measure), and the probe uses
  one work folder per scenario (after an exception `IsoRegionWorker.loadSaveMap` leaves `RegionHeader.bin` open, and
  Windows does not delete an open file).
- Probe not portable: `fmodsamples` (`FmodBanksProbe.createSoundQuiet` looks up the POSIX `dup`/`dup2`/`open` in the C
  library: `NoSuchElementException`, no such symbols on Windows).
  FIXED 2026-12-08: on Windows the probe no longer redirects fd 1 (ucrtbase's `_dup2` onto fd 1 closes the OS handle the
  JVM took for `System.out`, and the rest of the report was lost); `tools/oracle.sh` deletes the shim's digit-only lines
  instead (`java_filter`). `fmodsamples` is identical and hashed on Windows (37,366 lines).
- Different output on Windows, a real difference (first lines read; not fixed here):
  - `fonts`: the original's paths are Windows paths (`FONT media\fonts\CH\1x\...`, `FONTSFILE media\fonts\CH\fonts.txt`:
    `File.getPath` with `\`) where the port writes `/`; the probe's `$/` substitution (`base` = canonical path + `/`) never
    matches there, so `FILE`/`TEX`/`U` show absolute `E:\...` paths. Both need a decision (port the separator, or make the
    probe print `/`).
    DECIDED 2026-12-08: the probe prints `/` (`FontsProbe.slash`: `File.separatorChar` to `/` in the paths it collects and
    prints; Linux output unchanged). With that every line is identical on Windows (1,023,561 lines, hashed): the font data
    match, and the only difference was the separator in path TEXT. Still a port difference, not measured as behaviour:
    the port's path strings use `/` where the Windows original's use `\` (no code compares them here).
  - `mods`: the same separator in every mod path, and more: with `\` mapped to `/` the original's `modDirToMod` list and its
    file map (`MAP size 47448 abs 47454`, the mod files overriding game files; the port: `47454 abs 47454`, `GET ... unchanged`)
    still differ (1655 lines against 1568). UNKNOWN why.
    MEASURED 2026-12-08 (cause found, not fixed): `ModsProbe.p` now prints `/` too, which leaves 809 differing lines, all
    from path strings used as keys. The Windows original builds some mod paths with `\` and some with `/`, so `modDirToMod`
    holds the same folder under two keys (40 entries against the port's 38, in a different `HashMap` order because the
    keys hash differently) and the file map has 47,448 entries against 47,454. Fixing it means porting
    `java.io.File` path building (separator, `File.getPath` normalisation) through `ZomboidFileSystem` and `ChooseGameInfo`
    for Windows: the family "mod loading" is not proven on Windows until then.
    FIXED 2026-12-08 (branch `mods-windows`): the cause was the port, not the probe. On Windows `java.io.File` and
    `java.nio.file.Path` read both `\` and `/` as separators and write `\` (`WinNTFileSystem.normalize`/`resolve`), while
    a string built with `+ "/"` keeps its `/`: `setCacheDir` gives `<scratch>\java`, `getAllModFolders` lists
    `<cache>\mods\ModA`, and the probe's `read $S/mods/ModA` passes `<cache>/mods/ModA`, a second `modDirToMod` key. The
    port read `\` as an ordinary character, so its cache dir (`<scratch>/pz-oracle-mods\rust` from `Path::join`) never
    matched the '/' entries `searchFolders` returns: `loadMod`'s `getRelativeFile` gave the full path as the key (no mod
    file shadowed a game file) and the two key spellings collapsed into one. Ported: `java::file_normalize_win`
    (WinNTFileSystem.normalize, normalizePrefix), `java::file_absolute_win` (WinNTFileSystem.resolve, prefixLength,
    slashify; a `d:x` path on another drive taken against that drive's root: UNKNOWN), `java::FILE_SEPARATOR`;
    `ZomboidFileSystem.absolute_native`, `canonical_path_native`, `path_resolve_native`, and through them the mod side
    in the platform's form: `setCacheDir` (with its `replace("/", File.separator)`), `getCacheDirSub`, `getAllModFolders`
    and `getAllModFoldersAux` (`dir.resolve(name).toAbsolutePath()`), `getRelativeFile` (`new File(s).getAbsolutePath()`
    then `toURI`), `loadMod` (the file map's values `new File(entry).getAbsolutePath()`), `readDefaultModsTxt`,
    `PZFolder.setWithCatch`, `ChooseGameInfo.Mod` (`Paths.get(dir)`, `resolve`, `toAbsolutePath`, the
    `Paths.get(dir, "..", "..")` source name), `readModInfoAux`'s `mod.info`/poster/icon names and IndieFileLoader's
    `<cacheDir>\mods\<path>` fallback. `pz-dump mods` prints `File.separatorChar` as `/`, as `ModsProbe.p` does.
    `sh tools/oracle.sh mods` → `OK   mods: 1655 lines identical` (Windows 11, hashed in `mods.windows.sha256`); `fonts`,
    `luagame`, `msstartup`, `metagrid`, `translator` still identical. The Linux output of the changed code is UNKNOWN
    until `mods` runs there again (every new path function is the old one off Windows).
    THEN the game folder's side (same day, same branch): `init` writes the file map's values as
    `new File(entry).getAbsolutePath()` (+ `File.separator` for a `media/maps/` folder), so `\` on Windows as in the
    original; `open_path` reads both separators; `ChooseGameInfo.getMapDetails`' `map.dir` is
    `new File(file.getParent()).getAbsolutePath()` (`java::file_parent_native`, WinNTFileSystem's `getParent` with its
    prefix rule); `AngelCodeFont.parseFnt`'s page name is `fntFile.getParent() + File.separatorChar + file` then
    `replace("\\", "/")`. `pz-dump` prints paths as each probe does: `choosegameinfo` and `mods` cut the base in its
    native form (`base.canonicalFile.getPath()`), `fonts` maps the separator to `/` first (`FontsProbe.slash`).
    `choosegameinfo` (ChooseGameInfoProbe prints `\` as `\`: no mapping) failed in pz-dump before (`mapset: no map`:
    the crafted mod maps never reached the file map) and is now identical: `OK   choosegameinfo: 588 lines identical`
    (hashed in `choosegameinfo.windows.sha256`); `mods` 1655, `fonts` 1,023,561, `msstartup` 123, `metagrid` 1548,
    `translator` 119,451, `sounds` 160,014 lines identical after it. UNKNOWN on that run: `luagame` and `menuinput`, whose
    ORIGINAL side (the game probe) stopped at `VoiceManager.InitVMClient` with no output in that session (it ran to the
    end, identical, earlier the same day before this change; the Java side does not use the port).
  - `fdlibm`: `Math.exp`, `log`, `log10`, `pow`, `tan`, `tanh` differ in the last bit for some inputs (863 of the 64016 lines;
    `asin`/`acos`/`atan`/`sinh`/`cosh`/`expm1`/`scalb`/`atan2` and `StrictMath.sin`/`cos` match). Likely the x86-64 HotSpot libm
    intrinsics against the ported fdlibm (not measured: `-XX:-UseLibmIntrinsic` crashes this JRE with an access violation).
  - The native assimp of Windows (`jassimp64.dll`): `xmodelscene` (40 `faces` digests), `xmodels` (200 `elements`),
    `fbxscene` (2016 `materials`, 1 `channels`), `fbxmodelscene` (12 `faces`, 1 `channels`), `fbxanimscene` (1 `channels`),
    `fbxmodels` (57 `elements`, 3 `keyframes`), `fbxanims` (2 `keyframes`), `glbscene`/`glbmodelscene`/`glbanimscene`
    (66 `channels` each): section digests, equal line counts. The port follows the macOS x86-64 library (libc++ container
    order, see the glTF notes); UNKNOWN which of the DLL's differences (MSVC's STL order, its floating point) each is.
    UPDATE 2026-12-08 (`sh tools/measure_formats.sh`): `fbxanimscene` and `fbxanims` are now identical on Windows (hashed);
    `xmodelscene`, `xmodels`, `fbxscene`, `fbxmodelscene`, `fbxmodels`, `glbscene`, `glbmodelscene` and `glbanimscene`
    still differ. Left for later (noted in the planning doc "Zomboid-rs: próximo estado a portar").
    CORRECTED 2026-12-08 (branch `models-windows`): all of them are the DLL's STL, not its floating point, except one
    roughness value. `jassimp64.dll` is built with MSVC and links its runtime statically (imports only `KERNEL32.dll`); the
    port now follows it on Windows (`#[cfg(windows)]`, Linux unchanged): `std::unordered_map` in microsoft/STL `xhash`
    order (`native/assimp/msvc_map.rs`: FNV-1a 64 `std::hash`, power-of-two buckets from 8, new key in front of its
    bucket, x8 growth) for the glTF2 channel map, the FBX `fbx_unordered_map` (`GetUnparsedProperties` and the material
    `TextureMap`: `std::unordered_map` under MSVC, `std::map` in the libc++ build) and `JoinIdenticalVertices` (FNV-1a
    `hash<float>`, buckets indexed by `hash & mask`, the bucket walked oldest first with `equal_to` alone); `std::sort`
    of the bone weights is MSVC's insertion sort (stable) up to 32 elements; the FBX roughness
    `1.0f - sqrt(ShininessExponent) / 10.0f` is float on Windows (the `<cmath>` overload), double on Linux.
    `sh tools/oracle.sh` on Windows: `xmodelscene` 17564, `xmodels` 73499, `fbxscene` 21575, `fbxmodelscene` 19508,
    `fbxanimscene` 19543, `fbxmodels` 61379, `fbxanims` 24556, `glbscene` 1188, `glbmodelscene` 1105, `glbanimscene`
    1129 lines identical (hashed). MSVC `std::sort` of more than 32 weights on one vertex returns an error (no game file).
Linux (2026-11-27, Ubuntu x86-64, Steam install, JDK 25.0.5 for the probes, the game's `jre64` (25.0.1) as `PZ_JRE`, rustc
1.98.1, `sh tools/oracle.sh` with no argument): 65 cases identical and hashed: `tiledefs`, `fonts`, `lotheaders`, `lotpack`,
`metagrid`, `chunkobjects`, `collide`, `entitysprites`, `specialcollide`, `basements`, `climate`, `erosion`, `zombie`,
`actioncontext`, `zombieai`, `pathfind`, `pathgraph`, `pathsearch`, `zombiehit`, `clothingitems`, `outfitrandom`, `animsets`,
`luacompile`, `luavm`, `luastring`, `luaos`, `javachars`, `translator`, `luaload`, `luaserver`, `luaclient`, `luaboot`,
`luagame` (340482), `menudraw` (445), `loot`, `doortoggle`, `los`, `losdoors`, `stairs`, `items`, `recipes`, `vehicles`, `xui`,
`mods`, `sounds`, `erosionini`, `mapver`, `txtmodels`, `xscene`, `animscene`, `xmodelscene`, `xmodels`, `animclips`, `body`,
`inventory`, `fmodbanks`, `fmodstrings`, `fmodevents`, `fmodsamples`, the five `glb*`, `scriptparser`. The machine runs in
pt_BR: every probe now gets `-Duser.language=en -Duser.country=US` (`JENV` in `tools/oracle.sh`, see the probe environment above; before, `items`, `recipes`,
`xui` and `inventory` printed Portuguese names). Not hashed on Linux:
- No input on this machine (the author's save `profile/Saves/Sandbox/2026-11-07_22-34-13` is not here): `sandbox`,
  `worlddictionary`, `chunksave`, `mapmeta`, `mapzone`, `zoneoutlines`, `zonetriangles`, `animalzones`, `gametime`,
  `moddata`, `outfits`, `gos`, `savemeta`, `visited`, `isoregion`, `invbytes`. `SaveMetaProbe` emptied the committed
  `tests/savemeta_crafted` before failing on the missing save; it now checks the save first.
- `fdlibm`: `tan`, `exp`, `log`, `log10`, `pow`, `tanh` differ in the last bit (102 to 350 inputs each). On x86-64 HotSpot,
  `Math.tan/exp/log/log10/pow` are intrinsics (Intel libm stubs), not fdlibm, so the game's own JRE gives these values on
  this platform; the port follows fdlibm (measured on macOS arm64). Not ported: the x86-64 stubs. UNKNOWN for `tanh`.
- `fbx*` (the game's native Linux `libassimp`): `$mat.roughnessFactor` is computed in double on Linux (fixed, see
  `fbx/converter.rs`; BookHand.fbx 0.8585786); left: 4 `channels` digests (`fbxscene`, `fbxmodelscene`, `fbxanimscene`)
  and 8 to 11 `keyframes` digests (`fbxmodels`, `fbxanims`), rotation keys 1 ULP off (e.g. ModernCarWithDoors_Martin.fbx
  `r 52.0 0.6532814 -0.6532815 0.27059814 -0.2705981`, port `0.65328133 -0.6532816 0.27059817`). Likely the order of the
  sums in the compiled `GetRotationMatrix` (the port follows the macOS binary, `mul_in_library_order`): UNKNOWN until the
  Linux library is read.
- `radio`: fails in pz-dump (as on Windows).
`cargo test --release --workspace --no-fail-fast`: all pass (oracle_hashes over the 65 Linux hashes); with `--ignored`, the
real-content tests of `zomboid-lua` (6 of 7) and `zomboid-scene` (5 of 5) pass, `isolated_original_save_matches_java_load`
fails for want of the isolated save.

## Menu fixes: OPTIONS clipping, music, window size, Terms of Service (2026-12-13, Windows 11)

Four problems seen in the window client's main menu, each fixed the original's way.

- **OPTIONS screen (red panel, list spilling over the footer).** `zombie.ui.UIElement.setStencilRect` draws a red
  (1,0,0,1) quad into the stencil buffer with `glColorMask(false, false, false, false)`, `glStencilFunc(EQUAL)` and
  `glStencilOp(KEEP, KEEP, INCR)`; `clearStencilRect` at level 0 disables the test and clears depth+stencil. The CPU
  rasterizer (`zomboid_scene::ui_raster`) ignored the GL state calls in the draw list, so the red quad was painted and
  nothing was clipped. It now keeps a stencil plane and the GL state the draw list sets (STENCIL_TEST, ALPHA_TEST, BLEND,
  `glStencilFunc/Op/Mask`, `glColorMask`, `glAlphaFunc`, `glClear` with the stencil bit) with GL's per-fragment order
  (alpha test, stencil test and op, colour write mask). Test `set_stencil_rect_clips_and_its_red_quad_is_not_drawn`.
  Shots (`screenshots/menu/`, Rust only, profile copy, 1280x720): `options_before.png` (main: red panel, rows over
  BACK/ACCEPT/APPLY, the user's bug), `options_after.png`, `options_2560x1440.png`. Not compared with an original shot of
  the OPTIONS screen (the original was not launched): UNKNOWN per pixel; the `options`/`menu*` oracles cover the draw list,
  not the rasterizer.
- **Menu music silent.** The client's `fmod` cargo feature was off by default, so a normal build ran with
  `sound: built without the fmod feature; running silent` (`screenshots/menu/sound/menu_main_build_nofmod.log`:
  `INIT backend=none`). The feature is now on by default (both DLLs are delay-loaded; `--no-default-features` builds
  without it). Measured in a window run (`screenshots/menu/sound/menu_window_fmod.log`, `--sound-log`, which now also
  prints FMOD's output every 2 s): `INIT backend=fmod`, `START MusicCombined event:/Music/Main`, `STATUS output=Ok(Wasapi)
  drivers=Ok(2) driver=Ok(0) channels_playing=Ok((2, 2))` (the default WASAPI device). Heard by ear: UNKNOWN (agent run).
- **Window size and fullscreen.** Ported `GameWindow.InitDisplay` + `Core.setDisplayModeInternal` + lwjglx `Display`
  (read with `javap -c`): options.ini is loaded before the Lua starts (`client_boot::init_display`), `Core.width/height`
  (`CoreObject.width/height`, before the fixed 1280x720) come from it and feed `getScreenWidth/Height`, the player screen
  rects and `getOptionFontSizeReal` (auto font size: 720 → 1, 1080 → 2, 1440 → 3); with no options.ini the first run is
  `fullScreen=true` at the desktop size and the file is written. Window (`zomboid-client/src/display.rs`): the primary
  monitor; fullscreen = exclusive mode with the exact size, desktop depth, desktop refresh when the size is the desktop's
  (the mode loop of `setDisplayModeInternal`: else the closest width; test `fullscreen_takes_the_exact_size_else_the_closest_width`);
  borderless = undecorated at the monitor's size and origin; windowed = the asked size, centred, resizable. The frame is
  rasterized at Core's size, so fullscreen below the monitor size is the monitor scaling a native-size frame, as in the
  original. Measured: options.ini 1920x1080 and 2560x1440 give natively laid-out frames (`menu_1920x1080.png`,
  `options_2560x1440.png`); the isolated `profile/options.ini` (1280x720 windowed) still gives a 1280x720 window
  (`display: desktop 2560x1440 165 Hz; asked 1280x720 ...; window 1280x720`). NOT run live: exclusive fullscreen (it would
  switch the user's monitor mode). A resized window relays the menu out (Core.setScreenSize each frame, below); PLACEHOLDER:
  `user.language` is `en` (`Translator::default_user_language`); the in-game host still uses 1280x720
  (`ingame_host.rs`, `world_init_host.rs`); `initOptionsINI`'s other steps NOT PORTED.
- **OPTIONS: APPLY/ACCEPT did nothing (resolution included).** `MainOptions:apply` runs every GameOption's `apply`
  and then `getCore():saveOptions()`; the first Java method the port lacked threw, so the loop stopped and nothing was
  saved. With `ZRS_LUA_ERRORS=1` the chain was, in order: `Core.setResolutionAndFullScreen`, `Core.setOptionVSync`,
  `Core.getOptionOnStartup` (GameOption.restartRequired), `PerformanceSettings.setWaterQuality/setPuddlesQuality`,
  `Core.setOptionGamepadBindingPreset`, `CharacterInputBindingSet.saveAll`, plus `IsoPlayer.getPlayers` in an
  OnResolutionChange callback. Ported: `Core.setResolutionAndFullScreen` (isUseGameViewport is false: setDisplayMode,
  then setScreenSize at the display's size), `setDisplayModeInternal` (`exposed_methods::set_display_mode`: the same
  check, the `fullScreen` option, the target mode: desktop size for a borderless window, the size asked, or
  `display_mode::choose_fullscreen`), `Core.setScreenSize` (Core.width/height and `OnResolutionChange(oldW, oldH, w,
  h)`; GameWindow.frameStep's per-frame call with the window's size, so resizing the window now lays the menu out
  again instead of stretching it), `getScreenModes` filling a new `screenresolution.ini` from the monitor's modes
  (before: always empty, so a fresh cache dir offered only "CURRENT"; a file the port already wrote empty stays
  empty, as the original never refills it), the option setters MainOptions and the controller tab call
  (`setOptionVSync`, `setOptionTieredZombieUpdates`, `setOptionUIFBO`, `setOptionTooltipFont`, `setOptionScreenFilter`,
  the `setOptionVoice*`, `setOptionGamepadBindingPreset`, `setOptionControllerButtonStyle`, the chat opacity/fade
  setters, `setOptionCodeFontSize`, `setOptionActiveController`, `get/setOptionOnStartup`, `setAutoZoom`,
  `setMpTextColor`, `setDisplayCursor`, `DelayResetLua`, `zoomLevelsChanged`, `zoomOptionChanged(false)`),
  `PerformanceSettings.setWaterQuality/setPuddlesQuality`, `IsoPlayer.getPlayers`, `CharacterInputBindingSet.saveAll`.
  The window client carries out each mode (`display::apply`: exclusive fullscreen, borderless, or a resizable window,
  re-centred when it leaves fullscreen/borderless). Measured (Rust only, headless shot, a profile copy with the real
  game's `screenresolution.ini`, `--script` clicks): the list shows the monitor's modes
  (`screenshots/menu/options_resolution_list.png`); 1600 x 900 + APPLY: `Display mode changed to 1600x900`, `Screen
  resolution changed from 1280x720 to 1600x900`, the frame becomes 1600 x 900, options.ini `width=1600 height=900`
  and the original's "Keep these screen settings? Reverting in 18 seconds." dialog
  (`options_apply_confirm_1600x900.png`); Yes keeps it (`options_apply_yes_1600x900.png`), No goes back to 1280 x 720
  and writes it back (`options_apply_no_reverted.png`). NOT run: the same clicks in a live window (the window side is
  `display::apply`; exclusive fullscreen would switch the user's monitor). NOT PORTED side effects, each noted at its
  method: Display.setVSyncEnabled, VoiceManager, ObjectTooltip.checkFont, the IsoWater/IsoPuddles shaders, the
  offscreen buffer, the options' change listeners (OptionGamepadBindingPresetChanged...), Core.CheckDelayResetLua
  (options that need a Lua reset take effect at the next launch), reading/writing binding-set XML files.
- **Menu slow at the monitor's size (2560x1440); now drawn on the GPU.** The window client rasterized the menu on
  the CPU (`zomboid_scene::ui_raster`) on one thread every window frame: 181-212 ms a frame at 2560x1440 (45 ms at
  1280x720). The user's decision: the menu is drawn by the graphics card. `zomboid-client/src/ui_gpu.rs` replays the
  frame's sprite stream with wgpu into the window's frame texture: each glDraw a quad sampled bilinear (clamped, over
  the power-of-two TextureID with transparent padding), times the vertex colour, the glBlendFuncSeparate factors when
  GL_BLEND is on, an 8-bit stencil buffer for GL_STENCIL_TEST / glStencilFunc / glStencilOp / glStencilMask (glClear's
  stencil bit as a stencil-only quad through the write mask), glColorMask as the write mask, GL_ALPHA_TEST as a
  fragment discard, the avatar previews inserted at their place; textures upload again when their pixels change (the
  video, the animated loading man). The CPU rasterizer stays the reference (now drawn in bands of rows on all cores,
  same bytes: test `row_bands_give_the_bytes_one_pass_gives`) and is what a `--shot` writes; `--shot ... --gpu` draws
  with the GPU renderer on a device of its own and also writes the same frame's draw list through the CPU
  (`<out>.cpu.png`). Measured, same frame GPU vs CPU (`screenshots/menu/gpu_*.png` and `*_cpu_reference.png`):
  main menu 2560x1440 98.06 % of the pixels identical, the rest within 2/255; 1280x720 98.18 %, within 2; OPTIONS
  (stencil-clipped list) 98.48 %, within 2; Terms of Service (separate runs) 99.96 %, within 1. The 1-2 steps are the
  GPU's filtering and 8-bit blending against the reference's float math (the original draws through GL into an 8-bit
  frame too). Frame times (`ZRS_FRAME_TIMES=1`, headless, mean of 60 frames; "raster" waits for the GPU): 2560x1440
  logic 0.7 ms + drawing 0.1-0.2 ms on the GPU (before: 181-212 ms; the CPU in bands: 30 ms, 16-18 ms with the
  unchanged-frame skip); 1280x720 0.7 + 0.15 ms. A frame whose draw list, size and texture pixels did not change is
  not drawn again. NOT run: the live window (the same renderer into the window's texture; the user tests it). The
  in-game UI layer over the world (`rasterize_layer`, 1280x720, only when the draw list changes) is still the CPU
  rasterizer. A white rectangle in a capture of the user's window was a capture artefact (the user saw none).
- **Terms of Service on every launch.** `ISTermsOfServiceUI.OnGameStateEnter` leaves at once when
  `getCore():getTermsOfServiceVersion() == 1`, and ACCEPT writes it with `saveOptions()`. The port never loaded
  options.ini at boot, so the check always failed. With `init_display`: a copy of `profile/` (`termsOfServiceVersion=1`)
  opens the menu directly (`tos_accepted_profile.png`); an empty cache dir shows the ToS (`tos_first_run.png`), ACCEPT
  writes `termsOfServiceVersion=1`, and the next launch opens the menu (`tos_second_run.png`).

## MainScreenState on Linux (2026-12-07)

Ubuntu x86-64, JDK 25.0.5 probes, game build 25485521, `PZ_ROOT` = the Steam `projectzomboid` folder, repo outside it.
`sh tools/oracle.sh <case>`: `msstate` 514, `msrender` 1274, `msstartup` 117, `msmain` 654, `tislogo` 1492, `menudraw`
445, `menuinput` 137, `luagame` 340482 lines identical.
- `msmain` now runs the ORIGINAL `MainScreenState.main` (its bytecode reloaded with the window, native and
  outside-the-scratch-folder calls redirected to the probe). Corrects the earlier note that the argument loops were a
  hand transcription in the probe. New: `LimitSizeFileOutputStream` (main's console.txt) at 1 KB over 11 writes.
- `msrender` also runs the original `NinePatchTexture.render`/`renderPatch` (the four media/ui files, nearest and linear
  filters, 5 rectangles, 3 colours; inner Texture/TextureID allocated by the probe). The port keeps only the inner
  image's size, not its pixels: nothing draws a nine-patch on screen yet.
- `UIManager.getBlack`/`setBlack` ported and passed to render's fade quad (`menudraw` and `luagame` unchanged). Not
  oracle-checked beyond `msrender`'s fade arguments: the menu never sets fadeAlpha.
- `msstartup` runs with `LC_ALL=C.UTF-8` (the Linux error reason is strerror in the process locale), so its Linux hash
  does not depend on the system language. It prints the repo path (as `luagame` does): both Linux hashes hold for this
  clone's location only. The `luagame` Linux hash was stale (from 2026-11-27, before the menu grew) and is refreshed.
- Not ported from `main`, each with its reason: `Display.init`/`setIcon`, `RenderThread`, `GameWindow.InitGameThread`
  (need a GL window; boot slice), `Bullet.init`/JAssImp (natives), DebugLog/LoggerManager setup and `ProxyPrintStream`
  (the port has no Java console to tee), the asset managers. `ConnectToServerState`: multiplayer, out of scope. Bink:
  decoded on Linux (`bink` case); on Windows the SDK tables' offsets in `bink64.dll` are UNKNOWN.

## GameStateMachine and TermsOfServiceState (2026-12-07, Linux)

`zombie::game_states::game_state_machine` ports GameStateMachine (render, update, forceNextState), StateAction and
GameState's default methods; `terms_of_service_state` has all of TermsOfServiceState (enter, exit, update, render,
fromLua0). `MenuSession` drives GameWindow.init's state list (loopToState 1) with that machine instead of its own code.
`sh tools/oracle.sh gamestates` -> `OK   gamestates: 576 lines identical`: the ORIGINAL machine over scripted states
(tests/gamestates_cases.txt: empty list, loop and loopToState, no loop, redirectState, forceNext from outside and from
inside enter/update/exit/redirectState, yield/reenter, both IndexOutOfBoundsExceptions) and the ORIGINAL
TermsOfServiceState inside it, its LuaEventManager.triggerEvent, UIManager.clearArrays/render and Core frame calls
redirected to the probe (so what is compared is the order of those calls, not their effect).
Not ported: Core.StartFrame, EndFrame, StartFrameUI and EndFrameUI themselves (GL passes, the offscreen UI buffer,
imgui, blinkAlpha): `MenuSession` answers StartFrameUI with true and draws UIManager.render alone. MainScreenState in
`MenuSession` runs its whole enter, update and exit (next section).
Seen in the port only (headless `--menu --shot`, empty cache dir, 1280x720): the terms panel, and after `--click 609 506`
the main menu, with the `STATE: exit` lines for the TISLogoState and the TermsOfServiceState on stdout.

## MainScreenState in MenuSession, TISLogoState closed, LoadingQueueState (2026-12-07, Linux)

`MenuSession` now runs `zombie::game_states::main_screen_state`'s enter (video effects off under 8 GiB, the PZ_Logo
ScreenElement), update (the click debounce, the elements) and exit (the 250 ms fade, then the video dropped), and its
render reads Core's `optionDoVideoEffects`. The methods are `msstate`'s; the wiring is not compared with the original:
`cargo test -p zomboid-engine --test menu_session` (port only) enters, updates once and forces the exit; headless
`--menu --preview --shot --click 609 506 --frames 40` shows the main menu (`screenshots/port_menu_full_enter.png`).
Left out, with the reason:
- `GameClient.client = false`: the port has no GameClient.
- Music (`setMusicState`, `stopMusic`, `setMusicVolume`): SoundManager is the DummySoundManager, whose methods do nothing.
- The memory size is `/proc/meminfo`'s MemTotal; on Windows std has no call for it, so video effects are left as they are
  (what the original does when the MXBean throws).
- exit's passes are 33 ms apart on a counted clock (no wall clock in the core) and are not presented by the host, so the
  fade is not seen. Nothing in the menu leaves MainScreenState yet (UNKNOWN until Lua's `forceNextState` is wired).
- The "LOADED UP A TOTAL OF n TEXTURES" line (Texture.totalTextureID is not kept) and `ServerBrowser.Release` (no Steam).
- update's `DebugFileWatcher.update`, `ZomboidFileSystem.update` and `Core.CheckDelayResetLua`: not ported (file watching,
  mod changes and a delayed Lua reset).

TISLogoState: `exit` ported (ledger 8/8). `sh tools/oracle.sh tislogo` -> `OK   tislogo: 2275 lines identical`: besides the
update runs, the ORIGINAL constructor, enter, render, renderAttribution, centerOnScreen, setBounds and exit with the
texture, Core, SpriteRenderer, IndieGL and TextManager calls redirected to the probe, 6 screen sizes with all logos
ready and with one not ready and one missing: each quad's corners and colour, the FMOD line's position and alpha, every
LogoElement's bounds, UIManager.suspend. Not covered: the pixels (scaling filter, the FMOD line's glyphs).

LoadingQueueState (the server's login queue; single player passes straight through): all methods in
`zombie::game_states::loading_queue_state`. `sh tools/oracle.sh loadingqueue` -> `OK   loadingqueue: 267 lines
identical`: the ORIGINAL class over tests/loadingqueue_cases.txt (single player, queued and let in, Escape, the joypad's A
held at enter, a request that throws, a lost connection), its calls redirected to the probe and LoadingQueueUI replaced
by a stand-in, so what is compared is the fields and the order of the calls, not their effect. Not ported, behind the
`LoadingQueueHost` trait with no client implementation yet: GameClient, its connection, ConnectionManager, the joypad,
LoadingQueueUI, `ActiveMods.renderUI`; `redirectState` answers which state to make (its GameLoadingState is below).
`MenuSession` does not run this state: nothing in the port makes it yet.

## Loading-host stubs ported: setMusicState, WorldMapImages.Reset, WorldMapVisited.Reset, ChunkMapFilenames.clear (2026-12-12)

The client's GameLoadingState/LoadingQueueState host (`zombie/lua/loading_host.rs`) no longer prints "not ported" for these four:
`SoundManager.setMusicState` (`audio/sound_manager.rs`: the `ParameterMusicState` state and its labels 0..4; an unknown name
gives the Java `General.warn` text), `WorldMapImages.Reset` (`world_map/world_map_images.rs`: the `s_filenameToImages` cache is cleared),
`WorldMapVisited.Reset` (`WorldMapVisited::reset`: destroy and drop the instance) and `ChunkMapFilenames.clear` (`chunk_map_filenames.rs`:
dirFile, cacheDir and wxFolders emptied). PLACEHOLDER: the FMOD "MusicState" global parameter is only kept, nothing plays; (WorldMapImages
now holds its pyramids: see "Spawn screen map drawn from the image pyramid"); ChunkMapFilenames' constructor listing, getFilename and getDir are still not ported (iso_chunk_load builds the paths).
Proof: unit tests with expected values read from the Java (switch cases and State labels, the Reset/clear bodies) and the `gameloading`
and `loadingqueue` oracle cases, whose host calls are unchanged.

## GameLoadingState and its loading thread's control flow (2026-12-07, Linux)

`zombie::game_states::game_loading_state` ports enter, update, redirectState, exit, SendDone, Done, render, doQuickTips,
getNewQuickTip, loadQuickTipList, renderProgressIndicator and the loading thread's run and runInner (`run_loader`).
`sh tools/oracle.sh gameloading` -> `OK   gameloading: 4033 lines identical`: the ORIGINAL class and ScreenFader over tests/gameloading_cases.txt (a new game, a saved one, last
stand, tutorial, server, Multiplayer, noSave, a missing save directory, an empty save name, each failing call of enter,
a client getting its id, the safehouse push, the asleep player, the error screens, the conversion lines, the three intro
texts, click to skip with mouse and joypad, quick tips with scripted Rand draws, the walking figure; the thread: both
asset waits, when it saves, a server, the three early stops, a client, a throw from each of 20 calls), one screen size
(1280x720) and stand-in font heights and texture sizes. Every call out of the two classes is redirected to the probe, so
what is compared is the fields, the statics, latestSave.ini and the order and arguments of the calls, not their effect.

- Everything outside the state is the `GameLoadingHost` trait. Besides `pz-dump`'s, `MenuSession` implements it with
  the world load stubbed (corrected 2026-12-07; see "The loading screen in the window client").
- The thread ran on the probe's own thread (`Thread.run`), with `Object.wait` answered by `update`: no concurrency was
  compared. `run_loader` blocks in the host's `wait_asset_lock`; `MenuSession` runs it on the game's thread.
- NOT PORTED: making the IngameState (its port is below), the asset locks' monitors and InterruptedException, the Lua thread's `debugOwnerThread`.
- UNKNOWN for the wiring: `Translator.getUI().keySet()` order (a Java HashMap's, which decides the tip a Rand draw
  picks; the host must give the keys in that order), and the pixels of the loading screen.
- UNKNOWN: the effects of what the thread calls (`IsoWorld.init` beyond its first files, `GameWindow.save`, ChatManager, Bullet's physics
  meshes, the global object systems): all behind the host. `IsoWorld.init` does not run on the server, so no
  `server_case` covers it whole.

## IngameState's control flow (2026-12-07, Linux)

`zombie::game_states::ingame_state` ports the whole class: the constructor, enter, exit, yield, reenter, redirectState,
the display focus callbacks, update (updateInternal, UpdateStuff, TickMusicDirector, onTick, updateManagers), render
(the world frames, the world text and the screen UI), the debug overheads and their point translations,
debugFullyStreamedIn, createWorld, copyWorld, copyDirectory and countAllFiles.
`sh tools/oracle.sh ingame` -> `OK   ingame: 3331 lines identical`: the ORIGINAL class and ScreenFader over
tests/ingame_cases.txt (single player, client, server, split screen, Tutorial; the exit's fade, chunk release and every
caught exception; Core.exiting, a lost server, a world tick that throws and copies the save to `<name>_crash` on real
files, every debug editor by field and key; the frames with UI elements, sleeping players and the FPS graph; the debug
overheads over made-up squares and buildings at screen 1280x720). Every call out of the two classes is redirected to the
probe (data objects of the overheads and the enums run for real), so what is compared is the state's fields, the order
and arguments of the calls and the copied files, not the calls' effect.

- Everything outside the class is the `IngameHost` trait, which has no implementation but `pz-dump`'s: nothing in the
  port makes this state yet. A call out is a string naming the Java member (`call("iso.IsoWorld.update")`), not a
  typed method.
- NOT PORTED: `debugTimes` (System.nanoTime values the class only writes); `DebugType` is not told apart in debugln.
- UNKNOWN: the effects of everything called (`IsoWorld.update`/`render`, the managers, the resets and reloads of
  `exit`); threads (`ObjectAmbientEmitters.update` on the fork-join pool is made in place); Windows paths in
  createWorld/copyWorld; copying a directory that cannot be listed (the original throws a NullPointerException, the port
  logs an IOException); pixels.

## The loading screen in the window client (2026-12-07, Linux)

`zomboid-client <root> --menu --loading` forces the LoadingQueueState, and `MenuSession` hosts it and the
GameLoadingState in single player (`zombie::lua::loading_host`). Measured: `cargo test -p zomboid-engine --test
menu_session` (queue, loading, the thread over the stubs, "click to skip" after the intro, the click) and the shots
`screenshots/port_loading_f200.png` / `f2100.png` (the first intro line; "Click to Start"). No pixel comparison with the
game.

- Stubs, each printed once as `not ported: <member>`: everything that loads or saves the world (IsoWorld, physics,
  chat, global objects, GameWindow.save), the sounds. (The walking figure is ported since 2026-12-13, see "The loading
  screen's walking man".) Nothing of the world is loaded. The click does not make the IngameState: the session stays on the loading screen. (Corrected 2026-12-08:
  after a load that read a player, i.e. Continue on a save, the click now hands over to the client's world scene,
  see "From the loading screen to the world scene".)
- The menu's "Continue" gets here (2026-12-07; section below). "Tutorial" still does not (`createWorld`,
  `doTutorial`). (Corrected: this note said `ActiveMods` was not ported; it was, only not exposed to Lua.)
- The loading thread runs on the game's thread. The intro advances per frame (the window host does not move
  `fpsMultiplier`), so its speed follows the frame rate. (Corrected 2026-12-07: the load now runs the ported
  `IsoWorld.init`, which reads the save Continue chose; see "IsoWorld.init: the load reads the save".)

## The menu's "Continue" (2026-12-07, Linux)

A click on "Continue" now reaches the loading screen: `cargo test -p zomboid-engine --test menu_session`
(`clicking_continue_reaches_the_loading_screen`: a made-up Sandbox save, world version 249, no mods, player 1 alive).
`zombie::lua::exposed_savefile` gives the Lua `getSaveInfo`, `getLastPlayedDate`, `checkSavePlayerExists`,
`forceChangeState(LoadingQueueState.new())`, IsoWorld's game mode / world / map, `ActiveMods` and
`MapGroups.createGroups`; `SandboxOptions.resetToDefault` / `toLua` too.
`sh tools/oracle.sh saveinfo` -> `OK   saveinfo: 193 lines identical`: the ORIGINAL getSaveInfo and
checkSavePlayerExists over tests/saveinfo_cases.txt (map_ver.bin whole, old, cut short and with bad lengths; mods.txt;
players.db and vehicles.db alive, dead, nulls and not a database; map_p.bin; a missing save).

- UNKNOWN: the other Lua members (`getLastPlayedDate`, IsoWorld's setters, `forceChangeState`, `createGroups`) have no
  oracle of their own; the click was not compared with the game, and no save written by the game was tried.
- Dates are UTC (the port's calendar): the original shows the player's time zone, so the oracle runs it in UTC.
- (Until 2026-12-26, see "Mods" at the end.) NOT PORTED: a save with active mods stops at `createGroups` ("not ported"; the Lua state holds no ChooseGameInfo,
  and `getModInfoByID` is missing); a dead or missing player goes to character creation, not tried.
- `getMods()` / `getMapOrder()` gave Lua a copy of the list; since 2026-12-26 it is a live one (section "Mods").
- The world is not loaded and nothing is written to the save (the loading host's `no_save`). (Corrected 2026-12-07:
  the load now reads the save's first files, section below.)

## IsoWorld.init: the load reads the save (2026-12-07, Windows 11)

`zombie::iso::world_init` ports `IsoWorld.init` whole (single player, client and server branches) and
`readWorldVersion`; every call out of the method is the `WorldInitHost` trait (a string naming the Java member, as
IngameHost). `sh tools/oracle.sh worldinit` -> `OK   worldinit: 9159 lines identical`: `WorldInitProbe` runs the
ORIGINAL `init` with every outgoing call redirected (java.lang.classfile, `PZMath` and `GameWindow.ReadString` real)
over tests/worldinit_cases.txt (a new game, Continue with map_ver.bin / id_manager_data.bin / important_area_data.bin
and a live player, map_ver.bin cut short, the version error, tutorial, the new-game player made from the Lua descriptor,
a throwing WeatherFxMask, script and sprite-config errors, client checksum / spawn point / disconnect / network player,
a dedicated server and its soft reset, map_t.bin's GMTM on a server, WorldGenParams not present). Compared: the order
and arguments of the calls, the files read, IsoWorld's fields; not the calls' effect. Linux hash: UNKNOWN (not run).

`MenuSession` hosts it (`zombie::lua::world_init_host`): Continue now reads `map_ver.bin` (Core.gameMap, the world
version), `map_worldgen.bin` (`WorldGenParams.load`), `map_t.bin` (`GameTime.load`, if present), and builds the save
map's meta grid (`IsoMetaGrid.CreateStep1` over every lot header, widened by the generator's cells, then `CreateStep2`).
Measured: `cargo test -p zomboid-engine --test menu_session` (`clicking_continue_reaches_the_loading_screen`: version
249, the map, the generator's cells, the grid bounds against the map folder's lot header names, buildings loaded).

- A save the real game wrote (2026-12-07, `continue_reads_a_save_the_game_wrote`, over a copy of the first
  `profile/Saves/Sandbox/<name>`; skipped without one): `map_sand.bin` goes through `SandboxOptions.load` into
  `SandboxOptions.instance` and `SandboxVars` (`toLua`), and `SandboxOptions.save` gives back the game's file byte for
  byte; the meta grid's alarm settings come from it (Alarm, AlarmDecay, and the power grid from GameTime's world age
  against ElecShutModifier); `map_basements.bin` is merged into the grid (`Basements.beforeLoadMetaGrid` for a saved
  world); `map_meta.bin` goes through `IsoMetaGrid.load`; `map_zone.bin` (5632 zones), the `metagrid` cell files
  and `map_animals.bin` (121 animal zones) go through `IsoMetaGrid.load(name, loadZone / loadAnimalZones)` and
  `loadCells` (added 2026-12-08); `LoadPlayerForInfo` reads player 1's row of `players.db`
  (`PlayerDB.loadLocalPlayerInfo`, or `map_p.bin` when present), and IsoChunkMap.worldXa/Ya/Za and IsoWorld.worldX/Y
  equal the floored position and chunk the test reads from `players.db` itself. The load then goes on through
  `CellLoader.LoadCellBinaryChunk` (ported 2026-12-08, see "The first cell of a load" below; until then it stopped
  there, as a new game did).
  (Corrected: this note said the load stopped at `LoadPlayerForInfo` and that `map_sand.bin` and `map_meta.bin` were
  not read; the sandbox defaults were a PLACEHOLDER until this change.)
- Measured against the real game (2026-12-08, Windows 11, 2560x1440): the game run with the isolated profile
  (`-cachedir=<repo>/profile`), Continue on a copy of that save (`profile/Saves/Sandbox/medida_2026-12-08`; the
  original save untouched). Its `console.txt` between `SandboxOptions.load` and `OnLoadedMapZones`:
  `duplicate RoomDef.metaID for room at 10707,9484,0` (Basements.mergeRoomsOntoMetaCell), the 4 `invalid room metaID`
  lines of grid cell 25,33 (`#231`, `#327914`, `#327911`, `#655594`), `loading 5632 zones from map_zone.bin`,
  `loading 121 zones from map_animals.bin`. The port gives the same 7 lines in the same order
  (`continue_reads_a_save_the_game_wrote` checks them for that save). Before: the port did not print
  mergeRoomsOntoMetaCell's two `DebugType.General.error` lines (duplicate id / meta id); they are ported now, and the
  `basements` (5098 lines) and `mapmeta` (4953) oracles are still identical. (Corrected: this note said whether the
  game logs the same 4 rooms was UNKNOWN.) `Max #ZONES on one chunk is 27` (`processZones`): ported 2026-12-22, the same number (`newworldstate`).
- NOT PORTED (`SandboxOptions.applySettings`, `updateFromLua` and `handleOldZombiesFile1` were, until 2026-12-22, and so were a new
  world's basements and `IsoMetaGrid.processZones`): `PlayerDB.importPlayersFromVehiclesDB` (an old `vehicles.db`),
  applying the buildings of `player_buildings.bin` (`BuildingRoomsEditor.load`), the Lua world events, the parts of a chunk's data listed under "The first cell of a load"
  below, the world generator's Voronoi values in `CreateStep1`. (Corrected 2026-12-08: this note listed the tile
  definitions and all of the chunks' data as not ported.)
- UNKNOWN: the debug scenario (`KahluaTable.rawget`) and `initWeatherFx` are answered false (`WorldStreamer.isBusy`
  runs the ported streamer since 2026-12-08);
  the poisonous-food strings of GameTime's CorePoisonous are not wired; the loader threads of CreateStep1 run in order
  on one thread; the cells' id maps are not `compact()`ed after `IsoMetaGrid.load` (no observable effect here).
- Seen on this PC (2026-12-07): the golden hashes of `msmain`, `msrender` and `tislogo` no longer match, while
  `sh tools/oracle.sh` reports original and port identical for all three (654, 1274, 2275 lines): the output of both
  sides changed on this machine. Cause UNKNOWN; the goldens were left as committed.

## The first cell of a load: CellLoader.LoadCellBinaryChunk (2026-12-08, Windows 11)

Ported literally: `CellLoader.LoadCellBinaryChunk(IsoSpriteManager, int, int)` (`cell_loader::load_cell_binary_chunk_cell`),
`new IsoCell(256, 256)` (its four chunk maps), `IsoChunkMap`'s constructor, `CalcChunkWidth`, `setInitialPos`,
`LoadChunk`, `setChunkDirect` (`iso_chunk_map.rs`, with the statics `SharedChunks`, `chunkStore`, `worldXa/Ya`,
`chunkGridWidth`, `IsoChunk.nextLoadID`, `assignLoadID`, `IsoChunk.loadGridSquare` in `ChunkStatics`), and
`WorldStreamer.addJob`, `isBusy`, the single-player `threadLoop` (jobQueue to jobList, the `ChunkComparator` sort,
the pick from the end) and `DoChunkAlways` (`world_streamer.rs`). The calls out to a chunk's data go through the
`ChunkLoadHost` trait.

- Measured: `sh tools/oracle.sh cellload` -> `OK   cellload: 2898 lines identical`, and `cellload-edge` -> `946
  lines identical`. `CellLoadProbe` runs the ORIGINAL classes from the jar (child-first class loader) with only the
  chunk data calls redirected and logged (`IsoChunk.LoadChunk` answering true, `VehiclesDB2.loadChunk`,
  `loadInWorldStreamerThread`, `setCache`, `updateBuildings`, the `OnPostMapLoad` event) and `Thread.sleep`,
  `ChunkSaveWorker.Update`, `WorldReuserThread.run`, `PlayerDB`/`VehiclesDB2` updates made no-ops; then it runs the
  private `threadLoop` until `isBusy` is false, and IsoWorld.init's `loadGridSquare.copyTo` + `setChunkDirect` pass.
  Compared: the cell and its four chunk maps (player, ignore, world position, tile bounds, slot count), every job in
  the streamer's order (chunk, load id, `disk` when the save has `map/<wx>/<wy>.bin` else `new`), every
  `setChunkDirect` result, the filled slots of chunk map 0, `SharedChunks`, `nextLoadID`. Case `cellload`: the save
  `2026-11-28_18-31-51`'s player (squares 8036,11561, chunk 1004,1445), `chunkGridWidth` 19 (a 1920x1080 screen):
  361 chunks, all from the save, loaded from the last queued (1013,1454) back to the first, all 361 slots filled.
  Case `cellload-edge`: squares 20,15990 (the map's south-west corner), width 13: 117 valid chunks, all brand new,
  117 of 169 slots. The map bounds (cells 0,0 to 77,62) are arguments on both sides, from the lot header names.
- Measured: `continue_reads_a_save_the_game_wrote` now goes through the ported load on the real save: the 13x13
  window around the player (the session's 1280x720 screen gives `CalcChunkWidth` 13), each chunk once, all from the
  save's files, every slot of chunk map 0 filled with its chunk and marked loaded.
- ASSUMED (not measured): the World Streamer thread first looks at its queue after the main thread has queued every
  job (it sleeps 140 ms while its list is empty; queueing 361 jobs takes far less). If it woke in the middle, the
  original's load order would differ (the comparator gives every chunk the same score while `IsoPlayer.players` is
  empty, so the order is the reverse of the queue's order at the time of the pick). The final slots do not depend on
  the order; anything a chunk load draws from `Rand` would.
- Ported since (2026-12-08, the sections "Chunk data on Continue", "Continue chunk data oracle" and "Item creation Rand
  draws" at the end): the chunks' data (`IsoChunk.LoadChunk` -> `LoadOrCreate`: `LoadFromDiskOrBuffer` / `LoadBrandNew`
  through `CellLoader`), `loadInWorldStreamerThread`, `setCache`, `updateBuildings` (both no-ops in 42.21.0),
  `calculateZExtentsForChunkMap` and `VehiclesDB2.loadChunk`'s query and rows; the session hands the host the tile
  definitions, item scripts, `WorldDictionary.bin` and its `Rand`. Proven by `chunkload` (the original `LoadChunk` +
  `loadInWorldStreamerThread` over the 361 chunks of `cellload`: identical), `chunksave`, `itemcreate`, `zextents`,
  `vehload`. (Corrected: this bullet listed all of them as NOT PORTED.)
- NOT PORTED: in a chunk load, `WorldGenChunk.generateChunks` and `ZoneGenerator.genForaging` for brand-new chunks
  (so `chunkload-edge`, 117 brand-new chunks, differs from its first line: trees and blending flags),
  `IsoChunk.BackupBlam`, the `BaseVehicle` made from a vehicle row
  (`vehicleLoaded` from `new BaseVehicle` on: the session reports it), the Lua `OnCreate` and `ItemConfigurator`;
  outside it, the `OnPostMapLoad` Lua event, `doLoadGridsquare`, `ConnectMultitileObjects` over a non-empty object list (the new cell has none),
  `WorldReuserThread`, `IsoChunk.resetForStore` (a job whose chunk lost its maps: an error), a client's
  `LoadChunkForLater`, `processAllLoadGridSquare` (the per-frame path; the load takes the chunks with
  `setChunkDirect` itself). `CalcChunkWidth`'s `World.ChunkMap.*` debug options are taken as false (debug-only).
- UNKNOWN: the Linux hashes of `cellload` and `cellload-edge` (not run; the Linux save differs).

## From the loading screen to the world scene (2026-12-08, Windows 11)

When the loading screen is clicked through, the GameStateMachine leaves GameLoadingState (`GameLoadingState.exit`:
its fade to black, `UIManager.init`, ...) and enters the IngameState its `redirectState` names
(`zombie::lua::ingame_host`, over the port of IngameState's control flow in `game_states::ingame_state`). `MenuSession`
then runs `IngameState.update` and `render` each frame on the world `IsoWorld.init` loaded (`WorldLoad`).
`MenuSession::world_start` is still set when the load read a player (the save folder and the position from
`players.db`): `zomboid-client --menu` then makes the world scene on that save (`zomboid-client <root> --save <save>
--player <x> <y>`'s scene, built in the same process) and shows it in the menu's window, in the same event loop (a
handler that holds the menu until the click, then the scene); each world frame also runs one session frame.
(Corrected: until 2026-12-08 the IngameState was not made and the client ran itself again in a second process, the
window closing and reopening.)

What the host does for real: the cell's chunk maps and the chunks' `refs` (exit's), `IsoChunkMap.processAllLoadGridSquare`
(each chunk polled from `loadGridSquare` through `setChunkDirect` on the players' maps), `LuaEventManager.triggerEvent`
with its number arguments through the session's Lua (`OnGameStart`, `OnLoad`, `OnTickEvenPaused`, `OnTick`,
`OnPostRender`, ...), `UIManager.render`, `Thread.sleep` (moves the session's `System.currentTimeMillis()` on, so
GameLoadingState.exit's fade ends) and the ScreenFader quad. `UIManager.init` clears the UI list and sets
`showPausedMessage`.
Measured: `menu_session` (a new game: the click reaches the IngameState, the UI is cleared, renders draw no player's world;
Continue on a save the game wrote: `processAllLoadGridSquare` drains `loadGridSquare`, 3 frames give 3 updates and
player 0's `IsoWorld.render` each frame, the cell's map 0 still holds 169 chunks); the IngameState's own control flow
was already proven by the `ingame` oracle (every call redirected).
- PLACEHOLDER: `IsoPlayer.players[0]` is taken to exist when `LoadPlayerForInfo` read a player (the port makes no
  IsoPlayer: `setInstance` and `setCameraCharacter` are only recorded). Every other read of the host answers as a local
  single-player game with no debug mode and no option set (false, 0, "") and is named once in `Loading::not_ported`
  (`flag <member>`, `int <member>`, ...).
- PLACEHOLDER: the world scene still loads the save's chunks again on its own (zomboid-scene: `map/*.bin` through
  `IsoChunk.LoadOrCreate`, the rest from the map); the chunks the World Streamer loaded are not drawn. The session's UI
  (`UIManager.render`'s sprites) is not drawn over the world, and the window's input goes to the scene only.
- NOT PORTED: what nearly all of IngameState's calls do (`IsoWorld.update`, the managers, `IsoChunk.doLoadGridsquare`,
  `WorldReuserThread`, the rest of `UIManager.init`: SpeedControls, Clock, MoodlesUI, ...); `OnCreatePlayer`
  (GameLoadingState.exit); the UI elements that follow the game world (`renderframetext`). A `map_p.bin` save gives no
  world start (its position goes only to IsoChunkMap's statics).
- Driven in a window (2026-12-08, Windows 11, the user's clicks, save `2026-11-28_18-31-51`): menu, Continue, the
  loading screen's click, then the scene in the same window (over 1200 frames; one session frame under it 0.20 ms on
  average; 12 distinct Lua errors or exceptions from the in-game events). Three fixes it took: the main thread's stack
  (1 MiB on Windows by default, overflowed by the scene made inside the window handler: `zomboid-client/build.rs` reserves
  64 MiB), the scene's first redraw (an adopted window gets none from the system), and the World Streamer snapshot of a
  chunk holding an `IsoWorldInventoryObject` (its unnamed sprite now travels as such; the standalone `--save` scene
  failed on it too).
- Load time (2026-12-08, Windows 11, Kaspersky on, the game under `Program Files (x86)`): the scene took about 45 s to
  make, as it does alone, and now about 13 s (the cell 8.8 s, the combat assets 0.8 s, the Lua inventory UI 3.4 s; the
  `load timing:` log lines of `scene.rs`). Most of it was `ZomboidFileSystem.init`'s walk of the ~49k `media` entries,
  which stat'ed each entry two or three times (Java's `File.isDirectory` per child, then `getRelativeFile`'s own check):
  the port now takes each child's type from the directory listing and stats only what it did not list. Same results:
  `oracle_hashes` (148 pass; `msmain`, `msrender`, `tislogo` fail as they did before), `menu_session` 4/4,
  `lua_require_parity` IDENTICAL. Left: the WorldGen runtime (~3 s) is built twice, by the scene and by the streamer,
  and the scene reads the save the menu session already loaded.
  UPDATE 2026-12-09: with the async World Streamer (no `--persist-worldgen`) the render-side scene is a mirror the
  worker's first snapshot replaces, so it now makes WorldGen only when a chunk of its window must be generated
  (`scene::load_streaming_mirror`). Save `2026-11-28_18-31-51` at the player (81 of 81 chunks in the save, `RUST_LOG=info`):
  one `WorldGen runtime` (3.47 s, in the worker) instead of two; the scene's load 6.43 s instead of 9.36 s; the window
  still opens after the worker (9.44 s, the snapshot waited 3.16 s), so the time to the first frame did not change;
  memory 2.08 GB instead of 2.32 GB. Frames 30-43 of the same `--hold-keys S --capture-frames` run are byte-identical
  to the earlier capture (later ones differ by the walk's frame timing). Without a save both loaders still make it
  (every chunk generated).
  UPDATE 2026-12-09 (second step): the mirror now reads no chunk at all and takes them, with the atlas, from the worker's
  first snapshot right after `IsoWorld.init` (`accept_initial_snapshot` in the client). Same save and position: the
  scene logs `0 chunks read`, the chunks are read once (81 of 81, in the worker), one `WorldGen runtime` (2.51 s), the
  worker is ready in 8.14 s and the scene in 8.27 s (it was 9.44 s + the snapshot), so the first frame comes about
  1.2 s earlier. Frames 30-45 of the `--hold-keys S --capture-frames 30 20` run are byte-identical to the earlier
  capture (46, 48, 49 differ by the walk's frame timing, as between two earlier runs). Without a save the mirror no
  longer generates either: only the worker makes WorldGen.
  UPDATE 2026-12-09 (third step): from the menu (`--menu`), the scene and the World Streamer take the menu session's
  IsoWorld.metaGrid (`MenuSession::world_for_scene`, `scene::MenuWorld`) instead of running CreateStep1/2, the basements
  and the building keys again; the scene on the menu's thread also takes its ScriptManager (the worker loads its own:
  ScriptManager's Translator is `Rc`). A new world (no `map_basements.bin`) still makes its own. Measured by
  `cargo test --release -p zomboid-scene --test menu_world -- --ignored` (save `2026-11-28_18-31-51` copied, Continue,
  the loading screen and its click run headless, then the same scene loaded both ways): the same squares with the same
  objects and the same building keys; the menu's grid holds the flags of all 57545 unambiguous rooms of `map_meta.bin`
  (read by the test byte by byte), where the scene's own grid had `lightsActive` wrong in 21220 of them (drawn with
  `Random(1)`, the save's flags never read: CORRECTED). One scene load 5.57-6.71 s over the menu's grid, 7.39-7.96 s on
  its own (order swapped between runs; disk cache). NOT VERIFIED in the window: the port's menu in `profile` stops at
  its copy of the Terms of Service dialog, which the agent does not accept. Left: the chunks the menu's World Streamer
  already loaded are read again; the menu session's Lua (the inventory UI boots its own, about 5 s).
- The session's UI over the world (2026-12-09): IngameState.render draws `IsoWorld.render` then `UIManager.render`;
  the window client now composites the session's draw list of each frame over the scene, after the world and the
  client's own HUD (`session_ui.rs`), rasterized as a premultiplied layer (`ui_raster::rasterize_layer`; unit test:
  the layer over an image equals the frame drawn on that image, within 1.5 per channel) only when the list changed.
  Driven in the window (the user's clicks, save `2026-11-28_18-31-51`, `--capture-frames 60 5`): the session draws 40
  sprites, the version line `42.21.0 4a0e9546ec pzBullet(1.0.0.28)` at the bottom right, over the scene. That is all
  of its UI for now: the HUD (moodles, sidebar, clock, hotbar) is made by `OnCreatePlayer`, NOT PORTED (no IsoPlayer).
  Not compared with the real game's pixels; the per-frame cost after the change-only rasterization is not measured.
- players[0] and OnCreatePlayer (2026-12-09): the session answers `SystemDisabler.doPlayerCreation` (true, its
  initialiser) and `IsoCell.LoadPlayer` with PlayerDB.loadLocalPlayer(1): the row's data through `IsoPlayer::load`
  (the `save` oracle's reader) with the session's item factory, dictionary and sandbox, kept as `WorldLoad.player0`;
  the Lua sees it as IsoPlayer.players[0] / IsoPlayer.instance. Test (`menu_session`
  `continue_reads_a_save_the_game_wrote`, save `2026-11-28_18-31-51`): position and name equal the row's own columns
  (Eleanor Branson, 8036.52, 11561.73, 0), and the load logs nothing new. A dead row's health and `map_p.bin` are NOT
  PORTED; IsoWorldInit's own `players[0]` stays the probe's view (its LoadPlayer is a redirected call).
  GameLoadingState.exit now fires `OnCreatePlayer(0, players[0])`. `getSpecificPlayer`, `getPlayer`,
  `getNumActivePlayers` (IsoPlayer.numPlayers, 1) and `Core.isDedicated` (false) are ported, and `zombie.characters.IsoPlayer`
  (with java.lang.Short and IsoPlayer[]) is spliced into the exposed table from a Windows luaexpose measurement of the
  same day. Measured headless: the four OnCreatePlayer handlers now stop at IsoPlayer methods (`getPlayerNum` in
  ISPlayerDataObject/createUI, `getJoypadBind` in createInventoryInterface) and `Core.getGameMode`; OnGameStart, OnLoad
  and OnTick at `isDead`, `getPrimaryHandItem`, `isInventive`, `getIndex`, `getVehicle`: the IsoPlayer object's
  methods are NOT PORTED yet, so the HUD is still not made. Lua parity unchanged (22 kinds identical); engine tests
  pass except the three goldens already noted (msmain, msrender, tislogo; `sh tools/oracle.sh tislogo` identical).
  Then (same day) the IsoPlayer Lua object (`lua/exposed_player.rs`, the loaded IsoPlayer plus `playerIndex` 0,
  `health` 1.0 and `joypadBind` -1, their initialisers) answers getIndex/getPlayerNum, getJoypadBind, isDead,
  isInventive, getPrimaryHandItem, getVehicle, getX/getY/getZ, isLocalPlayer, getCharacterActions (an empty
  java.util.Stack, spliced at 185 from the same luaexpose measurement), getPerkLevel (the first perkList entry of the
  perk) and getCurrentState (null: PLACEHOLDER, the session runs no IsoPlayer.update yet); the globals
  getPlayerScreenLeft/Top/Width/Height (IsoCamera.getScreen*, numPlayers 1, Core 1280x720), getMouseX/getMouseY
  (Mouse.getXA/getYA outside the live UI) and `Core.getGameMode`. Measured headless: OnLoad (XpUpdate) runs through;
  OnCreatePlayer stops at `getCurrentSquare` (ISSearchManager) and `getInventory` (createInventoryInterface), OnTick at
  `screenToIsoX`, OnGameStart at unexposed classes. Lua parity unchanged; the oracle-hash cases this run touched
  (luagame, menudraw, menuinput, mods, sounds, choosegameinfo) equal their goldens when run with fresh scratch folders
  (the usual ones were left undeletable by an interrupted test run, which makes those tests fail until they are freed).
  Next round: IsoWorld.init's player block now runs on a Continue (`IsoPlayer.getInstance` answers the loaded
  players[0]), so `setCurrentSquareFromPosition` sets `current` from IsoCell.getGridSquare over chunk map 0
  (`IsoChunkMap::cell_grid_square`, getGridSquareDirect), falling to lower levels down to 0 as the original does;
  getCurrentSquare/getSquare return that square's Lua object (one per square) and getInventory the player's
  ItemContainer object. Measured headless: OnCreatePlayer now stops at `getCell` (ISSearchManager) and
  `ItemContainer.getCapacityWeight` (ISInventoryPage.loadWeight). Engine tests pass except the three known goldens.
  Then: IsoObject.getCell / IsoCell.getInstance answer the cell's Lua object (zombie.iso.IsoCell spliced at 186, with
  IsoCell$PerPlayerRender[] at 187, from the same luaexpose measurement; set when CellLoader makes the cell), and the
  player's ItemContainer.getCapacityWeight is IsoGameCharacter.getInventoryWeight (worn/hand items through
  getEquippedWeight with ZomboidGlobals.EquippedOrWornEncumbranceMultiplier, the key ring fake-equipped through
  InventoryContainer.getEquippedWeight, the rest getUnequippedWeight; Food/HandWeapon weights, ammo, fluid and hotbar
  weights NOT PORTED). The weight VALUE is UNKNOWN against the original (no oracle yet: the save's inventory is six
  worn clothes, Base.IDcard and Base.KeyRing). Measured headless: OnCreatePlayer now stops at `getTimestampMs`
  (ISSearchManager.new:1314, ported only with a live viewport) and `ItemContainer.new` (ISInventoryPage
  GetFloorContainer:1531). This last round was committed WITHOUT running the tests (the user paused the work).
  Tested on Linux 2026-12-09 (a save the real game wrote there, `Saves/Apocalypse/2026-12-09_09-47-12` copied to
  `Saves/Sandbox` for the test): engine tests and menu_session pass, Lua parity IDENTICAL. The run also found `mods`
  failing on Linux: getRelativeFile's folder slash follows `isDirectory` of the LOWER-CASED path (missing for a
  mixed-case folder on a case-sensitive disk); fixed, `mods` 1586, `choosegameinfo` 588, `fonts` identical.
  Then: `getTimestampMs`/`getTimestamp` read the session's clock (System.currentTimeMillis of the port) outside the
  live UI too (no oracle for the value). `getSearchMode` and zombie.iso.SearchMode (+ PlayerSearchMode,
  SearchModeFloat; spliced at 188-190 from the luaexpose measurement) are ported: `sh tools/oracle.sh searchmode`
  (SearchModeProbe: enable, fade in/out through update with GameTime.setMultiplier, override, the floats' setters,
  equalise, reset) 882 lines identical on Linux. The PlayerSearchMode.getShader* methods (isPlayerExterior) are NOT
  PORTED. Measured headless: OnCreatePlayer now stops at `IsoPlayer.isAiming` (ISSearchManager.updateVisionBonuses:1164)
  and `ItemContainer.new`; OnGameStart and OnTick as before; the session still draws 40 sprites.
  Then: IsoPlayer.isAiming (the throw timer `attackAnimThrowTimer`, set to System.currentTimeMillis at construction,
  else IsoGameCharacter.isAiming; the hostile-animation flags and `isAiming` stay false since the session runs no
  IsoPlayer.update) and isSneaking (`sneaking` from IsoGameCharacter.load). Both values UNKNOWN against the original (no
  oracle; for a just-loaded player the code gives false and the saved flag). Measured headless: OnCreatePlayer now
  stops at `IsoPlayer.getStats` (ISSearchManager.getPanicPenalty:1803) and `ItemContainer.new`.
  Then: IsoGameCharacter.getStats answers the player's one Stats object (the loaded IsoGameCharacter.stats) with
  get/set/add/remove/reset (CharacterStat.clamp), isAtMinimum/isAtMaximum/isAboveMinimum, getNicotineStress, the zombie
  counts, endurance and tripping accessors; zombie.characters.Stats, CharacterStat and CharacterStat[] spliced at
  191-193 from the luaexpose measurement (CharacterStat.PANIC and the rest: registry constants), with CharacterStat's
  getId/getMinimumValue/getMaximumValue/getDefaultValue/clamp/isAtMinimum/isAtMaximum. Tested in menu_session on the
  real save (one object, the save's temperature in 20..40, set clamps Panic to 100, reset gives 0); no oracle diff for
  the saved values beyond Stats.load. Measured headless: OnCreatePlayer now stops at `IsoGridSquare.getLightLevel`
  (forageSystem.getLightLevelPenalty:1889) and `ItemContainer.new`.
  Then: `ItemContainer.new("floor", nil, nil)` (the inventory page's floor container: id -1, capacity 50, the type;
  a fridge type, a square or a parent NOT PORTED), setExplored/isExplored/getType/getCapacity/getEffectiveCapacity/
  getMaxWeight on it and on the player's inventory (getMaxWeight there is the character's maxWeight, the field's 8:
  BodyDamage.Update's recomputation NOT PORTED; the Organized/Disorganized trait scaling NOT PORTED), and
  triggerEvent with 1 to 4 parameters (triggerEventGarbage). Tested in menu_session on the real save. Measured headless:
  OnCreatePlayer's inventory page now stops at `ItemContainer.getItems` (refreshBackpacks:1569: the items as Lua
  objects, getCategory/isEquipped/hasTag).
  Then: `ItemContainer.getItems` of the player's inventory (one ArrayList of the loaded items; a Lua-made container's
  NOT PORTED), each item a Lua object of the class Item.InstanceItem makes for its ItemType (a KEY_RING type has no
  branch there: NOT PORTED) with getFullType/getType/getID/getCategory (each class's own) /isItemType/hasTag(ItemTag),
  IsoGameCharacter.isEquipped (worn or in a hand), InventoryContainer.getInventory (the bag's one inner container:
  getCapacity `min(capacity, 50)`, getMaxWeight = getCapacity), and getEffectiveCapacity's Organized/Disorganized
  scaling. zombie.scripting.objects.ItemType (194) and InventoryItem with its 15 item classes (195-210) spliced from
  the luaexpose measurement (superclass chain not reproduced, as for every class there). Tested in menu_session on the
  real save (5 worn clothes, an ID card, a key ring). Measured headless: the inventory page now stops at
  `InventoryContainer.getTex` (refreshBackpacks:1574, the key ring's button: the item's texture, then getName).
  Then: InventoryItem.getTex/getTexture (`Texture.trygetTexture("Item_" + icon)`, else Question_On.png; clothing's
  tinted name and an IconsForTexture choice NOT PORTED), getName() (the saved name, else the script's translated
  display name, with the Broken/Worn prefix through IGUI_ClothingNaming; fluid, remote, vehicle part, blood,
  sharpness, empty drainable/weapon part and activated cases NOT PORTED) and getVisual/getClothingItem (null for an
  item without a ClothingItem and in no hand). Tested in menu_session on the real save: the key ring's name is the
  one the game saved ("Porta-chaves <character>", the game ran in Portuguese), its texture getTexture's Item_KeyRing.
  Measured headless: the inventory page's whole on-character branch of refreshBackpacks now runs; it stops at
  `IsoPlayer.getWornItems` (refreshContainer:2055).
  Then: IsoGameCharacter.getWornItems (one WornItems object: size/isEmpty/get, WornItem.getItem the same item object
  getItems lists, as the pane keys a table by them; zombie.characters.WornItems.WornItems/WornItem spliced from the
  luaexpose measurement), getPrimaryHandItem/getSecondaryHandItem (`leftHandItem`/`rightHandItem` as item objects),
  InventoryItem.isHidden/IsFood/getDisplayCategory/getUnequippedWeight, getName(IsoPlayer) and Clothing.getName
  (Dirty/Bloody/Soaked/Wet/Broken/Worn from the loaded fields), ItemContainer.contains(item) (own list only),
  setDrawDirty/isDrawDirty, getContainingItem and getItemsFromCategory (the player's inventory; a bag's NOT PORTED).
  Tested in menu_session on the real save. Measured headless: refreshContainer now runs whole; the page stops in
  updateItemCount at `getItemsFromCategory` of the key ring's inner container (countItemsRecursive:648): the items
  inside a bag have no Lua objects yet.
  Then: item objects carry a path (inventory index, then the index inside each bag), so a bag's inner container has
  its own getItems list (one per container, kept per path), getItemsFromCategory, contains and getContainingItem; the
  path walk is unit-tested on a bag inside a bag (the save's key ring is empty, so the real save does not exercise
  nested items). Tested in menu_session: luautils.countItemsRecursive over the inventory gives its items plus the
  ring's. Measured headless: the character's inventory page (ISInventoryPage, onCharacter) is now built whole; the
  loot page stops in refreshBackpacks' floor branch at `ItemContainer.removeItemsFromProcessItems`
  (refreshBackpacks:1638), which goes on to read the world squares around the player.
  Then: ItemContainer.removeItemsFromProcessItems and clear (a Lua-made container; on an empty one the processItems
  removal does nothing; a loaded container's NOT PORTED), IsoObject.getDir (the IsoDirections constant of the loaded
  `dir`, the same object `IsoDirections.N` etc. are, so the page's `==` holds) and the global getCell (the
  currentCell object). Tested in menu_session. Measured headless: the loot page stops at
  `IsoCell.getGridSquare` (refreshBackpacks:1661). The loaded cell lives only in the world-load host, so the Lua
  squares (one object per square, the player's current square among them), canReachTo and the square's object
  lists are the next front.
  Then (commit dbcb27a, made without re-running the checks after the last formatting edits; see "Where the HUD
  port stopped" below): the world squares in Lua. The loaded cell and chunks moved into `WorldLoad::grid`
  (`Rc<RefCell<WorldGrid>>`) and the chunk tables into `WorldLoad::chunk_tables` (`SharedTables`), both shared with
  the Lua state (`State::world_grid`, `world_tables`, set where `iso_cell` is); `IngameHost::chunk_refs` returns a
  `RefMut` (the `ingame` oracle case still reports 3331 identical lines after the change). Ported:
  IsoCell.getGridSquare (one GridSquareObject per square, cached in `State::squares`, the player's current square
  among them), IsoGridSquare.canReachTo (the existing `IsoGridSquare::can_reach_to`), getObjects (one list per
  square, each object a `MapObjectObject` of its own class; the 22 IsoObject classes spliced from the luaexpose
  measurement), getWorldObjects / getStaticMovingObjects (empty; a square with some NOT PORTED),
  getVehicleContainer (nil; a loaded vehicle row in the chunks around NOT PORTED), IsoObject.getContainerCount
  (the saved containers), ItemContainer.isLockedToCharacter (false), getOutermostContainer, getVehiclePart (nil),
  getParent, isEmpty, isEmptyOrUnwanted (empty only), getItems of an empty Lua-made container. Measured headless:
  refreshBackpacks runs whole on both pages (the save's 3x3 squares around the player, 10911,10037,0, hold no
  container, floor item or corpse); OnCreatePlayer now stops at `UIManager.setPlayerInventory`
  (createInventoryInterface:60). menu_session ("squares from Lua", "inventory pages from Lua") and the whole engine
  suite passed before the last formatting edits; rustfmt, clippy, the tests and the `ingame` oracle were not re-run
  after them.

### A new game from the menu: its save files and its player (2026-12-19)

Found by the user's run (`--menu`, Solo → new Apocalypse game, then Continue on it): Continue did nothing, the world had
no lighting and ESC / the Lua HUD had no player. Three gaps of the port's new game, fixed:
- Continue: the new save had no `mods.txt`, so `MainScreen.checkSaveFile` failed in `getMissingMods` (`saveInfo.activeMods`
  nil: "attempted index: getMods of non-table: null", reproduced headless on a copy of the save). `GameLoadingState.exit`'s
  `ActiveModsFile.write(getFileNameInCurrentSave("mods.txt"), ActiveMods.getById("currentGame"))` and
  `ActiveMods.setLoadedMods` are now done by the session host (`loading_host.rs`); `checkMissingMods`/`checkMissingMaps`
  stay no-ops (PLACEHOLDER, right for the vanilla game).
- Lighting: the client's world clock needs `map_t.bin` and `map_sand.bin` (its day length); the new game wrote no
  `map_sand.bin`, so no clock, no climate, no light. `new_game_save::write_initial` now writes it after `map_ver.bin`, as
  `GameWindow.save` does, from `SandboxOptions.instance.save` of the session (`WorldStart::sandbox_bin`).
- The player: IsoWorld.init's `new IsoPlayer(currentCell, getLuaPlayerDesc(), sq.getX(), sq.getY(), sq.getZ())`,
  `players[0] = player`, `setInstance` are now answered by the session host (`world_init_host.rs`), so OnCreatePlayer gets
  a player. PLACEHOLDER: the spawn square is taken as present (the session's cell does not stream there yet) and the new
  player's visual is left default (the client's simulated player is dressed; `session_player.rs` copies its state).
Not re-measured against the original: whether ESC and the HUD now work in the window (the user tests next). Oracles after
the change: ingame 3324, menuload 3774, gameloading 4052, worldinit 9222 lines identical; `menu_session` 8/8.

### Continue on a port-made save: the clothes (2026-12-20, Windows)

- The window closed on Continue with `unsupported body damage color choice Skirt_Long`. The new-game writer put the worn clothes
  in `HumanVisual.bodyVisuals` (in the original: wounds, bandages, stubble) and the outfit compositor refused a body visual with a
  colour of its own. New games now write that list empty (`addBodyVisualFromItemType`, the menu's stubble, is NOT PORTED); the
  clothes are saved as worn inventory items on exit.
- `zombie_outfit_visual::body_visual` applies tint and hue as `ModelInstanceTextureCreator.addClothingItem` does. A body visual with
  a model is NOT PORTED: it is left out with a warning. Saves already made lose the misfiled entries (no module in the item type)
  when read.
- Checked: `--continue-trace` now builds the scene's player and fails on any clothing left out. It reproduced the crash on a copy of the
  save; after the fix three port-made saves and `--new-game-trace` pass, all with worn=5. The window itself: UNKNOWN.
- UNKNOWN: a new game whose client dies before the controlled exit has no worn items in `players.db`.
- `IsoGridSquare.getLightLevel` (foraging overlay, OnCreatePlayer) is a PLACEHOLDER 1: the session has no square lighting yet.

### The HUD and the pause menu in the window (2026-12-20, Windows)

From the user's run of a new game at 2560x1440 (HUD twice as large and cut, upstream HUD under it, ESC closing the client):

- The session lays its UI out at Core's size, but the world's UI layer was a fixed 1280x720 crop stretched to the window (mouse
  included). It is now drawn at Core's size, on the menu window's device (the CPU reference drew it before).
- Windows open on a first game: `profile/Lua/layout.ini`, written by the real game at 2560x1440, has charinfowindow at 300,100
  `visible=true`, inventory0 at 427,0 853x480 and loot0 at 1280,0: the places the port's session gives them.
- ESC: the client's development shortcut (save and close) took it. In a game from the menu it is now only the session's. Ported for
  ToggleEscapeMenu: `IsoCell.getDrag`/`setDrag`; `GameSounds` is exposed (from the luaexpose measurement) with
  `fix3DListenerPosition` only (PLACEHOLDER: the client's listener does not move). `Core.quit` in a game is PLACEHOLDER: it saves and
  closes the client (the return to the main menu is NOT PORTED). Test: `menu_session`'s `escape_opens_and_closes_the_pause_menu`.
- `IsoPlayer.isPlayerMoving`, `IsoGameCharacter.isRunning`/`isSprinting` follow the simulated player: OnCreatePlayer had stopped in
  forageSystem on the first one.
- `zomboid_content::sandbox` refused world version 253, so a port-made save had no day length, no world clock and no lighting: fixed
  (same layout as 249; DayLength 28-30 from the 42.23 Java). The start date now follows `SandboxOptions.applySettings` and
  `GameTime.init` (1993-07-09 09:00 by default; it was the class's 2012-08-23). The helicopter's draws are NOT PORTED (0).
- A save without `recorded_media.bin` loads its player (RecordedMedia.load's empty list). Writing the file is NOT PORTED.
- The upstream HUD is neither drawn nor clicked when the session's HUD runs; LiveHud still carries sounds and the speed. No moodle
  icons until MoodlesUI is ported.
- Checked: `--new-game-trace` (new game, save, Continue: same character, clothing=5 worn=5); ingame 3324, menuload 3774, gameloading
  4052, worldinit 9222, luaclient 146691, menudraw 463, menuinput 155 lines identical. The window itself: UNKNOWN (not looked at yet).
- Still failing in game: `screenToIsoX` (an OnTick handler).

### The real HUD from OnCreatePlayer (2026-12-19, branch `feat/menus-hud`)

Goal of the slice: menus and HUD only from the ported Java and the installed Lua, the upstream imitation removed after.
Measured with the headless scratch `ocp_scratch` on a copy of `profile/Saves/Sandbox/2026-11-28_18-31-51` (1280x720,
loading screen clicked through, 60 in-game frames): before this slice OnCreatePlayer stopped at `IsoPlayer.isFemale`
and the session drew 98 sprites; now OnCreatePlayer runs to its end, OnLoad has no error, and the frame queues 1909
sprites (character window, health panel, equipped-item sidebar, hotbar, inventory and loot pages, vehicle dashboard,
designation-zone panel, survival guide window, speed buttons). No pixel or sprite oracle covers this yet: UNKNOWN
against the original (see "not done" below).

- PORTED, literal (commits d010555, 0c2a3c3, e263966, 688c500, bcdfcaa and the SpeedControls commit after them):
  `zombie.ui.NewWindow`, `NewHealthPanel`, `UI_BodyPart`, `HUDButton` (render, onMouseDown/Move/MoveOutside/Up),
  `RadialMenu`, `VehicleGauge`, `SpeedControls` and `SpeedControls.SCButton` (constructor, ButtonClicked,
  SetCorrectIconStates, SetCurrentGameSpeed, stepForward, render, update, mouse), `UIManager.init`'s SpeedControls
  and `UIManager.resize`'s SpeedControls placement (below the host's Clock); `characters.Safety`;
  `core.SurvivalGuideEntry` (the 96 registered entries in registration order, getText with getKeyName);
  `iso.areas.DesignationZoneAnimal.getAllZones`; the Lua-facing getters the HUD reads on BodyDamage, BodyPart,
  BodyPartType, IsoPlayer (getBodyDamage, getSafety, getModData, is*HandItem, hasTrait, isAsleep, the designation
  zone and offSetX/YUI fields), WornItems, InventoryItem attachments, SandboxOptions, PZMath, Color.interp, Core.
- PLACEHOLDER (labelled in the code): object identity of `getBodyParts`, `getAttachmentsProvided`,
  `SurvivalGuideEntry.getAll`/`getKeys` (a new list per call); `RadialMenu.getSliceIndexFromJoypad` -1 (no joypad);
  the HUDButton activate sound is not played (the session's sound manager is the dummy one); `getModData` is read from
  the save and not written back.
- NOT PORTED (each errors or is absent when reached): MoodlesUI, ObjectTooltip, UIDebugConsole and the
  ActionProgressBars of `UIManager.init` (the Clock is still drawn by the host after the UI list, not inside it);
  `PlayerCamera` and so `screenToIsoX/Y`, `isoToScreenX/Y` (DiggingUtil's OnTick fails each tick);
  `IsoGridSquare.getLightLevel` (left to the lighting work);
  `Safety.isToggleAllowed`/`toggleSafety`; the MP-only paths (getServerOptions, admin button).
- UNKNOWN: MoodlesUI keeps its rows in a `HashMap<MoodleType, ...>` and MoodleType has no `hashCode`, so the original's
  moodle order on screen follows identity hashes and may differ between JVM runs; a port must pick an order and an
  oracle must compare the set, not the order.
- Not done, and why: the upstream HUD (`zomboid-ui`, `hud_bridge`/LiveHud, `zomboid-game`, `inventory_panel`,
  `desktop_inventory`, `lua_inventory`, `lua_ui_renderer`, engine `ui_runtime`) is NOT removed. The real HUD above
  runs in the menu session, whose IsoPlayer is the saved player, while the client simulates a separate DesktopPlayer:
  the session's moodles, health and inventory do not follow play, and LiveHud also carries the gameplay sounds and
  the game speed the client reads. Removing it now leaves the game without a live HUD; it needs the session's player
  and the simulated player to be one object first. No HUD oracle case exists yet either (a Java probe that runs
  OnCreatePlayer headless and prints UIManager's sprite list).
- One IsoPlayer (2026-12-19, after the SpeedControls commit): the client's simulated player (`LocalPlayer`, the port
  of IsoPlayer.update) owns the character's state, and the menu session's `players[0]` takes it over once per frame
  before the session's UIManager.update and render (`lua::session_player`: Stats, BodyDamage, CharacterTraits, Xp,
  Moodles, position, direction, asleep, sneaking; the current square from the new position through the
  setCurrentSquareFromPosition search, now one function shared with the load). The world scene publishes the state
  after its update (`session_ui::set_player`), the menu session applies it before its frame, so the UI reads the
  player its last update left, as in the original's frame. Tested: `menu_session`'s
  `the_session_player_follows_the_simulated_player` (real save: after the sync the Lua reads the new getX/getY, the
  current square's getX/getY/getZ, getOverallBodyHealth 42 and ENDURANCE 0.25), 8/8 pass; `ingame` 3324 and
  `menuload` 3774 lines identical after the shared search. Not run in the window yet (no interactive check).
  NOT PORTED: a Lua write to one of those fields is replaced by the simulated player's value next frame (the
  simulation does not read the session's object back); the inventory is still two models (the session's
  ItemContainer from the save, the simulation's PlayerInventory), so the Lua inventory pages show the saved items;
  the current square is null once the player walks out of the chunks the session loaded (the session's cell does not
  stream). The upstream HUD stays until MoodlesUI is ported and the inventory is one model.
- Checked 2026-12-19 in the worktree after the SpeedControls commit (Windows 11): `sh tools/oracle.sh` menudraw 463,
  menuinput 155, menuload 3774, xui 98089, clock 283, luaclient 146691 lines identical; luaexpose re-measured;
  `cargo check -p zomboid-client` clean. luagame differs in 9 `BootstrapConnectPopup` layout values by one ULP
  (`d4078c00000000000` against `...001`) and in the worktree's own path (the golden holds for the main folder only):
  the original itself printed `...001` in the main checkout's run at 12:45 and `...000` in this one, while the port
  prints `...001` in both, so the flip is the original's run-to-run variation, not this branch (cause UNKNOWN).
  menuscreens and menucharacter were not run: their scripts and golden are being fixed for 42.23 in the main session.

### Where the HUD port stopped (2026-12-09)

Goal: 100% of the menus, HUD and UI. Method: run the headless measurement, port the blocker the real Lua hits,
test it on the real save in `crates/zomboid-engine/tests/menu_session.rs`, record it here, commit.

- Measure: `cargo test -q --release -p zomboid-scene --test ocp_scratch -- --ignored --nocapture` (untracked
  scratch `crates/zomboid-scene/tests/ocp_scratch.rs`, never committed); the 3rd `OnCreatePlayer` line printed is the inventory pages' blocker.
- dbcb27a checked 2026-12-09 (Windows 11): rustfmt on its new lines (one test line fixed; the 22 spliced
  `exposed_table.rs` entries keep the generated table's one-line style, like its 187 older ones), clippy with no
  warning on its lines, `cargo test -q --release -p zomboid-engine --no-fail-fast` (309 library tests pass;
  `oracle_hashes` fails only the known msmain/msrender/tislogo hashes and the five cases whose `target/` scratch
  folders are locked), `sh tools/oracle.sh ingame` 3331 lines identical. `continue_reads_a_save_the_game_wrote`
  expected 5 worn clothes; the save has 6 (belt included): the original `IsoPlayer.load` lists the same 6 in the
  `chunksave` oracle's PLY line, so the test was corrected to 6, and `menu_session` passes 4/4.
- PORTED 2026-12-09: `UIManager.setPlayerInventory` and `setPlayerInventoryTooltip` on the menu path
  (`exposed_ui`; player 0 only, as in Java; `UIManager.player_inventory_ui`/`player_loot_ui` and the tooltip pair;
  the desktop's live Lua UI keeps answering from `ui_runtime`). `isMouseOverInventory` and `UIManager.init`'s reset
  of the pair are NOT PORTED on this path. Tested in menu_session: after OnCreatePlayer the pair is the pages named
  "inventory0" and "loot0", index 1 leaves it, `(0, nil, nil)` clears it. Measured headless (`ocp_scratch`,
  `zomboid-scene`): OnCreatePlayer now stops at `IsoPlayer.isFemale` (createChildren:127, reached after
  createInventoryInterface:60), the session draws 59 sprites.
- Next blockers, in order:
  1. `IsoPlayer.isFemale` (createChildren:127), then the rest of createInventoryInterface / createPlayerData.
  2. OnCreatePlayer's `getLightLevel` handlers.
  3. OnGameStart: the unexposed `INSTANCE` / `getAll` / `getInstance` / `instance` reads.
  4. OnTick: `screenToIsoX`.
- Known gaps left NOT PORTED on purpose (each errors when reached): items on the floor (getWorldObjects with items),
  corpses (getStaticMovingObjects), containers of map objects (IsoObject.getContainerByIndex; containers of objects
  made from the map without a save part), vehicles (BaseVehicle from VehiclesDB2 rows), AddItem / filled Lua-made
  containers, InventoryItem.isUnwanted, the KEY_RING item class, Clothing textures and IconsForTexture.
- Exposure: new Java classes come from `tools/gen_lua_expose.py` run with the class names appended to its CLASSES
  line, then spliced into `exposed_table.rs` by global name (never regenerate the file wholesale). The splice helper
  used so far was a session scratch script, not in the repo: it appends the new `Exposed` entries of the named
  globals to the committed table and remaps every class index by class name (adding missing `JavaClass` lines,
  keeping the `cfg!` UnixPath entry); restore `tools/gen_lua_expose.py` and the table after generating.
- Flicker (the user's report on the `--menu` run): not reproduced in the standalone scene on the same save and position
  (`--capture-frames <dir> <first> <count>` writes the presented frames): at rest, frames 0-160 are byte-identical; while
  walking (`--hold-keys S`), consecutive frames differ only along sprite edges, the camera's subpixel steps (every
  sprite's edge moves by a pixel at a different frame), with no sprite missing. The `--menu` run (the user's clicks, 300
  frames from the scene's 30th, `--menu` passes `--capture-frames` and `--hold-keys` on to the scene) is the same: at rest
  identical frames, while the camera moves fine textures (leaves, grass, siding) shimmer inside the sprites, no sprite
  missing. The likely cause: the port draws at the camera's fractional position (`CamU.center`), where the original
  truncates it, `PlayerCamera.getOffX`/`getOffY` returning `(int) (offX + rightClickX)`.
  PORTED 2026-12-09 (`Camera::player_camera` in `zomboid-client/src/main.rs`): the world and the characters are drawn
  at the camera's top-left offset truncated toward zero to whole world pixels (`rightClickX/Y`, panning, still 0), and
  a right click picks through the same offset (`XToIso`). Measured with the same capture as above (save
  `2026-11-28_18-31-51`, player 8036.5215 11561.731, `--hold-keys S`, frames 30-179, zoom 0.5 display px per world px)
  and the best whole-pixel shift between consecutive frames (scratch script, edges and player masked): before, 64 of
  149 pairs were identical after a shift (the frames before the walk); after, 89 of 149, and the pairs within one world
  pixel are now byte-identical while walking. The other 60 pairs are a camera step of one world pixel, which at zoom 0.5
  is half a display pixel: the 2:1 downscale changes phase and fine textures still differ (mean 7.5-12 per pixel).
  The game does the same (measured 2026-12-09, real game, isolated profile, Continue on the same save, window 1280x720,
  `pzdrive.ps1 walkshots`: 40 client-area shots back to back, best whole-pixel shift per region, HUD and player left
  out): at the zoom it opened the save with (100%: the trash can 55 px wide) a walking step is a whole display pixel and
  the scenery residual stays near the at-rest noise (roof 0.59 walking, 0.40 at rest; grass and fence 1.41 / 0.36);
  zoomed out two wheel steps (the trash can 22 px, about 2.5x) the residual while walking is 3.9 (roof) and 4.6 (fence
  and grass) against 0.2 at rest. So the shimmer left at a zoomed-out view is the original's too; the magnitudes are not
  comparable (night lighting in the game, another zoom, other regions). Also measured: the game opened this save at
  100%, the port's window started at the equivalent of 200% (`zoom: 0.5`, the trash can 28 px). CORRECTED 2026-12-09:
  the start zoom is now ported (`MultiTextureFBO2.<init>`: zoom = targetZoom = 1.0F; `getDisplayZoom` keeps it while
  Core.width is not above Core.initialWidth, which GameLoadingState.enter makes equal): the port starts at 1.0, the
  trash can 55 px as in the game. Same save and spot, `--hold-keys S --capture-frames 30 60`: 31 of 59 frame pairs are
  a camera step and every one is byte-identical after its whole-pixel shift (residual 0; at 0.5 the stepping pairs
  left 9.2 on average, up to 29k pixels, the furniture shimmer the user saw). The game rewrote the save while running; it
  was restored from a copy afterwards (`chunk*`, `*meta*`, `sandbox` golden tests pass).
- The 12 Lua errors were not compared with the real client log. No pixel comparison with the game.

## The menu in a window, with the mouse (2026-11-25)

The logos before the terms (2026-11-28, Windows 11): `zombie::game_states::tis_logo_state` ports TISLogoState (enter,
exit, update, render, renderAttribution, LogoElement) and `MenuSession` now runs GameWindow.init's whole state list
(Core.debug off): the TISLogoState first (GameStateMachine's firstrun enter, `UIManager.suspend` while it is current:
UIManager.update/render return at once), then the TermsOfServiceState, whose enter now fires OnGameStateEnter (before,
the boot fired it), then the MainScreenState. Compared: `sh tools/oracle.sh tislogo` -> `OK   tislogo: 1492 lines
identical` (2275 with the render since 2026-12-07, above) (JDK 27, `TISLogoProbe`: the original class allocated without its constructor, enter then update per frame
over 8 runs: fpsMultiplier 1, 2.37, 0.5, a left click on frame 30 or 0, Space on 200, Escape on 5 at 2.37, Enter on
120; stage, screenNumber, alpha, targetAlpha, logoDisplayTime as float bits, noRender). Covered: the state machine and
its float arithmetic, GameTime.getMultiplier/getThirtyFPSMultiplier in the menu. Not compared with the original then (port
only, seen; the draw calls are compared since 2026-12-07, the pixels are not): the render, `screenshots/port_tis_logo.png` (`--shot ... --logo --frames 80`, the TIS logo at full alpha)
and `screenshots/port_tis_attribution.png` (`--logo --frames 260`); UNKNOWN until a capture of the real logos: positions,
the bilinear scaling of the logos, the FMOD line's font. Not ported: Core.StartFrame/EndFrame/StartFrameUI/EndFrameUI
around the draws, FPSTracking (fpsMultiplier stays 1 in the port's menu, so the logos last about 330 frames whatever the
frame rate: PLACEHOLDER), `PerformanceSettings.fboRenderChunk` false (SpriteRenderer.render's floor/ceil branch).
`--shot` now skips the logos as a player does (the left button held on the first frame, released on the next state's
first frame: one frame more than before, at (0, 0)); the terms frame after it is still 386 pixels off by 1 against
`screenshots/game_tos_1280x720.png`. Found while checking: on Windows the menu shows `renderOriginalBackground`'s
Title*.png, not the video: `VideoTexture::get_or_create` reads the SDK tables from `natives/libbink64.so`, and the
Windows install has `natives/bink64.dll` (not ported: its tables' offsets).
Same day, Windows (`PZ_NATIVES` = the game folder, where the DLLs are): `menudraw` 445 and `menuinput` 137 identical
(`menuinput.windows.sha256` new); `luagame` (340482 lines) differs in 3 doubles of `BootstrapConnectPopup`'s children
(`height`/`y` 1 ULP over, e.g. `d407b600000000000` vs `...001`): not from this slice (pz-dump does not run MenuSession).
UNKNOWN which Math call; likely the x86-64 libm intrinsics already seen in `fdlibm`.

The game states (2026-11-27, Linux): `MenuSession` now follows GameWindow.init's state list after the boot events: the
TermsOfServiceState (OnGameStateEnter) stays until its Lua sets `exit` (ACCEPT, or at once when `termsOfServiceVersion` is
already accepted), then GameStateMachine.update runs TermsOfServiceState.exit (`UIManager.clearArrays`) and
MainScreenState.enter (only its OnMainMenuEnter), in the frame's states.update between UIManager.update and the render
(GameWindow.logic's order). Before, OnMainMenuEnter ran at boot and the main menu's buttons were drawn under the terms
panel. Checked: a fresh cache dir's first frame (`--shot screenshots/port_tos_states.png`) against
`screenshots/game_tos_1280x720.png`: 386 pixels differ, all by 1 level, all inside the spiffo image (as `uidraw`); after
`--click 609 506` (ACCEPT) the frame is the main menu's buttons, version, LEGAL and Report Bug on black
(`screenshots/port_menu_after_accept.png`). Not ported then (ported since, see the sections above): TISLogoState (the logos before the terms), the rest of
MainScreenState.enter/render (the PZ_Logo screen element, its alpha fade, the music state) and the menu's background
(`getVideo`'s VideoTexture): the real menu (`screenshots/game_menu.png`, 1920x1050, Russian) shows both; no 1280x720
capture of the real main menu yet (UNKNOWN: the button layout at that size). The launcher's Original mode was run on Linux
on 2026-11-27: the game starts with the ProjectZomboid64.json arguments, `-nosteam` and `-cachedir=<game>/project_zomboid_rust/profile`
(a new profile shows the terms once; after ACCEPT a second Play went straight to the menu).
- The logo (2026-11-27, port only): `MainScreen:prerender` draws `PZ_Logo_New` (a `UI.pack` sub-texture) and lays out the
  buttons under it only when `MainScreenState.getInstance()` is not null, and from its second frame reads
  `UIManager.getMillisSinceLastRender()`. Ported: `MainScreenState.instance` (set after OnMainMenuEnter; still null in
  the oracles' probes, which never enter the state), `UIManager.render`'s `uiRenderTimeMS`/`uiRenderIntervalMS` (from
  System.currentTimeMillis, capped at 1 s; the client's clock now moves with the host's elapsed time),
  `getMillisSinceLastRender`/`getSecondsSinceLastRender`, and a pack sub-texture's load (`Texture.onBeforeReady`'s
  `setRegion` on the page's power-of-two size, the page size read from its PNG header with the pack index); `ui_raster`
  decodes pack pages from `media/texturepacks/<pack>.pack`. The logo fades in with `warningFade` (1.5/60 x
  getMultiplier per frame: about 400 frames); `--frames n` runs n more frames before `--shot`. Seen:
  `screenshots/port_menu_after_accept.png` (`--click 609 506 --frames 450`): logo top left, the buttons under it.
  `menudraw` 445, `luagame` 340482, `luaclient` 146715 still identical. NOT compared with the original at 1280x720
  (no capture yet): UNKNOWN whether position, size and fade match. Not ported: the background (MainScreenState.render:
  the Bink video `title_screen_background.bik`, or `renderOriginalBackground`'s Title*.png with lightning when the
  video is not valid or `doVideoEffects` is off), the screen fader, OnFETick.
- The menu video (2026-11-27, measured): `media/videos/title_screen_background.bik` is Bink 1 revision `i` (`BIKi`),
  1920x1080, 1800 frames, 60/1 fps, no audio track, video flags 0, 87 MB. The game decodes it in `natives/libbink64.so`,
  VideoTexture's JNI bridge, which links RAD's SDK statically: VideoTexture's static block loads `Bink2x64` then
  `bink64` on Linux, but libbink64.so has no DT_NEEDED on it and calls its own copies directly (`call 8b30
  <BinkCopyToBuffer>`, `jmp 9d80 <BinkDoFrame>`, no PLT); corrected 2026-11-27, an earlier note said the decode went
  through libBink2x64.so. `BinkVideo::GetCurrentFrame`
  calls `BinkCopyToBuffer(bink, buf, pitch = (w*4+15)&~15, h, 0, 0, 6)`: RGBA, 8294400 bytes a frame.
  `tests/original_probe/BinkProbe.java` runs those natives headless (the VideoTexture allocated without its
  constructor) as the synchronous RenderFrame does (processFrame, nextFrame) and prints `open 1`, then each frame's
  size, FNV-1a digest and isEndOfVideo (true on frame 1799 only).
- Compared (2026-11-27, Linux, the game's jre64, JDK 25.0.5 javac): `sh tools/oracle.sh bink` -> `OK   bink: 1801 lines
  identical`: all 1800 frames of the menu video, RGBA bit-exact (`pz-dump bink`, `zomboid_engine::native::bink::video`,
  test `oracle_hashes.rs::bink_matches_original`). Covered: this file only (block types 0-9 and the scaled subtypes
  as far as this video uses them, keyframe and inter frames, no alpha, no grayscale, revision `i`). Not covered:
  other revisions (the old colour bundle under flag 0x8000, `BIKk`'s XOR 0xbb), alpha planes, widths that are not a
  multiple of 16 (the blit's tail), motion vectors that leave the frame (the port uses the plane width as the stride;
  the SDK's buffer stride may be larger: UNKNOWN), audio (three of the screens' videos: see "The videos of the screens"). Speed: 37 ms a frame on one core
  then; now about 6 ms decode + 11 ms RGBA (64-bit bit reader, tabled products).
- The background (2026-11-27, port only): `zombie::game_states::main_screen_state` ports MainScreenState.render around
  UIManager.render (glBlendFunc(770, 771), the black screen quad, glBlendFunc(770, 770), renderBackground with its
  lightning state machine and `Rand.Next(150)` on RandStandard, renderOriginalBackground's Title*.png and the additive
  (770, 1) Title_lightning*.png, then the ScreenFader started from black: `zombie::ui::screen_fader`, 350 ms of
  System.currentTimeMillis). `ui_raster` now follows the frame's glBlendFuncSeparate and GL_BLEND entries (every sprite
  has the TransparentStyle, set up once). Seen: `screenshots/port_menu_after_accept.png` (Title art, logo, buttons).
  The terms frame still differs from `screenshots/game_tos_1280x720.png` in the same 386 pixels by 1 level.
  Compared (2026-11-27, Linux): the real menu in a 1280x720 window, `-nosteam`, a fresh cache dir with `width=1280
  height=720 fullScreen=false language=EN uiRenderOffscreen=false doVideoEffects=false termsOfServiceVersion=1`,
  `-Duser.language=en`, captured by the user (window, sent as lossy WebP, cropped at offset 0,0:
  `screenshots/game_menu_novideo_1280x720.png`) against the port's `--click 609 506 --frames 450`: outside the logo
  the mean difference is 1.9 levels (99th percentile 11), the size of WebP's loss; background art, button positions
  and texts, version, LEGAL match. Differ: the logo (mean 31.6: the real capture was taken earlier in the
  `warningFade` fade-in, both are frame-time dependent) and the Report Bug border (pure red 1 px in the Lua, smeared
  by WebP's chroma subsampling in the capture). Not a pixel-exact check: a lossless capture at a known frame would be. Not
  ported: lightningTime (nothing reads it), drawReloadingLua, ActiveMods.renderUI, JoypadManager.renderUI.
- The menu video on screen (2026-11-27, port only): `zombie::core::textures::video_texture` ports VideoTexture over
  the decoder (`getOrCreate` from `media/videos` with the tables of `natives/libbink64.so`, `isValid`, `RenderFrame`,
  the Texture with UVs 0..1), and MainScreenState.renderVideo draws it 16:9 centred (the original's GL_NEAREST
  upload, sampled nearest by `ui_raster`, which takes the frame through `ImageCache::set_rgba`). Measured: after the
  last frame the SDK goes back to frame 0 (BinkProbe frames 1800-1802 equal 0-2; `pz-dump bink` loops the same).
  PLACEHOLDER: the frame pacing (isReadyForNewFrame, shouldSkipFrame, the async decode one frame ahead): frames due
  by the host clock at the header's 60 fps are decoded, at most 4 a call. Seen: `screenshots/port_menu_video.png`
  (`zomboid-client .. --menu --shot ... --click 609 506 --frames 450`): the video's room behind the menu instead of
  Title*.png. Cost: about 6 ms decode + 11 ms RGBA a frame (one core), so the windowed client keeps up only roughly.
  Compared (2026-11-27, Linux, 42.21.0 `-nosteam`, a fresh cache dir with `width=1280 height=720 fullScreen=false
  language=EN uiRenderOffscreen=false doVideoEffects=true termsOfServiceVersion=1`, mouse outside the window): four
  lossless GNOME window captures, kept as their client areas (at 25,62 in the window shot):
  `screenshots/game_menu_video_{1..4}_client.png`. Searching the 1800 decoded frames over a video-only region (x 480..1270, y 10..640) finds frames
  1197, 1252, 1269, 1480 for captures taken at 15:18:27, :28, :28, :32 (consistent with 60 fps). Measured: the video
  quad is sampled BILINEAR (GL_LINEAR, pixel centres, edges clamped), not nearest as RenderFrame's glTexParameteri
  asks (nearest: mean 0.72 levels, 42% of pixels differ; bilinear: mean 0.06, the rest 1 level, the GPU's weight
  rounding); `ui_raster` now samples the video bilinear (`ImageCache::set_rgba`). End to end: `zomboid-client ..
  --menu --shot screenshots/port_menu_video_f1197.png --click 609 506 --frames 1200 --video-frame 1197` against
  capture 1, with every texture sampled nearest except the video: 855500 of 921600 pixels identical, 59555 off by
  1, all larger differences (6545 px, max 185) at the edges of the logo (`media/ui/PZ_Logo_New.png`, drawn scaled
  by MainScreen:prerender). With `ui_raster` sampling every texture bilinear (GL_LINEAR, a power-of-two TextureID's
  padding transparent past the image): 859360 identical, 62213 off by 1, 27 off by 2, none more: the real UI draws
  its textures bilinear. The terms frame (`screenshots/game_tos_1280x720.png`) stays at 386 pixels off by 1 either
  way (its quads are 1:1). With `--frames 450` the logo was still fading in (whites at 229). `--video-frame n` (not
  the original's) holds the video on frame n for such comparisons.
- Bink decoder (user's decision, 2026-11-27): our own Rust code from the SDK's code read with REA 6.10.1 + Ghidra 12.2
  in `natives/libBink2x64.so` (the same SDK; its decoder tables are byte-identical to libbink64.so's) and the public
  MultimediaWiki description; no FFmpeg (code or dependency). The SDK's fixed tables are read at run time from the
  player's own `natives/libbink64.so` (sha256 `47497f4eb060801a7fca91cd2947066a8bf9d325215209cb101257ed3ee6b67b`,
  offsets pinned to it in `video.rs`), never committed. Existing open decoders (searched 2026-11-27), none usable as
  code under MIT: FFmpeg `libavcodec/bink.c` (LGPL, the clean-room original), ScummVM `video/bink_decoder.cpp` (GPL,
  derived from FFmpeg's), NihAV `nihav-rad` (Rust, GPLv3/AGPL; its author offers relicensing on request). ffmpeg's
  YUV of frame 0 was used once as a reading aid (the port's planes equalled it; the first stored chroma plane is V).
  Reading notes (libBink2x64.so Ghidra addresses, image base 0x100000; file offsets there in brackets, libbink64.so's
  in `video.rs`), all confirmed by the oracle above:
  - Frame (`0x132de0`, no alpha): a 32-bit word = byte offset of the first chroma plane, the luma plane, then V at
    that offset, then U at the 32-bit word after V's last bit. Planes: luma rounded to 8, chroma `ceil(x/2)` rounded
    to 8 (`0x114080`); two buffers per plane, swapped each frame.
  - Plane (`0x133180`): the trees in order block types, sub-block types, 16 colour-high trees, colours, pattern, x
    and y motion, run. Per row of 8: each bundle refilled only when used up, in order block types, sub types,
    colours, pattern, x, y, intra DC, inter DC, run; the count field is `bitlen(n + 511)` bits (n = blocks per row,
    `w/16`, `64 * blocks`, `8 * blocks`, `48 * blocks`), 0 or over the capacity = dead bundle.
  - Trees (`0x135da0`): 4 bits pick one of 16 direct lookup tables [`0x4760 + u32[0x4b40 + 4*t]`, `2^maxbits` bytes,
    `maxbits = byte[0x3370 + t]`], each byte `(len << 4) | leaf`, LSB first (every one a complete prefix code; this is
    why a search for 16-byte length tables found nothing). Tree 0: identity order. Else 1 bit: explicit order (3 bits
    `n`, then `n + 1` symbols: MultimediaWiki says `n`) or 2 bits depth and the pair-swap/merge shuffle.
  - Bundles: types (`0x135600`) 1 bit fill-with-4-bits or values where 12-15 repeat the last one 4/8/12/32 times
    [`0x340c`]; colours (`0x135340`) high nibble with the tree picked by the previous high nibble (kept for the
    plane), 1 bit = one value repeated; pattern two nibbles a byte, low first; motion (`0x135860`) values with a sign
    bit after non-zero ones; DC (`0x135ac0`) an 11-bit start (inter: 10 bits + sign), then chunks of up to 8 deltas
    with a 4-bit size each (0 = repeat).
  - Blocks: 0 copy, 1 scaled 16x16 (only on even block rows with 16 px left; subtypes 3, 5, 6, 8, 9), 2 motion copy,
    3 run fill over pattern order [`0xc520`, 16 x 64] (runs `run+1`, 1 bit copy/repeat, a last colour when 63 were
    filled), 4 motion + residue, 5 intra DCT, 6 fill, 7 inter DCT, 8 two colours + 8 pattern bytes (bit 1 = second,
    bit 0 = left pixel), 9 64 raw colours. Motion outside the reference (linear bound check) skips the block, no bits.
  - Coefficients (`0x13aea0`): 4 bits `nbits`; a work list of `(index << 2) | mode`, starting with groups of 20 at
    4, 24, 44 (mode 0: four singles now, then a mode-1 group of 16 after them) and singles at 1, 2, 3; mode 1 splits
    into four groups of 4 (mode 2); a group of 4 gives each single 1 bit: 0 = value now, 1 = pushed to the front as a
    pending single (mode 3) for the next pass. Passes from `nbits` down to 1; a value reads `bits` bits: low `bits-1`
    under an implicit top bit, the top one the sign. List position to 8x8 order: the `SCAN` table in `video.rs` (the
    copy at the function end; the residue's byte order in `0x13bb70` is the same permutation).
  - Dequantisation and IDCT (`0x13a460`, scaled `0x13a7a0`, inter `0x13ab20`): `c * q >> 11` with 16 x 64 i32 tables
    (intra [`0xb4e0`], inter [`0xa4e0`]), an 8-point integer IDCT (constants 0xb50, 0xec8, -0x14e8, 0x8a9, `>> 11`),
    columns then rows, `(x + 0x7f) >> 8` low byte, no clamp (inter adds to the reference, wrapping).
  - Residue (`0x13b720`): 7 bits count (in the block), 3 bits top plane; per plane first one bit per value found so
    far (grow by the mask), then the list walk (groups of 20 at 4, 24, 44 and a 4-group at 0), new values `+-mask`;
    stops after `count + 1` applied values; added wrapping to the reference.
  - Colour (libbink64.so `BinkBlit_init` and the SSE2 kernel at file 0x2ad00, surface 6): chroma 9/3/3/1 (vertical
    3 x row + the row above for even output rows, below for odd; horizontal 3 x column + the left neighbour for even
    columns, the right for odd; edges repeat), the float matrix at file 0x2f480 turned to fixed point (`* 4096` for
    the coefficients, `* 2048` for the offsets, rounded half away from zero), `pmulhw`, a 2x2 ordered dither (0, 4 /
    6, 2 eighths), `>> 3`, saturated, alpha 255.

`zomboid-client <game> --menu` (the launcher's Port mode) boots the port to the main menu (`zombie::lua::client_boot::MenuSession`: the steps of `luagame` without the probe inputs, with the host's wall clock; on 2026-11-25 what was not ported failed inside `OnMainMenuEnter`'s protected call at `CreditsRoleGroup.getAll` from `CreditsScreen:create`; since 2026-11-26 `luagame` runs the whole menu, the windowed client not run again since) and shows one frame per redraw: `UIManager.update` with the window's mouse, `SpriteRenderState.prePopulating`, `UIManager.render`, rasterized by `zomboid_scene::ui_raster` at 1280x720 and scaled to the window. `--shot out.png [--hover x y] [--click x y]` writes a frame without a window. Checked: the first frame equals `screenshots/game_tos_1280x720.png` as the `uidraw` image does (max difference 1 level, inside the spiffo image); `screenshots/port_menu_window.png` is the window.

Menu preview (2026-11-25, NOT the original's behaviour, never used by an oracle): `zomboid-client <game> --menu --preview` runs `zombie::lua::client_boot::PREVIEW_SHIM` before `OnMainMenuEnter`: every global class table's `create` (but MainScreen's) runs in a `pcall`, so a sub-screen whose `create` reaches something not ported stays half-built and `MainScreen:instantiate` goes on; each failure is printed as `boot (not ported yet): preview: <Class>:create: <error>`. State: with the preview, `OnMainMenuEnter` now completes (MainScreen instantiated, added to the UIManager, `update` run). Failing creates: CreditsScreen (`CreditsRoleGroup.getAll`), LoadGameScreen (`isDesktopOpenSupported`), CoopOptionsScreen (`Colors.GetColorByName`), MultiplayerUI (`isPublicServerListAllowed`), MapSpawnSelect (a missing class table's `new`), ModSelector (`Texture.getWhite`), ServerSettingsScreen (`getServerSettingsManager`). Ported for it (past luagame's cut, no oracle covers them yet): `deleteAllGameModeSaves` (deletes `<cache>/Saves/<mode>`), `isSteamRunningOnSteamDeck` (false: no Steam), `getServerAddressFromArgs`/`getServerPasswordFromArgs` (null: no `-connect`). Still: after ACCEPT the frame is empty except the LEGAL/Report Bug buttons and the version (`screenshots/menu_preview_main.png`, `--shot ... --click 609 506`); UNKNOWN why (likely the TermsOfServiceState exit and MainScreenState's enter/update, the frame loop and MainScreen's fade-in, none ported). Next: find what the original does between ACCEPT and the visible menu (TermsOfServiceState.update/exit, MainScreenState.enter, `MainScreen.instance:setVisible`), then port the failing creates above one by one with the luagame cut (`CreditsRoleGroup.getAll` first).
- Ported for the mouse: `UIManager.update` (the pending lists, always-on-top/toTop last, back-most first, the left button on the elements and the `OnMouseDown`/`OnMouseUp`/`OnRightMouseDown`/`OnRightMouseUp`/`OnKey*` events, the mouse move, `lastMouseX/Y`, `updateUIElements`), `UIElement.onMouseDown` (with `isDoubleClick`: 5 px, 500 ms of the host's clock), `onMouseDoubleClick`, `onMouseUp`, `onMouseUpOutside`, `onMouseDownOutside`, `onMouseMove`, `onMouseMoveOutside`, `update`, `isPointOver`, `isMouseOver`; `Mouse` (position and button states fed by the host); `UIManager.setShowPausedMessage/isShowPausedMessage/getSpeedControls` (null in the menu); `getSoundManager` = `DummySoundManager` (the `-nosound` client: `playUISound` 0, `isPlayingUISound` false, `stopUISound`), spliced into `exposed_table.rs` from the Linux measurement.
- Seen working (port only, `--click 600 505` on ACCEPT): `ISButton:onMouseUp` → `ISTermsOfServiceUI:onButtonAccept` writes `termsOfServiceVersion=1` to the port's options.ini and removes the panel. The screen was then empty (2026-11-25): `MainScreen` stopped before `addToUIManager`.
- Compared (2026-11-27, Linux, JDK 25.0.5 probes, en_US, 1280x720, pinned calendar): `sh tools/oracle.sh menuinput` ->
  `OK   menuinput: 137 lines identical` (130 before the keyboard frames). `MenuInputProbe` builds luagame's menu, marks LWJGL's two cached MouseStates
  created with 8 buttons (headless none is, and `Mouse.getButtonCount()` is then 0: no click is handled), then runs 7
  frames 1100 ms apart, each setting Mouse's x, y and left button (previous states kept as Mouse.update keeps them),
  the whole UIManager.update, prePopulating and UIManager.render: still at (0,0); over ACCEPT; left down; left up
  (`onButtonAccept`: the panel goes, 445 -> 122 sprites, `termsOfServiceVersion=1` written); still; over SOLO (its
  hover quad: 123); still; over CREDITS (182, 655); left down; left up (the credits screen: 77); still; Escape
  down; Escape up (MainScreen:onKeyRelease through ToggleEscapeMenu closes it: 123); still. It prints each frame's sprite counts and the last frame's TextureDraws; `pz-dump
  menuinput` runs the same script on the port with System.currentTimeMillis moving 1100 ms a frame. The 1100 ms gaps
  make the frames timing-free: every UITransition fade has run out and UIManager's render interval is at its 1000 ms
  cap. Ported for it: `UITransition.UpdateAll` (in UIManager.render; `TransitionClock` on the UIManager, read by
  `UITransition.update`; before, the clock stayed 0 and no hover fade ever rose), and MainScreenState.update's
  `OnFETick` in the windowed client (no Lua of the game listens to it), and the keyboard: `GameKeyboard.update` (run
  before UIManager.update, as GameWindow.logic does; `zombie::input::game_keyboard` holds its statics and the polled
  KeyboardState, the probe marks LWJGL's KeyboardStates created as for the mouse), `UIManager.onKeyPress/onKeyRepeat/
  onKeyRelease` and `UIElement.onConsumeKey*` with `isKeyConsumed`, and `org.lwjglx.input.KeyCodes.toLwjglKey` (the
  GLFW to LWJGL table, from Vineflower on the class) for the window: the client maps winit's physical keys to GLFW
  codes (host glue) and feeds the held keys each frame. Core.currentTextEntryBox is not ported (never typing). Not
  covered: frames closer than a fade's length (the fade values in between), double clicks, the right button, the
  wheel, held-key repeats, text entry, the windowed client's key mapping (not run with a real keyboard yet). Not ported: the right and other buttons on elements, the wheel, picking, Gizmos, tooltips, text entry.

## The first UI frame (UIManager.render) by direct port (2026-11-25)

`sh tools/oracle.sh menudraw` → `OK   menudraw: 445 lines identical` (2026-11-26, Windows 11, JDK 27, en_US, the default 1280x720 screen, the whole menu and the pinned clock; 326 lines on 2026-11-25, Linux, with the cut). `MenuDrawProbe` builds the menu as `LuaGameProbe` does (same steps, GlChecksAgent, locale and slice cut), moves `toRemove`/`toAdd` into `UI` (the first lines of `UIManager.update`), runs one `UIManager.render()` and prints every `TextureDraw` it queued in `SpriteRenderer`'s populating state (UI list, then main): type, texture name, the 4 vertices, UVs, colours, the GL ints `a b c d` and the sprite's Style. `pz-dump menudraw` does the same on the port.
- What the frame drew on 2026-11-25: only `ISTermsOfServiceUI` (the one element in `UI`; `MainScreen` did not reach `UIManager` before the cut; since 2026-11-26 `UI` holds the three elements `toAdd` had, and the frame's 445 draws include the main menu's): `glEnable(GL_BLEND)`, `glBlendFuncSeparate(770,771,770,771)`, `glDisable(GL_DEPTH_TEST)` (GLState's dirty first set; `UIManager.useUiFbo` is false), then 323 untextured quads: the panel background and border, the title, the rich text, the 4 buttons (background, border, text). Measured: the full `UIManager.update()` gives the same 326 lines as the list moves alone.
- Ported: `UIManager.render` (the reached branches), `UIElement.render`, `DrawTextureScaledColor/Col`, `DrawTextureColor/Col`, `DrawText` and `DrawTextCentre` (the UIFont overloads), `TextManager.DrawString/DrawStringCentre`, `AngelCodeFont.drawString/render` and `CharDef.draw` at scale 0, `GenericSpriteRenderState.render` (no cutaway, no wall shader), `glEnable/glDisable/glBlendFuncSeparate`, `GLState` Blend/BlendFuncSeparate/DepthTest, `TextureDraw.Create/reset`, `Color.colorToABGR` (`zombie::core::sprite_renderer`, `zombie::core::textures::texture_draw`, `exposed_ui::ui_manager_render`).
- Not covered by this oracle: textures. Headless, the original loads no image (`Texture.isReady()` is false), so `GenericSpriteRenderState.render` drops every textured draw (`spiffoJudge.png` of the panel is missing from the list) and glyphs have no `CharDef.image` (texture null, UVs 0..1). The positions, sizes, colours and order of the glyph quads are compared here; the textures are covered by the screenshot below.
- Screenshot (2026-11-25, Linux, 42.21.0 `-nosteam`, a fresh cache dir with only `width=1280 height=720 fullScreen=false language=EN uiRenderOffscreen=false` in options.ini, `-Duser.language=en`, mouse outside the panel, the Terms of Service state): `screenshots/game_tos_1280x720.png` (client area). The port: `pz-dump menudraw-ready` (the same frame after `Textures::finish_loading` and `TextManager::init_char_images`, which stand for the render thread's texture loads: 327 draws, the 326 above plus `spiffoJudge.png`; glyphs on `media/fonts/zomboidSmall_0.png` and `zomboidMedium_0.png`), rasterized by `zomboid-ctl uidraw` on black → `screenshots/port_tos_1280x720.png`. Per pixel: 386 of 921600 pixels differ, all by 1 level, all inside the spiffo image (blend rounding); `zomboid-ctl imgdiff` = 0.00. Not covered: `uiRenderOffscreen=true` (the UI FBO, on in a normal options.ini), other resolutions and font sizes, mouse-over colours, the window client (the port image comes from the CPU rasterizer, not from wgpu).
- Not ported: the wall clock (`uiRenderIntervalMS`, `UITransition.UpdateAll`: the ISButton fades of this frame give the same colours either way), `stencilLevel`, the `black.png` lookup, the fade overlays, the tooltip and the paused message (none reached), the debug outline (`Core.debug` false).

## Local human player foundations (2026-11-29)

Reference: pinned Project Zomboid 42.21.0 (build 25485521), tested against the installed GOG jar and native libraries. Decompiled Java is the implementation source; the probes invoke the original classes. No original graphical client or user save was used.

| Oracle | Original methods exercised | Measured comparison |
|---|---|---|
| `adjustedpose` | `AnimationPlayer.updateTwistBoneInternal/applyBoneReParentingInternal` and final model/skin matrices | 153 lines byte-identical; twist only, reparent only, combined, three frames each, non-aiming synthetic skeleton, 108 matrices and 36 blend weights |
| `maskedpose` | `AnimationTrack.initBoneWeights/getBoneWeight`, layered entries and counter-rotation, standard pose | 168 lines byte-identical; five tracks at three layer depths, overlapping/empty masks, previous poses, 108 matrices and 36 blend weights |
| `bonepose` | `AnimationTrack.UpdateKeyframes`, `AnimationPlayer.updateMultiTrackBoneTransformsInternal/updateModelTransformsInternal/getSkinTransforms` | 156 lines byte-identical; synthetic 4-bone skeleton, six times, one/two tracks, partial weights and missing keys |
| `humanpose` | Native Assimp import, `ProcessedAiScene`, the same standard pose methods | 955 lines byte-identical; actual Human/MaleBody, Bob_Idle/Walk/Run at 0, .25, .625 of duration; 35 bones, 945 local/model/skin matrices |
| `skinning` | `HelperFunctions.TransformVertices/ApplyBlendBone` | 20 lines byte-identical; identity, rotated/translated and nonuniform matrices, mixed, zero and negative weights |
| `playerinit` | `IsoPlayer(cell,desc,x,y,z)` in ServerHarness | 10 lines byte-identical; five seeds, both sexes, empty descriptor, position/next/last, health, direction, patience, speech colour, six RNG draws |
| `playermove` | `CharacterInputComponent.getInputMoveVector`, `IsoPlayer.UpdateInputState/updateMovementFromInput/setBeenMovingSprinting`, `IsoGameCharacter.calculateWalkSpeed/calculateIdleSpeed` | 138 lines byte-identical: 64 keyboard vectors, 16 input-state cases, 32 direction cases, 8 timer cases and 18 movement-rate cases |
| `playerendurance` | `IsoPlayer.updateEndurance`, `IsoGameCharacter.getPacingMod/getRecoveryMod/getHyperthermiaMod`, `SandboxOptions.getEnduranceRegenMultiplier` | 93 lines byte-identical: loaded tuning globals and 92 standing local-player cases; fitness 0–10, gait, fatigue, moodles, traits, nutrition thresholds, regen settings, clamps, effective run/sprint flags and separate previous movement/speed facts |
| `playerinventory` | `ItemContainer.AddItem/Remove/getCapacityWeight/getMaxWeight/getEffectiveCapacity/getFreeCapacity/hasRoomFor`, `Moodle.Update` HeavyLoad | 66 lines byte-identical: real Normal/Literature scripts, ordered object ownership, duplicate IDs, capacity/category rules, Organized/Disorganized, 18 weight threshold cases |
| `playercombat` | Actual `Base.BareHands`, `IsoPlayer.calculateCritChance`, `IsoGameCharacter.calculateHitDirection/processHitDamage`, `StaggerBackState.getMaxStaggerTime` | 129 lines byte-identical; 128 bounded standing shove profiles, not full attack or animation ordering |
| `playerneeds` | `IsoGameCharacter.updateThirst/updateStats_Awake`, actual running predicate, globals and sandbox modifiers | 95 lines byte-identical: 94 awake cases and tuning globals; traits, fed/exercise branches, day/frame multipliers, thermal modifiers, exhaustion gating and clamps |

The SHA256 files under `tests/golden/engine` are stored only after a successful byte comparison. The corresponding `oracle_hashes.rs` tests re-run the Rust side. Raw outputs and original assets remain untracked.

### Live local-player inventory (initial scope)

`characters/player_inventory.rs` connects the existing runtime item/container arena to `LocalPlayer`, not to the saved `IsoPlayer` DTO. Item identity, registry IDs, object membership, original capacity correction, carry weight and actor-specific effective capacity are preserved. Direct `AddItem` is distinct from the checked completed-transfer path; the latter applies the supported `ISInventoryTransferAction` checks, protects favorites and rejects duplicate destination identities before removing the source. The controller updates HeavyLoad at the base moodle stage and computes carry strength with `BodyDamage.UpdateStrength` and `IsoGameCharacter.getWeightMod`. No invented movement speed. The controlled descriptor has no skill XP, so its effective carry limit becomes 6 after the first update (constructor limit 8, hard inventory capacity 50). The 66-line headless Java probe matched raw Rust bits (SHA256 `8894750cd118a9ee1b25b15a093607c7cfc9cf2626d8b67e7ca21c82abd7ae58`); all eight earlier player/pose oracles and the existing `inventory` oracle rechecked unchanged. This is a primitive-level differential comparison, not a full timed transfer action oracle.

The opt-in `--diagnostic-inventory` desktop panel uses the installed bitmap font and actual runtime item list. `I` opens/closes it, left/right selects the player or external container, up/down selects an item, Tab cycles available external containers, Enter performs a supported completed transfer. The `--inventory-demo` flag explicitly creates a test crate using real game item definitions (at startup for the original UI, at first opening for diagnostic UI); `--inventory-trace` exercises the same bridge headlessly. Without that flag a fresh world has no invented loot. Saved furniture import uses the save's own WorldDictionary and raw explored container bytes, validates the current chunk version, item framing, class, and identity, and caches an exact source fingerprint. Only ordinary same-square containers containing supported Normal/Literature items are accepted; adjacent `canReachTo` logic, unexplored loot generation, ground objects, bags, equipped/attached items, food/drainables, world callbacks, timed animation/actions, item-processing lifecycle, and full player restore/write are outside this slice. Changes are session-local; the original save is never rewritten by the inventory bridge. The diagnostic panel is not an implementation of the original Lua inventory interface.

### Original Lua inventory UI (bounded desktop slice)

The default desktop inventory now executes the installed `ISInventoryPage.lua`, `ISInventoryPane.lua`, and their original shared/client dependencies in Kahlua. `InventoryUi` projects live runtime handles and script-backed item properties; original UIElement callbacks generate draw commands, and WGPU draws the installed UI textures, item icons and AngelCodeFont glyphs with hierarchy/scroll/stencil clipping. The host creates the two original inventory pages at the single-player mouse layout, not the full ISPlayerDataObject HUD. The original ISToolTipInv performs the tooltip measure/render passes over a bounded ObjectTooltip/InventoryItem.DoTooltip implementation (ordinary supported items, encumbrance, stack weight, condition and supported literature properties); unsupported tooltip metadata is explicitly reported and only that tooltip is omitted. UIManager player inventory registrations and selection come from the original pages.

`I` opens/closes this UI, mouse selects an original Lua row, and temporary host Enter (loot to player) / T (player to loot) keys request checked completed transfers of those selected runtime handles. These keys are not original timed actions. Move To Floor, drag/drop, full context-menu gameplay, automatic collapse timing, full HUD, world highlight rendering and full tooltip/Java UI parity remain incomplete. External containers and supported items retain the limits above; the floor projection is empty. The demo is explicit, not loot generation. No original scripts or saves are modified. The real-asset headless trace produced 183 commands for two panes and nine items, verified a Bandage hover tooltip, selected it by mouse and transferred the exact handle, then confirmed the updated player row. The 1280x720 offscreen GPU screenshot was visually inspected; no pixel-comparison oracle exists for the original UI. Engine tests: 129 passed, one ignored; client tests: 22 passed. The prior inventory regression trace still moves nine items and returns HeavyLoad to zero; `playerinventory` (66 lines) and `inventory` (12,918 lines) match their Java golden hashes. The four Lua startup probes (`luaload`, `luaclient`, `luaboot`, `luagame`) do not match the stored Java goldens on this installation, but each is byte-identical to the retained pre-UI Rust executable from 17:05 with the same inputs. This is an existing discrepancy, not evidence of a new UI regression; its cause remains unknown and no golden was changed.

Follow-up desktop inventory fixes: resident container handles remain projected after leaving reach; only the current accessible subset is exposed for selection and transfers. The original UI VM, scripts, initial draw commands and referenced textures/font pages are preloaded at startup; previously unseen textures can still require synchronous loading. Movement keys remain available with the original inventory open; the UI refreshes on resolved-square changes and streamed scene updates. `timSort` uses original delegate/comparator semantics and stable natural-run merging (not exact JDK comparator traces for large inputs). The sound binding uses original DummySoundManager semantics; there is no audio playback. Original Take All now runs the original Lua queue/filter/constructor/validation/batching/completion code with a bounded native timed action driver at the simulation tick, original trait/moodle/pain/thermal duration inputs and checked real item transfers at completion. Moving cancels the action. Only ordinary same-square loot to player is supported; animation, audio emitters, metabolism, full timed action parity and a Java timing oracle remain outstanding. The headless trace checks reopen/resize, cancellation without ownership changes and successful restart/completion (414 ticks for eight remaining fixture items). Interactive responsiveness and keyboard feel still require desktop verification.

Context-menu follow-up: scoped `IsoCell.setDrag(nil, 0)` emits the original `SetDragItem` event; the isolated session initializes the empty ISEntityUI layout state (no personal cache IO). `Core.isDisplayCursor/setDisplayCursor` preserve the mutable original flag and forward it to the desktop cursor. Failed right-click construction closes the partial original menu using `hideAndChildren`, preserving the inventory. Actual Bandage right-click trace now advances past SetDragItem to the explicitly unsupported `InventoryItem.getClothingItemExtraOption`; subsequent draw, mouse selection, transfer, reopen/resize and timed Take All/cancellation pass. Full context menu remains unported; successful menu prerender/cursor roundtrip and interactive desktop validation remain UNKNOWN. No original Lua scripts changed.

Scoped context-menu milestone: the installed 42.21 inventory context source is audited as a whole, with real script item fields (including `getClothingItemExtraOption`), body-part/trait/player/ordinary-container projections and generic UI timestamp/root ordering/mouse dispatch. `inventory_context.rs` compiles the two original menu functions into the session with exact-anchor capability guards for unavailable feature groups; this is an explicitly adapted in-memory execution, not fully unchanged Lua parity. Installed Lua files are untouched. Recipe/build/research/repair/other unsupported feature groups are omitted instead of returning fabricated query results; unsupported callbacks on constructed options are removed and visibly marked unavailable, including reading (per-player square light unavailable), equip, medical, drop and favorite. Only original Grab/one/half/all within the ordinary same-square timed-transfer scope are enabled. The real mouse trace opens, renders and dismisses context menus for Base.NailsBox, Base.Bandage, Base.BandageDirty and Base.BookAiming1 in both panes (eight cases), clicks original Grab for Bandage and verifies exact ownership after timed completion; Take All, cancellation, resize and resident identity regression pass. Grab one/half/all variants not individually exercised; no original Java UI/timing oracle or interactive GPU/menu comparison.

The standard visual slice in `animation/pose.rs` samples per-bone position/rotation/scale and blends the supported root tracks, preserves Java's first-frame normalization, deferred translation cancellation, quaternion tolerance, local * parent hierarchy and offset * model skin palette. The root-layer blend does not accumulate sampled scale directly, matching the Java path. `model/software_skinning.rs` transforms interleaved mesh positions/normals without normalizing weights or normals, preserving the source UV/weight/index bytes. CPU skinning is not proof of GPU shader or rendered-image parity.

`AnimationClips::load_with_keyframes` retains the imported animation mesh and shared skeleton, provides strict full-clip lookup, and reuses the lazy clip cache. `AnimationPlayer::update_standard_pose_from_clips` is an explicit stage after the existing track update; it retains valid pose history, resets on a changed skeleton identity, and exposes skin palettes. The caller must supply tracks from the corresponding clip library. Layered bone masks and counter-rotation are now measured in maskedpose. The player has an opt-in twist and reparent stage following the original bindings, measured by adjustedpose on a non-aiming synthetic skeleton. Full real-asset animation timeline and rendered-image parity remain UNKNOWN. Blend curves, ragdoll, grappling, parent/shared poses, and history-dependent exact-boundary keyframe caching remain outside the supported slice.

`characters/player_runtime.rs` adds a live `LocalPlayer` distinct from the saved `IsoPlayer` DTO. It owns body/stats/moodles/nutrition/fitness, traits/XP, inventory and action context; its ordered constructor accepts explicit bare-hands, visual and OnCreate callbacks. The identity-only BareHands helper models the RNG draws of a plain script, not a live HandWeapon. The constructor probe controls those callbacks, excludes descriptor creation RNG, and does not compare registry IDs, full inventory, actual visual selection, Lua side effects, world registration or client-only initialization.

Movement input, direction, locomotion flags/timers, injury/thermal/equipment speed math and deferred-motion consumption are separate stages. Resolved external equipment/world facts are caller inputs, not a complete equipment/world query implementation. The stage does not move coordinates at a constant speed; actual displacement is consumed from AnimationPlayer and must be passed to the collision mover. The new PlayerController connects the original actiongroup/AnimSets for idle, movement, run, sprint and turning substates. The supported desktop path consumes prior deferred motion, samples input before collision, resolves with persistent MovingObject state, and evaluates postupdate animation. Full body ticks, timed actions, foot injury RNG, equipment, combat, and world object membership remain outside this slice. Unsupported gameplay paths are explicit errors.

The movement probe runs isolated original methods after booting a headless player, with the server flag cleared for the measured input methods. Moving strafe with a model, real gamepad axes, full tick ordering, collision/root displacement, and foot-damage RNG are outside this oracle. The desktop release build and 180-tick headless trace at (8303.5,11689.5,0) in cell 32_45 completed, including wall collision and a direction change. A 1280x720 WGPU offscreen render at the same spawn showed the textured Human model inside the house; this is a visual smoke test, not an original-image diff. The desktop now defaults to the experimental original Human model; --legacy-player retains the fixed-speed marker for older diagnostics, and the web marker is unchanged. The WGPU pass uses original mesh/texture and CPU skinning, original isometric projection math and a shared Depth32Float attachment for ordinary static tiles and the Human model. The desktop character path separates floor and non-floor instances per z using IsoGridSquare.renderFloorInternal (solidfloor or RL_FLOOR, with overlays/attachments following their owner), preserving the floor-first ordering of IsoCell.performRenderTiles. This fixes ground sprites covering the lower body at fractional tile positions; confirmed by paired screenshots at (8306.85,11686.85,0). The original floor-first fix did not cover rugs and furniture. The new world_depth/tile_depth renderer reads installed DEPTH_*.png maps and tileDepthTextureAssignments.txt, preserves trimmed sprite coordinates and original presets, interpolates fragment depth with the IsoDepthHelper formula, and applies the projected-origin depth correction and bias from ModelSlotRenderData. PlayerCamera.calculateFixForJigglyModels aligns the sprite and model projections (tile camera fixed, equivalent common offset removed from the model). Real-asset GPU captures on the rug and at the previous exterior reproduction show both feet visible. 20 client tests, depth-classification test and real streaming/full-rebuild equivalence passed. This is a direct-render slice, not an exact FBO renderer: translucent depth masks, seam fixes, special attached/parent depth textures, depth-adjusted render-square overrides, water, and precise JOML clamp values are not fully ported or oracle-verified. The legacy screenshot path retains its old order. No clothing composition, full original lighting/occlusion or save writing is claimed. See `docs/PLAYER_ROADMAP.md`.

### Live standing-player endurance

`characters/player_endurance.rs` ports the original standing, nonvehicle single-player method. The actual Java probe ran headlessly with the server flag cleared, and its 93 lines matched the Rust dump with raw float/double bits (SHA256 `0df84a1a7ac8bb1a5e813833973638567d83bc7a478ff35af6abf090718bc1b9`). The controller loads the tuning values by evaluating the installed `defines.lua` and reads EndRegen from the original Apocalypse preset. It calls the endurance stage at IsoPlayer.updateInternal2:2473 after input but before assigning currentSpeed/isPlayerMoving, then refreshes the existing endurance moodle at the base-update stage (IsoGameCharacter:8952) and records lastEndurance (10205). The movement-only oracle remains isolated from this new stage. All eight player/pose oracles (1693 lines total) match; 123 engine unit tests passed. The real Human asset locomotion regression passed after extending it to 780 ticks, including sprint-to-run at endurance moodle 2, run-to-walk at moodle 3, and standing recovery to moodle 2. This is a Rust integration test with real assets, not a complete Java timeline comparison.

UNKNOWN / not integrated: the full stats, nutrition, fitness, thermal and equipment lifecycle that supplies the other moodles and modifiers; restored save sandbox options; unlimited-endurance cheats; actual sitting/resting, vehicle, corpse-dragging, and multiplayer gameplay. The controlled desktop character still has its existing empty inventory, traits and XP assumptions. Only the endurance moodle is refreshed by this stage; the remaining body simulation must be connected separately.

Desktop verification: 20 client tests and a 180-tick headless trace passed on cell 32_45 at (8303.5,11689.5,0). Endurance was 1.000000 after idle/walk, 0.997468 after running, 0.975317 after sprint, then 0.976594 after turning/walking and idle recovery. The existing `body` oracle was also checked on this installation: 738 lines, actual SHA256 `220ba2487eaed6b212d005a0d5f9a3103a27985741cc175674d5f532e11ce1c5` versus existing golden `27d343f337fec9f095de856ba4a03cb54af3825644666e5949ec2306201454e7`. Restoring the exact original complete Moodle.Update method (retaining a separate endurance-only entry) produced the same 738 lines byte-for-byte, so this discrepancy is not caused by the new moodle update path. The cause remains UNKNOWN; the old golden is unchanged.

## Oracle restored on 2026-11-25 (measured)

On 2026-11-25 Steam moved the install to build 26486631 and the macOS client `Project Zomboid.app` (the `$PZ_NATIVES` dylibs)
disappeared until Steam re-downloaded it; for that stretch no `sh tools/oracle.sh <case>` could run. The port stays pinned to build
25485521 (42.21.0): `projectzomboid.jar` next to the repo still has the sha256 of `reference.lock.json`, and with the re-downloaded
natives `sh tools/engine_check.sh` passed on all 91 oracle cases (including the FMOD banks, which run the native FMOD) and 88 oracle
hash tests. UNKNOWN: whether the natives of build 26486631 differ from those of 25485521 in a way these cases do not reach (the
native pathfinder `libPZPathFind`, assimp, `libjavafmod` behaviour on other inputs): the cases above are the evidence.

Environment effects seen after the E67 stage 6 merge (measured on 2026-11-26 and 2026-12-01):
- `pathsearch` failed once with 1 of 914 lines: Java printed `done=0` where the port and the golden hash say `done=1`. The probe waits at most 60 s for the Java path thread (`PathProbe.java`); the run alone afterwards was identical (914 lines).
- `mods` counts every file under `media` (`MAP size`). Finder had created `media/.DS_Store` and `media/textures/.DS_Store`, which changed both outputs alike; both sides now leave `.DS_Store` out of the two counts, and the golden hash is the earlier one.
- The Steam folder `common/ProjectZomboid` was missing on 2026-11-30 and present again on 2026-12-01 (cause UNKNOWN).

## FMOD sound banks by direct port/reverse engineering (2026-11-17)
FMOD ships as a closed binary (`libfmodstudio` 2.03.09, reached through `fmod.javafmodJNI`) and the repository holds no source or format documentation, so there is nothing to port line by line: the bank format in `crates/zomboid-engine/src/native/fmod/` (`riff.rs`, `bank.rs`, `strings.rs`, `events.rs`, `fsb.rs`, `studio.rs`) and the `FMODManager.init` tables in `src/fmod/fmod/fmod_manager.rs` are reverse engineered from `media/sound/banks/Desktop/{ZomboidSound.strings,ZomboidMusic,ZomboidSound,ZomboidSoundMP}.bank` (and `radio.bank`, which `init()` does not load) and every claim is an oracle diff against the game's OWN `FMODManager.init()` running headless with the game's natives (`PZ_NATIVES`, the Steam macOS `Contents/Java`), `FmodBanksProbe` (`tests/original_probe`) against `pz-dump fmod*`. The banks (1.3 GB) are read with ranged reads; the sample data is never loaded.
`sh tools/oracle.sh fmodbanks` -> `OK 209 lines identical`; `fmodstrings` -> `OK 11768`; `fmodevents` -> `OK 18542`; `fmodsamples` -> `OK 37366` (goldens `tests/golden/engine/fmod*.sha256`, tests `oracle_hashes.rs::fmod{banks,strings,events,samples}_matches_original`).

| Chunk or list | What it holds | Compared or UNKNOWN |
|---|---|---|
| RIFF `FEV ` container, `FMT `, `BNKI`, the lists of `LIST PROJ`, its tail chunks (`SNDH`, `STDT`, `STBL`, `HASH`, `DEL `, `MUTE`, `REFI`, `PLAT`), `SND ` | the file framing; `BNKI` is the bank GUID, 8 zero bytes and the event count the API reports | compared (`fmodbanks`): sizes, child counts and `LCNT` of every list in all five files, the GUIDs, the `SND ` offset and size, and the Studio bank list with `FMOD_Studio_Bank_GetEventCount`/`GetVCACount` (3215, 272, 7, 0 events; `BNKI`'s event count equals the API's). The second `BNKI` u32 (7 in every bank) and the two `FMT ` words are UNKNOWN |
| `STDT` of `ZomboidSound.strings.bank` | the string table: a trie (24-bit node links, case-preserving labels, case-insensitive lookup) from every path to its GUID and back, 3 tables for the lookups | compared (`fmodstrings`): the 3494 event paths and GUIDs (3490 distinct paths) per bank in API order, the 17 VCA paths, `FMODManager.getEventPathList` (sorted with `compareToIgnoreCase`), the 117 parameter names, and `FMOD_Studio_System_GetBus`/`GetVCA` over 4644 candidate paths (every string, its lower and upper case, one character more and less, paths that name nothing) |
| `EVTS` (`EVTB`) | per event: GUID, timeline GUID, bus GUIDs, parameter link GUIDs and parameter ids | the event list is the `EVNT` entries that have a path in the string table (the other 841, 107 and 71 entries are event instruments that no API call lists); the flag in `EVTB` that tells the two apart is not decoded: UNKNOWN, the rule "has a path" is what is compared (`BNKI` agrees in all banks). The numeric head fields (13 bytes at 80) and the 20 bytes after the link vector are UNKNOWN |
| `TLNS` (`TLNB`, `LIST TRNS`/`TRAN`: `TRNB`, `TRTL`) | per event the timeline: five arrays (module instances, a second module array, sustain points, markers and regions, tempo markers) and the transitions | compared (`fmodevents`): `HasSustainPoint` (sustain array not empty) and `GetLength` of all 3494 events: the longest end of module instances (start+length), sustain positions, markers (position plus the length of an unnamed region) and, for a marker that is the destination of a transition with a transition timeline, position plus that timeline's length in samples; samples are 48 kHz, milliseconds rounded down. Found by loading patched copies of `ZomboidMusic.bank` in the game's natives (the length followed a marker's position, +1000 ms for exactly the transition destination; tempo markers and transition fields changed nothing). The tempo array and the other fields are UNKNOWN |
| `PMLS` (`PMLB`), `PRMS` (`PRMB`) | the link from an event to a parameter (its GUID) and the parameter record (GUID, two kind words, name, range) | compared (`fmodevents`): the parameter list of every event in API order with name and flags, the 43 global parameters of `GetParameterDescriptionList` (all banks, once by GUID, in GUID order), `FMODManager.parameterDescriptionMap` (117 entries, `globalIndex` = insertion order: globals first, then in the order of the events of the banks). Flags: bit 0 of the first kind word is global (4), bit 3 discrete (8), bit 5 labeled (16), bit 4 built-in (readonly+automatic, 3); a global parameter inside an event reads as readonly too (4 -> 5). Measured on the 10 kind pairs the banks hold |
| parameter id (`FMOD_STUDIO_PARAMETER_ID`, 8 bytes) | stored per event in `EVTB` | compared for the 113 parameters that an event uses (read from the record). The 4 global parameters no event uses (`MusicToggleMute`, `WorldEvents`, `SnowIntensity`, `_RainSurfaceHardness`) have no id in any bank (0 occurrences of the 8 bytes in the three files): it is a hash of something; CRC-32 (zlib, C, JAM, bzip2, MPEG-2), Murmur2/3 (32-bit with seeds, 64A, x64-128), xxHash32/64, FNV-1/1a 32 and 64, djb2, sdbm, one-at-a-time, SuperFastHash, lookup3, Adler-32, MD5/SHA-1/SHA-256/SHA-512/BLAKE2 prefixes were tried over the name, lower and upper case, `parameter:/Name` and the GUID in several forms and none gives the id of `CameraZoom`. UNKNOWN; the probe and `pz-dump` print `UNKNOWN` for those 4 |
| `VCAS`, `IBSS`/`GBSS`/`MBSS`/`RBSS` buses | VCA and bus records | the VCA GUIDs and paths are compared; bus and VCA lookups are by the path prefix. The records' contents (volumes, effects, routing), `BEFX`/`PEFX`/`SEFX`/`SCFX`/`SSFX`, `CTRS`, `CRVS`, `MPGS`, `MUIS`, `SPIS`, `PRIS`, `EVIS`, `WAIS`, `EFIS`, `CMDS`, `SLNS`, `LWVS`, `WAVS`, `SNAS`, `MODS`, `SNDH`, `STBL`, `HASH`: counted and sized by `fmodbanks`, content not decoded (UNKNOWN meaning) |
| `SND ` = FSB5 | zero padding, then an FSB5 file: 60-byte header (version 1, sample count, sample header size, name table size, data size, codec 15 = Vorbis), one 8-byte header per stream with chunks, the name table, the sample data | compared (`fmodsamples`): header numbers and names are the probe's own read (FMOD core has no call that returns names), and per stream (318 + 15102 + 3107 + 152) FMOD core opening the same head reports the stream count, frequency, channels (2 bits: 1, 2, 6; chunk 14 gives 4), PCM length, ms length (rounded down), and format (FSB type 20, decoded PCM float, 32 bits). Vorbis decoding is NOT ported: FMOD looks the setup header up by the CRC-32 in each stream's chunk 11 (3 distinct values in all banks) inside its library; chunk 13 (a float) and the loop chunk are UNKNOWN. Codecs other than 15, frequency chunks and channel code 3 are not in the banks: the port returns `Err` for them |

Measured, and different from what a first reading of the files gives:
- The Studio API counts only the `EVNT` entries with a path (see the table); `FMOD_Studio_Bank_GetEventList` order is the GUID-sorted order of the bank, and a later bank's event with the same lower-cased path replaces an earlier one in `eventDescriptionMap` while `eventPathList` keeps both (4 paths occur in two banks).
- `FMODManager.initGlobalParameters` runs before the events: `globalIndex` 0-42 are the globals in GUID order, the event-local parameters follow in the order the first event of the first bank mentions them.
- `FMOD_System_CreateSound` of the native shim prints the new sound's address with C `printf` on stdout; the probe points descriptor 1 at `/dev/null` around that call.

NOT ported / UNKNOWN: audio playback itself (`FMOD_System_Init` output, event instances, DSP graph, the 3D engine), Vorbis decoding (setup headers inside the library), the bank GUID hashes (`HASH`), the events' numeric head fields, the buses' and effects' contents, the parameter id hash, `radio.bank` as a loaded bank (only its FSB5 and container are compared).

## Sound: menu music and the player's footsteps through the game's own FMOD Studio (2026-12-13)
Playback is not reimplemented: the desktop client (`crates/zomboid-client/src/sound.rs`, cargo feature `fmod`, Windows)
drives the game's own `fmod.dll`/`fmodstudio.dll` (FMOD 2.03.09) and banks (`media/sound/banks/Desktop`) through the
`libfmod` crate, the NPC-Studio fork at rev 0060e9aa51 generated for FMOD 2.03.09 (safe API: no `unsafe` in this
repository). Its import libraries are made at build time from a list of API
names (`crates/zomboid-client/fmod_exports.txt`, `lib.exe /def`) and both DLLs are delay-loaded, so nothing of the game is
linked or committed and a machine without them starts. The logic that decides what plays is ported from the Java:
- `zombie/audio/footstep.rs`: ParameterFootstepMaterial / ParameterFootstepMaterial2 (`getMaterial`), the movement type
  and speed of `IsoPlayer.DoFootstepSound(String)`, ParameterShoeType.getShoeType, the two footstep slots of
  `CharacterSoundEmitter.playFootsteps`. `sh tools/oracle.sh footstep` -> `OK   footstep: 586 lines identical`
  (FootstepProbe on the booted server: all 560 sprites with FootstepMaterial, a stairs tile type or the trash/leaves
  tilesets, each alone on a square, then 25 crafted squares: last material object wins, stairs -> Metal by property and
  Wood by fallback, an object without sprite, broken glass as a special object, trash before leaves, puddles -1, 0.1,
  0.10001, 0.5, 0.50001, 1 (the square's puddle cache primed), the Upstairs test with one listener and a second player at
  z below/level/above, two listeners, a null player slot). Golden `tests/golden/engine/footstep.windows.sha256`, test
  `oracle_hashes.rs::footstep_matches_original`. The playFootsteps slot swap has a unit test (expected values by hand).
- `zombie/audio/sound_manager.rs`: the bank list and `FMOD_System_Init(1024, 0, 131840)` arguments of FMODManager.init;
  the settings VCA volumes GameWindow.init sets from options.ini (`vca:/Settings_Sfx` = soundVolume/10,
  `Settings_Music` = musicVolume/10, `Settings_Ambience` = 1.0 as setAmbientVolume forces, `Settings_VehicleEngines`);
  the global music parameters updateMusic feeds (MusicState from setMusicState, MusicLibrary and MusicActionStyle from
  the options, MusicToggleMute from allowMusic). 42.21 has no master volume option (Core has sound, music, ambient,
  vehicleEngine). GameSound scripts: `MusicCombined` -> clip event `Music/Main`, `HumanFootstepsCombined` -> clip event
  `Character/Foley/Footsteps`, both volume 1 (the `sounds` oracle already compares the registry).
- The client: the menu session's SoundManager (MusicState) drives the music each frame; each footstep event of the live
  player starts `HumanFootstepsCombined` at the player's position (FMOD gets z * 3, as FMODSoundEmitter) with
  FootstepMaterial, FootstepMaterial2, CharacterMovementSpeed and ShoeType of the square it steps on; the listener follows
  the player with SoundListener.tick's orientation. `--mute` runs FMOD without an output (since 2026-12-23; it played nothing before); `--sound-log <file>` logs every VCA volume,
  global parameter change and started event; `--sound-wav <file>` sets FMOD's WAV writer output.
Measured (`screenshots/sound/`, not committed; the client built with `--features fmod`, a save copy, `--hold-keys S`
from (8031.5, 11561.5)):
- Menu (`--menu --shot --frames 600 --sound-wav menu_fmod.wav --sound-log menu_fmod.log`): the nine music globals
  (MusicState 0 = MainMenu, MusicLibrary 0 = Official for musicLibrary=1), `Music/Main` started once at the session's
  first frame (4.8 s); FMOD's WAV writer (48 kHz stereo 16 bit) is silent until then and carries the music after it
  (peaks 984 at 5 s up to 14642 at 14 s), the file finalized by Studio release at exit (16.7 s).
- Walk (`walk_yard_fmod.wav/.log`): 240 footsteps, 6 START + 234 RESTART (with the original's two slots, a playing
  instance is restarted with the step's position and parameters), FootstepMaterial Grass (3) and Gravel (4) as the path
  crosses the yard, CharacterMovementSpeed 0 (the saved player is crouched: SneakWalk), ShoeType 0; the kitchen without
  `--player` gives Concrete (2). Run with a scratch `--cachedir` whose options.ini has musicVolume=0
  (`walk_yard_fmod_nomusic.*`): `vca:/Settings_Music` 0, the WAV is silent before the first and after the last footstep
  and holds sound right after the steps (peaks 659-3308); the first steps after the load are silent (the event's sample
  data is still loading: FMOD loads it asynchronously; whether the original loses them too is UNKNOWN).
- Without FMOD (DLLs missing, no `fmod` feature, or the output device failing: `FMOD_Studio_System_Initialize` code 51
  measured with a locked WAV file) the client logs `sound: FMOD not available (...)` once and runs silent, the log still
  written; `--mute` runs FMOD without an output (since 2026-12-23; it played nothing before). The published `libfmod` 2.222.6 (FMOD 2.02.22) fails against the game's DLLs with
  FMOD_ERR_HEADER_MISMATCH (code 20), hence the fork.
- Exit: FMOD Studio is released explicitly before `main` returns (`sound::shutdown`); released from the thread-local's
  destructor (inside ExitProcess, under the loader lock) the process hung and could not be killed (measured).
UNKNOWN: an A/B against the original game's own audio output (not recorded: it needs the original game launched);
what the native `fmodintegration64` shim does around Studio initialize and `EventInstance3D` (orientation). The
`--hold-keys` walks are not reproducible step for step (frame timing, and a focused window also takes the real
keyboard: one run went north sprinting). PLACEHOLDER: snow (gridSquareIsSnow) and puddles are not computed in the
client (false / 0), the shoe type is Shoes for any worn shoes, the in-game music parameters (intensity, threat, zombies,
wake state) are 0, the in-game music state comes from the session (or "InGame" without the menu). Side finding, not changed here: the player controller
(`player_controller.rs` footstep) uses IsoGameCharacter.DoFootstepSound's volume table, but IsoPlayer overrides
`DoFootstepSound(String)` (walk 0.5, run 0.75, sprint 1.0, sneak 0.25, strafe 0.5): it only feeds the world noise radius.

## Player body and needs by direct port (2026-11-17)
`sh tools/oracle.sh body` -> `OK   body: 738 lines identical` (golden hash `tests/golden/engine/body.<os>.sha256`, test `oracle_hashes.rs::body_matches_original`; `BodyProbe` in the booted dedicated server against `pz-dump body`). The ORIGINAL runs on a headless `IsoPlayer` (no client, no animation, no inventory contents): `Nutrition.update`, `IsoGameCharacter.calculateStats`, `Moodles.Update` and `BodyDamage.Update` are ticked N times per scenario (`tests/body_cases.txt`, spec `seed:ticks:run:every:show[:options]`), and the probe prints every stat, the nutrition state, the moodle levels (with the thermoregulation chevrons), the trait list, the draw count of `RandStandard`, the thermoregulator and its 17 nodes, every body part (pain and 40 fields) and the body state, floats as the hex of their raw bits. Scenario options set the world (`mpd`, `mult`, `tod`, `nights`, `sb.<SandboxOption>`, the climate floats `temp wind daylight night rain humidity`), the player (`stat.<Id>`, nutrition, traits, perks, `moving running sprint sneak asleep sit bed delay sleep`, `zombies`, the square: `room`, `sqfield`) and inject any Java field of a part, the body, the character, the thermoregulator or a node by name (`bp.<i>.<field>`, `bd.`, `ch.`, `th.`, `node.<i>.`; no setter runs, so no random draw is spent).

| Part of the original | Ported in | Compared or blocker |
|---|---|---|
| `Nutrition.update` (calories, macros, weight, weight traits), `Metabolics`, `Stats`/`CharacterStat` operations | `characters/body_damage/nutrition.rs`, `characters/stats.rs` | compared: resting, walking, running, sprinting, sneaking, asleep, with weight and macro starts; the stages 1-3 scenarios (350 lines before the body update) |
| `Moodles`, `Moodle`, `MoodleStat`, `MoodleType` (levels, chevrons, the hypo/hyperthermia colour) | `characters/moodles/` | compared on every tick of the scenarios (the level of every moodle type) |
| `IsoGameCharacter.calculateStats` chain: endurance, thirst, stress, awake and sleeping stats, morale, fitness, `Temperature`/air temperature for a square (`ClimateManager.getAirTemperatureForCharacter`, wind chill), `ZomboidGlobals` from `defines.lua` | `body_damage/body_sim.rs`, `iso/weather/`, `zomboid_globals.rs` | compared |
| `BodyDamage.Update` (health, pain, infection, bleeding, moodle damage, boredom, discomfort, strength, illness, panic, temperature state, `UpdateWetness`, `UpdateCold`), `BodyPart.DamageUpdate`/`getPain`/`getAdditionalPain`, `calculateOverallBodyHealth`, mortality draws of the infection | `body_damage/body_update.rs`, `body_part.rs` | compared: scratch, bite (modes 1, 3, 4, 7 of the mortality sandbox), laceration, deep wound unbandaged / bandaged / stitched, alcohol, garlic, plantain, fracture with a splint, burn, infected wounds, fake infection, a cold, hunger, thirst, poison, food sickness, intoxication, panic with zombies in view, smoker, sleep on the floor |
| `Thermoregulator` (`update`, set point, core rate of change, metabolic rate, nodes heat deltas, insulation of a node, body multipliers, thermal damage up to death by cold) | `body_damage/thermoregulator.rs` | compared at 17 nodes: rest, cold, very cold, hypothermia and cold death, hot, hyperthermia, sleep, walking, running, sprinting, sneaking, the strength perk, rain outdoors and indoors, wet cold |
| `ClothingWetness.updateWetness` of a character wearing nothing | `body_update.rs` (`clothing_wetness_update`) | compared (perspiration and outer wetness of the body parts) |
| `BodyPart` storage, `BodyPartType`, `Fitness`, `Metabolics` | `body_part.rs`, `body_part_type.rs`, `fitness.rs`, `metabolics.rs` | the part fields and the metabolic targets are compared through the scenarios; `BodyPartContacts`/`BodyPartLast` are not ported (clothing and combat only), the fitness exercise actions are not exercised |
| `BodyDamage.splatBloodFloor` | `body_update.rs` | the random draws only (`isDead && Next(10)`, `Next(14)`, `Next(50)`); the chunk blood-splat list is not modelled, the body does not read it |

Measured, and different from what a reading of the decompiled text gives:
- `decompiled/` `Thermoregulator.getSimulationMultiplier` drops the `GameTime.getMultiplier()` factor. The bytecode (`javap -p -c`) multiplies `multiplier * constant * simulationMultiplier`; the port follows the bytecode (the first healthy-player scenario diverged at tick 1 until then).
- The booted dedicated server has the sandbox `Nutrition` true, `MuscleStrainFactor` 0.7 and `WoundInfectionFactor` 1.0, not the table defaults; `pz-dump body` applies them before the scenario's own `sb.*` and prints a `SANDBOX` line from both sides so such a difference is visible. `GameServer.server` is true, so `AdjustForFramerate(chance)` is `(int)(chance * 0.33333334F)`; `updateBandages` does nothing on the server; no Lua handler of `OnPlayerGetDamage` exists in the shared or server Lua.
- `IsoPlayer.getHoursSurvived()` is the player's own `hoursSurvived` field (0 headless), not the world age. `IsoGameCharacter.isDead()` reads `health <= 0 || bodyDamage.getHealth() <= 0` live, so a dead player's moodles reset to level 0 (`sync_dead`). `getWeightMod` of perk level 0 is 0.8, so the headless `maxWeight` is `(int)(8 * 0.8) = 6` minus reducers, times `maxWeightDelta`. The `GameTime` multiplier of `mult=1` is 0.8; the probe clock starts at 9.0, night 0.

NOT ported / UNKNOWN (each returns `Err(not ported ...)` in the port when a scenario would reach it, never a guessed value):
- Worn clothing: `Thermoregulator.updateClothing` and `ThermalNode.calculateInsulation` read `ItemVisuals`, `Clothing.getInsulation/getWindresistance/getWaterResistance/getCurrentCondition/getWetness`, `BloodClothingType.getCoveredParts` and `ItemVisual.getHole`; `ClothingWetness` layers the worn items per body part and calls `Clothing.updateWetness` (world age, `getWetDryState`); `updateDiscomfortModifiers`, `getCorpseSicknessDefense`, `hasDirtyClothing`/`hasBloodyClothing` of `BodyPart.DamageUpdate` read the worn list. The port has no worn-items container, no `ItemVisual`/`BloodClothingType` model and `inventory/types/clothing.rs` is a save struct; the node's `ClothingLayer` list is only a place for them. The scenarios of "cold/hot weather with different clothing" therefore run naked (the `ch.has_worn_clothing` flag returns `not ported`). The decompiled sources and the script values (for example `Jacket_Padded` insulation 0.95, wind resistance 0.95, water resistance 0.6, blood location `Jumper;FullHelmet;Neck`) are available, so this is the next step, not a native blocker.
- `TriggerSneezeCough` (a world sound with an `IsoGameCharacter` emitter), god mode, burning to death, vehicles (`UpdateWetness` in a car), tents and beds as objects (the bed type is a probe flag), the weight-carried damage of `BodyDamage.Update` (inventory weight; `capw` is read from the headless inventory), corpse sickness (`CorpseCount` chunk data; the probe reports 0), `Hemophobic` (`getTotalBlood`), the Lua events of the body, blood on clothing and floors (`addBlood`, visuals), eating (`JustAteFood` reads `Food` items; only the `Nutrition` side is compared), the attacking metabolic target (`WeaponType`), `Thermoregulator_tryouts.java` (not ported by decision).

## Inventory items and containers by direct port (2026-11-18)
`sh tools/oracle.sh inventory` prints `OK` (golden hash `tests/golden/engine/inventory.<os>.sha256`, test `inventory_matches_original` in `crates/zomboid-engine/tests/oracle_hashes.rs`). `tests/original_probe/InventoryProbe.java` runs the ORIGINAL `InventoryItemFactory`, `InventoryItem`, `ItemContainer`, `Food` and `DrainableComboItem` inside the booted server (`ServerHarness`), with `GameServer.server` cleared while it runs: the items' `update()` reads the game clock in single-player (`calculateTimeMultiplier`), a server reads `System.currentTimeMillis()`, which no port can reproduce. `pz-dump inventory` prints the same lines from `crates/zomboid-engine/src/zombie/inventory/runtime/` (`item.rs` the items, `world.rs` the arenas and what an operation reads from the rest of the game, `container.rs` `ItemContainer`, `food.rs` `Food`), an arena `World` of items and containers addressed by index. Floats print as raw bits and `Float.toString`; the generator is `java.util.Random(seed)` with `RandAbstract.id` counted, so every random draw of an operation is compared too.

| What | Class and method | Result |
|---|---|---|
| every item script made as an object (`create`, stage 1) | `InventoryItemFactory.CreateItem`, `Item.InstanceItem` (class constructor, class branch setters, common setters, `synchWithVisual` with its draw of the model index, the factory's `id = Rand.Next(2146250223) + 1233423`, a drainable's full `setCurrentUses`) | 2031 of 5092 scripts (921 `ComboItem`, 146 `DrainableComboItem`, 701 `Food`, 263 `Literature`): class, category, `getActualWeight`/`getWeight`/`getUnequippedWeight`/`getEquippedWeight` (the equipped multiplier is the real `defines.lua` value), condition, count and tags identical |
| container operations (stage 2) | `ItemContainer`: `AddItem(String)` (obsolete and unknown scripts give null, a food takes the container temperature), `AddItem(InventoryItem)` (an id already held gives the held item; the old container's `Remove`; a food's `OnAddedToContainer` ages it), `Remove(item)`, `Remove(String)`, `RemoveAll`, `RemoveOneOf`, `contains`/`containsTypeRecurse`/`findItem` (`ignoreBroken`, `/` alternatives, `Type:Food`), `getCountType`, `getAllType`, `getAllTag`, `getAllCategory`, `getCountTag`, `getFirstType/Category/Tag`, `getSomeType`, `getBestCondition` (the first of equals, null at condition 0), `getNumberOfItem`, `containsWithModule`, `FindAndReturnStack`, `hasRoomFor`, `isItemAllowed` (`OnlyAcceptCategory`), `getCapacityWeight`/`getContentsWeight`/`getMaxWeight`/`getCapacity` (capped at 100)/`getFreeCapacity`/`isFull`/`getAvailableWeightCapacity`, `getTemperature` (custom, the fridge shut-off warming) | identical in 7 scenarios (items of many scripts, capacity, `OnlyAcceptCategory`, removal, best condition, drainable weights) |
| `Food` state as it reports it | `getHungerChange`, `getThirstChange`, `getUnhappyChange`, `getBoredomChange`, `getStressChange`, `getEnduranceChange`, `getFoodSicknessChange`, `isRotten`, `isFresh` by age, cooked, burnt, frozen; `getCurrentUses`/`getMaxUses`/`setCurrentUses`/`consumeHunger`/`multiplyFoodValues`; `setCooked`, `setBurnt`, `setFreezingTime`; `DrainableComboItem.setCurrentUsesFloat`/`updateWeight` | identical |
| `Food.updateAge`, `updateFreezing` | the clock, `getFoodRotSpeed`, `getFridgeFactor`, `ElecShutModifier`, the heat's lerp to the container temperature, thawing in 1.5 h (/6 above 1.0), frozen items do not age | identical over 6 scenarios (default clock, fridge, freezer, hot container, fridge with the power shut off, rot speed 1, fridge factor 5, thawing) |
| time and use (stage 3) | `Food.update` (`calculateTimeMultiplier`, `ALREADY_COOKED`, `updateTemperature`, cooking by the minute with the container's temperature, tainted clean-up, `replaceOnCooked`, `setCooked`, `removeUnhappinessWhenCooked`, the rice/pasta restart, `removeNegativeEffectOnCooked`, `BadInMicrowave`, `burnt`, the tainted branch), `Food.updateRotting` (`replaceOnRotten` through `CreateItem(type, food)`, `DaysForRottenFoodRemoval`, `destroyThisItem`), `DrainableComboItem.update` (heat, cooking, `ticksPerEquipUse` uses, removal and `replaceOnDeplete`, `updateTowelWetness`) and `Use`, `InventoryItem.update` (wet cooldown -> `itemWhenDry`, `itemHeat`), `InventoryItem.Use`, `ItemUser.UseItem`, `copyConditionStatesFrom` | identical over 9 more scenarios (`tick <item> <n> <dtod>` moves the clock and calls `update()` n times): wet towels and cloths drying (two multipliers), `Icecream` rotting into `IcecreamMelted`, `DaysForRottenFoodRemoval` removing a rotten apple, a steak cooked then burnt in an oven, `BreadSlices` -> `Toast`, `BaguetteDough` -> `Baguette`, a pot in a microwave, tainted food cleaned by heat, batteries/towels/candles used up (`replaceOnDeplete`, `useWhileUnequipped`), `Use` and `UseItem` on food, bandages (`replaceOnUse`) and bullets, items outside any container cooling to 1.0 |
| save and load (stage 4) | `InventoryItem.save`/`load`/`loadItem` (the registry id, the `Byte` and `Integer` `BitHeader`s with every flag: uses, condition, custom colour, `itemCapacity`, modData, activated, repairs, name, `byteData`, extra items, custom name and weight, key id, remote id and range, colour, worker, wet cooldown, favourite, stash map, infection, ammo, attached slot and model, max capacity, recorded media, world scale and rotation, model index, `isInitialised`; the placeholder of an empty second header is dropped), `Food.save`/`load` (nutrition, hunger, heat, cooking, spices, chef, off ages, reductions, freezing, rotting, milk, stress), `Literature.save`/`load` (pages, custom pages, `lockedBy`, learned recipes), `DrainableComboItem` (the uses as saved by `InventoryItem`), `KahluaTableImpl.save`, `ItemContainer.save`/`load` and `CompressIdenticalItems.save`/`load` (types in first-seen order, identical consecutive items compared by their bytes saved with id 0 and by `byteData`, the explored and looted flags and the capacity), `GameWindow.WriteString`, `WorldDictionary.getItemRegistryID`/`getItemTypeFromID`; the Rust write buffer `ByteBufferWriter` and `BitHeaderWrite` (`java_nio.rs`) | identical, case `inventory` now 12918 lines: the registry id of all 5092 scripts (`regs`); every one of the 2030 modelled scripts made, saved, loaded back and saved again (`createsave`: the bytes, the item that came back with every field `fields` reads, and the second save); each flag of the writers set in turn on a `ComboItem`, a `DrainableComboItem`, a `Food` and a `Literature` and round-tripped (condition, colours, modData with nested and number keys, and so on); containers with identical, differing and `byteData`-carrying items (`csave`/`cload`: the bytes, the loaded items, the bytes again, the bytes the loader consumed, the generator draws). The two directions are one check: the bytes the port writes are the bytes the original writes at every step, so the loader of the original and the loader of the port read the same input and the state they end in (and what they write again) is compared line by line |
| the same code on the bytes the game wrote (stage 5, case `invbytes`) | `ItemContainer.load`/`save`, `InventoryItem.loadItem`/`saveWithSize` over every container and item block the port's chunk, vehicle and player loaders find in `profile/Saves/Sandbox/2026-11-07_22-34-13` (`pz-dump invcorpus` keeps the bytes each loader read in `raw` of the old `ItemContainer`/`InventoryItem` and writes them as `rawcont`/`rawitem` cases into `target/oracle/invbytes.cases`; nothing of the save is committed) | identical, case `invbytes` 3230 lines: 610 container ranges and 2321 item blocks, each loaded by the ORIGINAL class in the booted server and by the port, the loaded state printed (`show` and `fields`), and saved again. Of those, 144 containers and 1114 items are of the modelled classes: ALL of them save again byte for byte equal to the bytes the game wrote (`same=1`, 0 differences), so the writers are right on data the game itself wrote, EXCEPT the modData entry `customName`, which this check does NOT cover: the loading game rewrites it in its own language (`setCustomName`), so on BOTH sides, the original and the port, the probe restores the `customName` of the original block before saving again (see "Measured while doing it"). The rest print `SKIPPED` (1673): 488 `OnCreate` scripts (`Photo`, `Newspaper`, magazines, paperbacks, fliers, comics, fabric rolls ...), 342 scripts with components (empty cans, cups, bottles), classes `Clothing` 358, `HandWeapon` 298, `InventoryContainer` 75, `AlarmClock` 21, `Radio` 12, `Key` 6, `AlarmClockClothing` 5, `Moveable` 4, `Map` 4, `WeaponPart` 2, and 58 items that name recorded media (the save's `recorded_media.bin` indexes are loaded into the original's `RecordedMedia`; the port has no media) |
| bags (stage 6) | `Item.InstanceItem` for `InventoryContainer` (the inner `ItemContainer` named after the script item, capacity from the script held to 50 by `ItemContainer.getCapacity` inside a bag, `containingItem`, `OnlyAcceptCategory`, `WeightReduction`), `InventoryContainer.getContentsWeight`/`getEquippedWeight`/`getCapacity`/`getEffectiveCapacity`/`hasRoomFor` (`MaxItemSize`)/`save`/`load`, `ItemContainer.findItem(.., doInv, ..)`/`containsTypeRecurse`/`RemoveOneOf(.., insideInv)`/`OnBeforeRemoveFromContainer`/`getOutermostContainer` through bags, `CompressIdenticalItems` with bags (a bag with contents is never identical), `ItemVisual` of a live bag (`getVisual`, `pickUninitializedValues` with `OutfitRNG`, `ClothingDecals`, `save`/`load`, tint as bytes and as floats) | identical, case `inventory` now 13414 lines: 258 bag scripts made, saved, loaded and saved again (`createsave`), plus nine scenarios (a schoolbag with contents and a roundtrip; weight reduction and capacity set out of range; `MaxItemSize` of `Base.Tote`/`Base.Handbag`; bags in bags, recursive queries and `RemoveOneOf`; stacking of identical bags; every `ItemVisual` field set and round-tripped, with a lost tint (the loader's NullPointerException) on `Base.Bag_DuffelBagTINT`; custom colours; a bag in a fridge; ten more scripts). 41 bag scripts with an `AcceptItemFunction` (Lua) are refused on both sides (`SKIP <script> acceptitemfunction`) until the Lua stage |
| clothing (stage 7) | `Item.InstanceItem` for `Clothing` (`paletteChoices`, constructor `Color(Rand.Next(255) × 3)`, `lastWetnessUpdate`, defense clamps at 100), `Clothing.getWeight` (`PZMath.lerp` of `getActualWeight()` toward `weightWet`), `BloodClothingType` (`coveredParts`, `calcTotalBloodLevel`, `calcTotalDirtLevel` using unsigned `(b & 255) / 255.0F`), `ClothingPatch` (`save`/`load`), `Clothing.save`/`load` (including `HashMap<Integer, ClothingPatch>` bucket order and `synchWithVisual`) in `runtime/clothing.rs` | identical: `inventory` 14791 lines (all 1395 `Clothing` scripts created and round-tripped), `invbytes` 3467 lines (all 358 saved `Clothing` items from the player's save loaded and re-saved byte-identical) |
| weapons & weapon parts (stage 8) | `Item.InstanceItem` for `HandWeapon` and `WeaponPart` (`runtime/hand_weapon.rs`), `InventoryItem.synchWithVisual` `weaponSpritesByIndex` draw, `HandWeapon.getWeaponSprite`/`getActualWeight`/`getWeight`/`getContentsWeight` (chambered round, magazine, attached `WeaponPart` weight modifiers in `HashMap` bucket order), `HandWeapon.save`/`load` (all integer header flags + bit 1024 and bit 33554432 `WeaponPart` attachments), `WeaponPart` `Drainable` uses | identical: `inventory` 15096 lines (all modelled `Weapon` and `WeaponPart` scripts created and round-tripped), `invbytes` 3792 lines (all 298 saved weapons including attached scopes/chokes and saved weapon parts loaded and re-saved byte-identical) |

Measured while doing it:
- Registry ids (`WorldDictionary.getItemRegistryID`): the ids of a freshly booted server equal the ids in the `WorldDictionary.bin` of the player's save for all 5092 item scripts. They are the iteration order of a `HashMap<String,ItemInfo>` numbered from 0 (`java::hash_map_order`), equal buckets in the order the scripts were first met while parsing: the script files sorted with `template_` first, then by path, the definition order inside a file (kept as `ScriptManager.item_parse_order`; `manager.items` is sorted by name inside a module and does not give it).
- `KahluaTable` writes its entries in insertion order (measured with nested tables and string and number keys: `KahluaTableImpl.save` of the original and `KahluaTable::save` of the port agree), numbers as doubles.
- `InventoryItem.load` ends with `setCustomName(bits.hasFlags(64))`, which writes `customName` into modData: an item that has been loaded saves again with a modData table (`{customName=<name>}`, plus `Tooltip` when the script has one). `Item.InstanceItem` puts the script `Tooltip` and the parameters `DoParam` has no branch for (as a number when they parse as a double) into modData, `colorRed/Green/Blue` below 255 into `col`, and `isInitialised` is true on every created item.
- `InventoryItemFactory.createItemInternal` gives the poisonous berry of the world detection level 1 and power 5 and its poisonous mushroom 2 and 10; the probe fixes them (`Base.BerryGeneric2`, `Base.MushroomGeneric3`) at every `reset`.
- `Food.load` of `Base.CorpseAnimal` builds a dead animal body (`initAnimalIcons` -> `loadCorpseFromByteData`): not ported (the case prints `SKIP`); a saved recorded-media index needs the `RecordedMedia` of the world to load, only its writer is compared; the `texture` flag (268435456) is never set by the classes modelled here and the loader refuses a save that has it.
- The player's save was written by a game in Russian: `InventoryItem.load` ends with `setCustomName`, which writes the name in the language of the LOADING game into modData `customName` (`Straw` where the file holds `Соломинка`), so a loaded item saves again with the name of the loader's language and no item re-saves equal. The probe puts the name the block holds (found in its table: key type 0, `customName`, value type 0, the string) back on the item before saving, in the original and in the port alike; the check then is about every other byte, and all of them match.
- `ItemContainer.AddItem(String)` does NOT call `OnAddedToContainer`: a food added by type keeps `lastAged` and `lastFrozenUpdate` at -1 until something ages it; `AddItem(InventoryItem)` does.
- `IsoWorld.instance.currentCell` exists in the booted server: `addToProcessItems` lands, and `Food.updateAge` leaves the heat alone for an item already in the processing list (the lerp branch needs an item that is not in it).
- A container with no parent object is never powered (`isPowered` needs `parent`), so no food freezes there; a fridge or freezer holds its factor only through the `ElecShutModifier` branch (`getSourceGrid()` is null); `isFridgeOrFreezerWarming` holds on day `ElecShutModifier` before 13:00 (measured with `ElecShutModifier=0`: the fridge's temperature is 0.4666667 at 9:00, 0.6 at 10:00, 1.0 from day 1).
- `getActualWeightUnmodded` returns 0 when the display name equals the full type (the translation of an item that has none).
- A bag's inner container has id -1 (`InventoryContainer.id`, an `ItemContainer` of its own, `containingItem` the bag, type = the script item name); `InventoryContainer.getCapacity`/`getEffectiveCapacity` clamp to `(int)(50 - actualWeight)`, the inner `ItemContainer.getCapacity` to 50. `getEquippedWeight` = `actualWeight * equippedWeightMultiplier` plus the contents weight cut by `WeightReduction` percent. `hasRoomFor` refuses an item heavier than the script `MaxItemSize` (only `Base.Tote`, `Base.Handbag`, `Base.Purse`, the toolboxes and a few more name one). No bag script has `OnlyAcceptCategory`; it is ported anyway.
- `InventoryContainer.load` clears the inner container and reads its contents with `ItemContainer.load`, so a bag saves its items inside its own bytes (`putInt(container.id)`, `putInt(weightReduction)`, `container.save`); `synchWithVisual` runs again after the load.
- A bag whose clothing item asset is ready gets an `ItemVisual` on its first `getVisual()` (`synchWithVisual` at creation): `InstanceItem` seeds `OutfitRNG` with `Rand.Next(Integer.MAX_VALUE)` and puts the old seed back, `pickUninitializedValues` draws the hue (only where `allowRandomHue`), the tint (`allowRandomTint`: `randomImmutableColor`, else white), the base texture and texture choice (`OutfitRNG.Next(size)`) and a decal from the group. The tint is saved as `(int)(c*255)&0xFF` and loaded as `b/255.0F`; a bag that allows a random tint and has none (`Base.Bag_DuffelBagTINT` after the tint is nulled) throws a NullPointerException in `synchWithVisual` on load, in the original and the port alike. An unseeded `OutfitRNG` yields zeros (`LocationRNG`), so the probe's `reset` seeds it with 0 on both sides; the real game's thread state is UNKNOWN. The icon texture of a texture choice (flag 268435456) is not modelled: no bag in the corpus or in the scripts set it.
- `ItemContainer.findItem(.., doInv=true)` collects the bags of the container first and searches each in turn after the plain items (`containsTypeRecurse`), `RemoveOneOf(.., true)` returns the BAG whose inside gave the item up. `Item.DoParam` has no branch for `GameEntityScript` (nothing happens) and keeps `SoundParameter` out of the unknown parameters that become modData (the bag scripts name one; the port had put it into modData).

Blockers (the probe prints `SKIP <script> <reason>` for them and claims nothing; the count is of the 2803 skipped scripts, after bags): class `Clothing` 1395, `HandWeapon` 409, `Moveable` 383, script `OnCreate` (Lua) 340, scripts with components (fluid containers, attributes such as `Sharpness`) 167, bags with an `AcceptItemFunction` (Lua) 41, `Radio` 17, `AlarmClockClothing` 16, `Map` 15, `WeaponPart` 11, `Key` 6, `AlarmClock` 2, `Animal` 1 (bags that name an `OnCreate` or a component are counted under those). They need what the port does not model: character, visual and outfit state, the Lua functions of `OnCreate`/`OnBreak`/`OnCooked`, the component system and fluids, the devices. A Lua event (`OnContainerUpdate`) fired by `updateAge`, `destroyThisItem` and the wet item's drying has no handler in the booted server's Lua, so it is not reproduced. Time and use stop with an `UNPORTED` error (nothing is guessed) where they would reach a Lua `OnCooked`/`OnBreak` function, a player, a world item (`IsoWorldInventoryObject`), a sound, a fire or a compost; the scenarios do not reach them. The save round trip is done (stage 4, above) for the modelled classes; the blocked classes stay blocked there too (their `save` needs their own state).

## 3D models and animation clips by direct port (2026-11-16)
`sh tools/oracle.sh txtmodels`, `xscene`, `animscene`, `xmodelscene`, `xmodels`, `animclips`, `fbxscene`, `fbxmodelscene`, `fbxanimscene`, `fbxmodels`, `fbxanims`, `glbscene`, `glbmodelscene`, `glbanimscene`, `glbmodels` and `glbanims` print `OK` (golden hashes in `tests/golden/engine/`, tests in `crates/zomboid-engine/tests/oracle_hashes.rs`). Two kinds of code load the game's 3D data. `.txt` models and animations go through `ModelLoader.loadTxt`, pure Java, ported literally (`zombie/core/skinnedmodel/model/model_txt.rs`, `animation/*`, the LWJGL math in `org/lwjgl/util/vector/`). Everything else (`.x`, `.fbx`, `.glb`) is read by the NATIVE assimp library through `jassimp.Jassimp.importFile`; the game's `libjassimp` runs headless here (a probe imports `.x`, `.fbx` and `.glb` files without a window), so the oracle is the original library itself, never another assimp build. The reference is the x86-64 slice of `libjassimp.dylib` (assimp 5.3, libc++, zlib 1.2.13) run under Rosetta with the game's bundled x86-64 JRE (`PZ_JRE_X86`): the arm64 slice contracts multiply-add and differs in the last bit of some rotation keys. There is no assimp source in the repository, so every step was written from the algorithm and checked against the library on every game file (and its disassembly where the data could not decide: the step order, `std::sort`, the vertex hash map).

| Formats | Loader class | Pure Java or native | Compared or blocker |
|---|---|---|---|
| `media/models/*.txt` (46), `media/animsold/*.txt` (400) | `ModelLoader.loadTxt` (`ModelTxt`, `AnimationClip`, `Keyframe`, `SkinningData`, `VertexBufferObject.VertexArray`) | pure Java | compared, case `txtmodels`: 2184 loads in static/reverse/skinnedTo combinations, format, vertex floats, element indices, bones, matrices, clips, keyframes with `Float.toString`, per-bone tables, section digests |
| `media/models_X/**/*.x` (1781), `media/anims_X/**/*.x` (2209) read to an `aiScene` | `Jassimp.importFile` -> native `XFileImporter` (`XFileParser`: the text format `xof 0303txt 0032`, which every game file uses; the binary and compressed `.x` variants are not ported), `ScenePreprocessor` | native, ported literally | compared, case `xscene` (3990 files, no post-processing): meshes, positions, normals, uvs, colors, faces, bones with weights and offset matrices, node tree with transforms, animation channels with every key |
| the same files with the game's flags | `FileTask_LoadAnimation` (`MAKE_LEFT_HANDED`, `REMOVE_REDUNDANT_MATERIALS`), `FileTask_LoadMesh` (`FIND_INSTANCES`, `MAKE_LEFT_HANDED`, `LIMIT_BONE_WEIGHTS`, `TRIANGULATE`, `OPTIMIZE_MESHES`, `REMOVE_REDUNDANT_MATERIALS`, `JOIN_IDENTICAL_VERTICES`) | native, ported literally | compared, cases `animscene` (2209 files) and `xmodelscene` (1781 files) |
| `.fbx` (2032 files, 1891 binary and 141 ASCII: `WorldItems` 1609 + `Clothing` 217, `vehicles` 146, `models_X` 23, `weapons/**` 34, `IsoObject` 6, `media/textures/WorldItems` 1), animation scale 0.01 and rotate modifier | native `FBXImporter` (tokenizer, parser with inflate, document, `FBXConverter`: meshes, the `$AssimpFbx$` chain nodes, skin clusters, materials, node animations) and `TriangulateProcess` | native, ported from the library's behaviour and disassembly (`native/assimp/fbx/`, `post_process/triangulate.rs`) | compared on EVERY file, no exclusions: `fbxscene` (the importer alone: meshes, positions, normals, tangents, UV and colour sets, faces, bone weights and offsets, node tree with transforms, animation channels with every key, and with `+mat` every material property (key, semantic, index, type, bytes) - 2032 files, 21575 lines), `fbxmodelscene` (the seven mesh flags of `FileTask_LoadMesh`), `fbxanimscene` (the two animation flags), `fbxmodels` (`ProcessedAiScene.process` with the `.fbx` modifiers: `Normal`, `StaticMesh`, by name, all meshes, skinned to `Cow_Skeleton.x`) and `fbxanims` (`AnimationOnly` with the modifiers, and skinned to another skeleton). 0 files differ in any of the five cases. What is NOT ported is listed under "FBX: not ported" below |
| `.glb` (59: `IsoObject` 57, `physics` 2; 121 meshes, 53 skinned meshes, 106 animations in 53 files, one file has 20 meshes), loaded by `FileTask_LoadMesh.loadGLTF` (the seven mesh flags) and `FileTask_LoadAnimation.loadGLTF` (`MAKE_LEFT_HANDED`, `REMOVE_REDUNDANT_MATERIALS`, scale 0.01 and the rotate modifier) | native `glTF2Importer` and `glTF2::Asset` (GLB container, a JSON reader faithful to `rapidjson`'s number parsing, `LazyDict` loading order, accessors with the vertex remapping table, skins, nodes, materials, animation samplers) | native, ported from the library's behaviour and disassembly (`native/assimp/gltf2/`) | compared on EVERY file, no exclusions: `glbscene` (the importer alone, with `+mat` every material property: 59 files, 1188 lines), `glbmodelscene` (the seven mesh flags of `FileTask_LoadMesh`, 1105 lines), `glbanimscene` (the two animation flags, 1129 lines), `glbmodels` (`ProcessedAiScene.process` in five passes, 3910 lines) and `glbanims` (`AnimationOnly` with the modifiers and skinned to another skeleton, 1556 lines): byte-identical to the original library, nothing skipped. A full dump of all 59 files (23022 lines: every position, normal, UV, colour, face, bone weight, offset matrix, node transform, animation key and material property) was also compared outside the golden hashes, and six hand-made `.glb` files (scratch, not in the repository: lazy-load order, unused objects, STEP and CUBICSPLINE, TRS fallbacks, several JOINTS/WEIGHTS sets, 120 animated nodes, shuffled node trees, rapidjson number forms, interleaved strides, colour and UV sets, non-indexed and out-of-range indices, matrix nodes, a texture with and without a sampler) are identical in the same dump. What the 59 files do not reach is listed in `glTF2: not ported (E66)` below. |
| what the game does with an imported scene: `ProcessedAiScene`, `ImportedSkeleton`, `ImportedSkinnedMesh`, `ImportedStaticMesh`, `JAssImpImporter` (`FindNode`, `getMatrixFromAiMatrix`, `GetKeyFramePosition`/`Rotation`/`Scale`), `HelperFunctions.transform`, `Quaternion.mulInverse` (bone indices and hierarchy, bind/inverse bind/skin offset matrices, `AnimationClip` from node channels, vertex arrays, bounds, mesh transforms) | pure Java (`zombie/core/skinnedmodel/model/jassimp/`) | pure Java, ported literally | compared, cases `xmodels` (1781 `.x` models x 5 passes: `Normal`, `StaticMesh`, `Normal` by mesh name, `StaticMesh` with `allMeshes`, `Normal` skinned to another skeleton) and `animclips` (2209 `.x` animations x 3 passes: `AnimationOnly`, with the `.fbx` scale 0.01 and rotate modifier, skinned to another skeleton): bone indices in name order, hierarchy, the three matrix lists, every clip's keyframes and per-bone tables, vertex format and floats, element indices, bounds, mesh transforms, section digests; the original is the game's own `ProcessedAiScene.process` run by reflection |

Measured:
- Post-processing order is the registration order of `GetPostProcessingStepInstanceList` in the library (read from the disassembly): MakeLeftHanded, FlipUVs, FlipWindingOrder, RemoveVC, RemoveRedundantMaterials, EmbedTextures, FindInstances, OptimizeGraph, ..., Triangulate, ..., OptimizeMeshes, ..., JoinVertices, ..., LimitBoneWeights, ImproveCacheLocality. The order of the flags in the Java enum is not the order they run in.
- `JoinVerticesProcess` of this library is not the `SpatialSort` one: vertices are looked up in a libc++ `std::unordered_map<Vertex, int>` hashed on the position bits only (`-0.0` hashes as `0.0`, boost-style combine), compared with a squared epsilon `1e-5f * 1e-5f` over position, normal, tangent, bitangent, every texture set and color set; the map is reserved so it never rehashes, a new node goes in front of its bucket, so of two unique vertices both within the epsilon the NEWER one is found first. Vertices no face uses are dropped.
- `LimitBoneWeightsProcess` sorts a vertex's weights with libc++ `std::sort` (sort3/4/5 networks and the guarded insertion sort below 24 elements, limit read from the disassembled `__introsort`); ties keep the order that algorithm leaves. Ranges of 24 or more elements return an error in this port (no game file reaches it).
- `OptimizeMeshesProcess` joins only the meshes ONE node refers to (same vertex format, same material index, no bones, not shared by several nodes); the merge list is the later meshes first and the first mesh last, the merged name is the names joined by `.` (`Bob_GreaveSpike_L_ALT.Bob_GreaveSpike_L_ALT`); the scene's mesh array is rebuilt in node order. `FindInstances` leaves `Sandwich.X` alone: two meshes with identical geometry and different materials stay two meshes. The port checks for equal meshes with equal materials and refuses the scene (none exists in the game files).
- `MakeLeftHanded` negates the rotation keys' x and y only (not z), `RemoveRedundantMaterials` hashes a material with SuperFastHash over the property bytes including the terminating NUL of strings, and `fast_atoreal_move` is not `strtof`: the 15-digit fraction scaled by a double table (`native/assimp/fast_atof.rs`).
- `ImportedSkeleton` treats any scene without a node `Dummy01` as a vehicle (`bVehicle`), even when `VehicleSkeleton` is missing too: 13 game files (root `$dummy_root`) take the vehicle key-frame path (wrap-around interpolation, spherical rotation with `Math.acos`/`Math.sin`), and it matches. The `.fbx` rotate modifier path (`Quaternion.mulInverse`, `HelperFunctions.transform` normalising the modifier in place, the default `RootNode` track) and the `skinnedTo` path (`boneIndices.putAll`, hierarchy `addAll`) never occur with a `.x` file, so the probe forces them on the `.x` scenes (`:fbx`, `:skin=<file>` passes) and the port matches those too.
- JOML `Vector3f.min/max` is `a < b ? a : b` (the second operand for NaN, and for -0.0 against 0.0), not `Math.min`; `AiMesh.getTexCoordV` throws for a set with fewer than two components and indexes the buffer with `numUVComponents` per vertex.
- `Float.toString`/`Double.toString` take the EVEN digit on an exact tie between two shortest decimals (JDK 19+); Rust's `{:e}` rounds up. `java::float_to_string` / `double_to_string` were wrong for 9 animation files until `java_even_tie` (test `to_string_takes_the_even_digit_on_an_exact_tie`).
- FBX (E63), measured on the macOS x86-64 library and reproduced on all 2032 files: a model's transform is split into chain nodes `name_$AssimpFbx$_<Component>` (the components that differ from their default, in assimp's order: translation, offsets, pivots, `PreRotation`, `Rotation`, `PostRotation`, scaling, geometric parts); an animated model whose chain has no pivot, offset or geometric part takes the simple path (one channel with the combined keys: `T * R * S` of the interpolated components, decomposed again by `aiMatrix4x4::Decompose`), any other chain a channel per animated component. The simple path is compiled arithmetic that decides the last bit: a column length is `sqrt((x*x + y*y) + z*z)` (the decompiler lists `z` first because it is loaded first, the order of the additions is x, y, z), normalised by a reciprocal multiply; the scale is negated when `!(0 <= det)`; the quaternion comes out of the matrix by the `t > 0` branch with `s = sqrt(1 + t) * 2`, `w = 0.25 * s`. Rotation keys are interpolated with the shortest-path flip `(w*wp) + ((z*zp) + ((x*xp) + (y*yp))) < 0` and the Euler matrix goes through `___sincosf_stret` with the product `Z * Y * X` summed as `((a4*t12 + a3*t8) + a1*t0) + a2*t4`; the order of the length sum was found by feeding 3001 random rotation curves to `door1.fbx` (87 keys were one ulp off with the `z, x, y` order, none with `x, y, z`; `Mat4::decompose` in `scene.rs` is shared with the `.x` paths and `xscene`, `xmodels`, `animclips` stayed `OK`). A bone offset is the cluster's `Transform`; `ColorAndAlpha` properties, `Bool` properties (added as an `int` 0/1, not as one byte) and `Int` are read; the shading model string is lower-cased before it picks the `Material.FbxSurfacePhong`/`Lambert` template and the `$mat.shadingm` property (the file says `Phong` in `Cigar_Lit.fbx` and 13 more); the texture table of `SetTextureProperties` has 40 entries in the library's order (`SpecularFactor` is a specular texture, `ReflectionFactor` a metalness one, then the `Maya|*`, `3dsMax|Parameters|*` and `3dsMax|main|*` PBR names, and the `useGlossiness` branch for roughness and glossiness maps).
- `TriangulateProcess` of this library (E63): a polygon with 4 vertices is a fan that starts at the concave vertex (the sum of two `acosf` angles above `3.1415927f` in `float`), 5 or more are ear-clipped on the projection that drops the axis of the largest Newell-normal component, with the area tests in `double` (`9.999999974752427e-07`); a NaN dot product (two equal points) does not reject an ear (a pentagon of `Bob_BoilerSuit_Ground.fbx` has two vertices at the same position); when an output triangle starts with the vertex the previous one started with it is rotated (the NGON encoding: `(i2, i0, i1)`; the second triangle of a quad `(j1, j2, j0)`); "Failed to triangulate polygon" keeps the triangles found so far. Primitive types become `(p & ~0x1c) | 0x14`. All 2032 files (15 distinct polygon sizes) match.
- `ImportedSkeleton` of `ProcessedAiScene` skips a bone whose `getOffsetMatrix` is null: jassimp sets no offset matrix on a bone without weights (3 vehicle files: `SportsCarWithDoors`, `ModernCarWithDoors_Martin`, `ModernCarWithDoors_ez`). The scene probe prints `offset=null` for it.
- Cameras and lights: three files (`door_pair_left`, `door_pair_right`, `Trailer`) have one camera and one light; the counts and their nodes are compared, their parameters are not dumped (the game's Java never reads them).

Ported: `crates/zomboid-engine/src/native/assimp/` (`scene.rs`, `fast_atof.rs`, `x_file_parser.rs`, `x_file_importer.rs`, `std_sort.rs`, `post_process/{scene_preprocessor,make_left_handed,flip_winding_order,remove_redundant_mats,join_vertices,limit_bone_weights,find_instances,optimize_meshes,triangulate}.rs`, `fbx/{parser,inflate,properties,document,converter}.rs`, `gltf2/{json,asset,importer,libcxx_map}.rs`), `zombie/core/skinnedmodel/{model,animation}/` (`model/jassimp/{processed_ai_scene,imported_skeleton,imported_skinned_mesh,imported_static_mesh,jassimp_importer}.rs`), `org/lwjgl/util/vector/`. Probes: `tests/original_probe/TxtModelsProbe.java`, `AiSceneProbe.java`, `ProcessedSceneProbe.java`. `pz-dump`: arms `txtmodels`, `xscene`, `animscene`, `xmodelscene`, `xmodels`, `animclips`, `fbxscene`, `fbxmodelscene`, `fbxanimscene`, `fbxmodels`, `fbxanims`, `fbxdoc` (scratch: the FBX container), `glbscene`, `glbmodelscene`, `glbanimscene`, `glbmodels`, `glbanims` (`bin/pz-dump-models/mod.rs`). `AiSceneProbe` takes a `+mat` suffix on the flags (also print every material property) and `ProcessedSceneProbe` combined variants (`Normal:last+fbx`).

Status: every part of the 3D model and animation-clip loading that is pure Java is ported and compared (`.txt` models and animations, and the scene processing after the importer), and so are the native `.x`, `.fbx` and glTF2 importers with every post-process step the game asks for (the `.fbx` cases above print `OK` on all 2032 files and the `.glb` cases on all 59; the 3 files with a zero-weight bone are in them, with `offset=null`). No native importer the game's files need is left: what remains native-only is code no game file reaches (the binary/compressed `.x` readers, and the glTF2 features listed in `glTF2: not ported (E66)`: sparse accessors, extensions, morph targets, non-triangle primitives, external buffers). Not ported on the Java side: `ProcessedAiScene.applyToMesh`, `applyToPhysicsShape` and `applyToAnimation` (they copy the compared results into `ModelMesh`, `PhysicsShape` and `AnimationAsset`, the GL and asset-manager objects; the GL upload is skipped by `ModelManager.noOpenGL` anyway), and `JAssImpImporter.replaceHashMapKeys`/`getSharedString` (they only share equal strings: the values are unchanged).

FBX: not ported (E63). No game file reaches any of these (every case above is byte-identical on all 2032 files, nothing is skipped), and each returns an `UNPORTED` error instead of a guess: `LayeredTexture` objects, a texture whose video object carries embedded content (binary or text), a texture with a `UVSet` name outside a mesh, a scene where `FindInstances` would replace a mesh, `MergeMeshes` of skinned meshes in `OptimizeMeshes`, `std::sort` of 24 or more bone weights. Ignored without an error (the library converts them, the game's Java never reads them and the probe does not dump them): camera and light parameters (3 files have one of each; the count and the nodes are compared), `Shape` (blend shape) and `Line` geometry, `RotationOrder` `SphericXYZ` (the library warns too), FBX files older than 2011 (rejected like the library). Materials are dumped by `fbxscene` (`+mat`) and match, although the game's Java never reads an `AiMaterial`.

FBX: measured on the macOS library and (2026-12-08) on Windows' `jassimp64.dll` over the game corpus, with the MSVC STL order ported (see the Windows list at the top); the libm notes below still apply to inputs outside the corpus (E63). The reference is the x86-64 slice of the macOS `libjassimp.dylib` (libc++, Apple libm). The importer itself uses ordered containers and sorts only integer key times (equal keys are indistinguishable), so the STL decision is the one already open for `JoinIdenticalVertices` (`std::unordered_map` order) and `LimitBoneWeights` (`std::sort` ties): MSVC's STL could differ there, UNKNOWN. The libm is the other open point: the rotation keys call `sinf`/`cosf` through Apple's `__sincosf_stret` (not correctly rounded for about 0.026% of arguments, measured), the quad test of `TriangulateProcess` calls `acosf`; this port uses correctly rounded `f64` `sin`/`cos` rounded to `f32`, which matches on every corpus file but differs from the library on a random rotation key about 0.1-0.5% of the time (3001 random rotation curves fed to `door1.fbx`). A Windows build of the library (UCRT `sinf`/`cosf`, MSVC STL) may therefore differ from this reference in the last bit of some rotation keys: UNKNOWN, not measured (no Windows build here).

glTF2: not ported (E66). No game file reaches any of these (every glb case is byte-identical on all 59 files), and each returns an error that starts with `UNPORTED glTF2:` instead of a guess: `extensionsUsed`/`extensionsRequired` and any extension object on a material, mesh, primitive, skin, node or animation (the 59 files use none), sparse accessors, buffers with a `uri` or a second buffer, images given as a data URI, morph targets and mesh `weights`, cameras and lights on a node, `skin.skeleton`, a skin without `inverseBindMatrices`, material members other than `name`, `pbrMetallicRoughness` (`baseColorFactor`, `baseColorTexture`, `metallicFactor`, `roughnessFactor`), `emissiveFactor`, `doubleSided`, `alphaMode`, `alphaCutoff` (so no normal, occlusion, emissive or metallic-roughness texture), texture info members other than `index` and `texCoord`, an animation channel without a node, primitive modes other than TRIANGLES (the library decodes POINTS, LINES, LINE_LOOP, LINE_STRIP, TRIANGLE_STRIP and TRIANGLE_FAN; it is decompiled but not ported), colour accessors that are not VEC4, weights that are not float VEC4, joints that are not u8/u16 VEC4, an inverse bind matrix or keyframe accessor that is not float. glTF 1 (`version 1` in the GLB header) is another importer (`glTFImporter`) and `.gltf` text files are not game files (all 59 are binary `.glb`, version 2); neither is ported. Not visible through jassimp and so not dumped: the embedded texture bytes, scene and node metadata, the asset block.

glTF2 (E66), measured on the macOS x86-64 library and reproduced on all 59 files and on six hand-made files: the objects are loaded lazily (`LazyDict::Retrieve`): an object is created on its first use and appended to its dictionary AFTER its own `Read`, so a node's children (and their meshes) come before the node and a mesh before the skin that uses it; `Asset::Load` retrieves the default scene's nodes (the `scene` member, else `scenes[0]`), then every skin, then every animation (a channel target outside the scene loads that node). The `Ref` index is the load-order position, and it decides the order of the `aiMesh`es, the material indices (a primitive without a material gets the index after the loaded ones, a default material appended), the numbering of embedded textures (`*N`) and the keys of the channel map; objects nothing refers to are never loaded. An unnamed node is named after its id (`nodes[N]`), so bone names are never invented. A mesh gives one `aiMesh` per primitive (`<name>-<p>` when there are several), vertices are renumbered by first use in the index buffer, normals, colours and UV sets are read only when their accessor has the position count, tangents only next to normals (bitangent `(N ^ T) * w`, the cross product times the tangent's w), colours as `u8/255.0f`, `u16/65535.0f` or float, `V = 1 - v`; a face with an index out of range is dropped. Bone weights come from every `JOINTS_n/WEIGHTS_n` set (weight above 0, joint below the joint count), a bone without weights gets one weight `(0, 0.0)`. Animations: the channel order is that of a libc++ `std::unordered_map<unsigned, ...>` keyed by the node's `Ref` index (identity hash, bucket counts 2, 5, 11, 23, 47, 97, a new node first in its bucket, rehash behind the bucket head: `libcxx_map.rs`, 120-channel files and shuffled trees match), key times are `float(t) * 1000.0f`, `CUBICSPLINE` takes the value at offset 1 of 3, `STEP` is read as linear, a node without a channel path but with static TRS gets a single key at time 0, the duration is the largest last key and the ticks per second 1000. Materials: properties in the library's order (`?mat.name`, `$clr.diffuse`, `$clr.base`, textures with `$tex.file` (`*N` for an embedded image, else the uri), `$tex.uvwsrc`, then with a sampler `$tex.mappingname`, `$tex.mappingid`, `$tex.mapmodeu/v` (wrap 0, clamp 1, mirror 2) and the raw GL filter enums when set; WITHOUT a sampler only `$tex.mapmodeu/v` = 0), `$mat.metallicFactor`, `$mat.roughnessFactor`, `$mat.shininess`, `$clr.emissive`, `$mat.twosided`, `$mat.opacity`, `$mat.gltf.alphaMode`, `$mat.gltf.alphaCutoff`, `$mat.shadingm` = 11). Numbers are `rapidjson`'s: an integer stays integer, a fraction is `d / 10^k` in double with at most 17 significant digits (not `strtod`), converted to float. An image without a `uri` needs `bufferView` and `mimeType` (the library's error text is reproduced).

glTF2: measured on the macOS library and (2026-12-08) on Windows' `jassimp64.dll` (the channel order is MSVC's `std::unordered_map` there, ported in `msvc_map.rs`; all 59 files identical) (E66). The reference is the x86-64 slice of the macOS `libjassimp.dylib`. Two places depend on the standard library or libm: the channel order of an animation comes from libc++'s `std::unordered_map` (MSVC's STL has another bucket and node order, so on Windows the `aiAnimation` channels, and with them the order the game sees bones animated, could differ; UNKNOWN) and the rotation matrix of a node given as a TRS quaternion uses float arithmetic of the compiled library (port: the same float operations in the same order, matches on all 59 files and on the synthetic ones; whether MSVC contracts them differently is UNKNOWN). The importer reads no `sinf`/`cosf`.

## Radio data and scripts by direct port (2026-11-16)
`sh tools/oracle.sh radio` -> `OK   radio: 75917 lines identical`. The booted original server (`RadioProbe` in `ServerHarness`) runs 718 commands of `tests/radio_cases.txt` on the ORIGINAL classes (`ZomboidRadio`, `RadioScriptManager`, `RadioChannel`, `RadioScript`, `RadioBroadCast`, `RadioLine`, `RadioData`, `RadioTranslationData`, `Translator`, `Rand`) and `pz-dump radio` runs the same commands on the port; every step prints the state both sides reached. Inputs: the player's own `radio/data/RADIO_SAVE.txt` (`radiosave @real`), 28 hand-made save files, files the original's own `Save` wrote (`saveto`/`updatescripts ... name`, then `radiosave @name`), 87 crafted `RadioData` XML files (88 `xml` commands) and 21 translation files in `tests/radio_crafted` (invented IDs and texts; nothing of the game's data is committed). `RadioData.xml` of the game (the only radio file; 1.5 MB: 18 channels, 36 scripts, 1123 broadcasts, 13166 lines) is read by the port itself from `media/radio` and its texts from the `RD_<id>` translations of `RadioData.json`.

| What | Original | Status | Case lines |
|---|---|---|---|
| Channels, scripts, broadcasts, lines of the real `RadioData.xml` with the random adverts | `RadioData.fetchAllRadioData`, `ReadFile`, `loadRootInfo`, `loadRadioScripts`, `loadAdverts`, `loadChannels`, `loadScripts`, `loadBroadcast` (the `Rand.Next(101) < 75`, `< 50` and `Next(size)` draws for the pre or post segment), `loadExitOptions` | compared: every field of every channel, script, broadcast and line (colours and air time as float bits, text, codes, the segment links) and the Rand draw count (1529 draws for the default start), after a new game and after a loaded game | `fulldump` (18232 lines for the default start) and `state` (81 of them) |
| Crafted XML: 87 files | the same, with the exceptions the original logs | compared: not XML, empty, no `RadioData`, no `RootInfo`, bad/negative/space/plus/big versions, GUID twice, no channels, bad or lower-case or empty categories, a missing attribute at each level (the helpful `NullPointerException` text is the same), bad numbers (frequency `9x`, `3000000000`, `1000.0`, Arabic-Indic digits, loops, stamps, colours, chances, delays), overlapping/negative/zero-length/descending stamps and segments (which ignore stamps), exit options over 100 or negative, duplicate scripts or broadcasts, adverts (empty, with exit options, a name equal to another's GUID, a missing category), odd nesting, comments, CDATA, entities and a DOCTYPE, BOM, encodings, UTF-16 | `xml` |
| Custom air time in a line's text `${t:..}` and what the channel airs | `checkForCustomAirTimer`, `RadioChannel.update`, `UpdateScripts`, `SetPlayerIsListening`, `getNextScript` (loops, exit options with `Rand.Next(100)`, delays) | compared: 48 texts (`2.5`, `abc`, an upper-case tag, `0`, `-1`, `1e2`, padded, `NaN`, `Infinity`, `1.5f`, `1d`, 28 hex floats, empty, two tags, unclosed, a tag that is not at the start), and 38 `xchan` steps over the crafted scripts (loops 2..5, min > max, exit chances 40/30/40, delays) | `x_cdt.xml`, `x_basic.xml` |
| `ZomboidRadio.Init` for a new game | `Init(-1)`: channels from the XML, `ObfuscateChannelCheck`, the Lua handlers of `OnLoadRadioScripts`, `timeSinceApo` months * 30.5F, `simulateScriptsUntil(days, true)`, `checkGameModeSpecificStart` ("Initial Infection": `init_infection` with an exit option back to the current script, a start day stamp of days+1 for the others; "Six Months Later": `numbers` and `pastor`) | compared: time since the apocalypse 1, 2, 4, 7, 13, three game modes, the dynamic channel frequency drawn (`dynamic reset`) or restored (`dynamic saved 100400/93200/5`) | `init -1` |
| `ZomboidRadio.Init` for a loaded game, `Load` | `Init(v)`, `Load`, `RadioScriptManager.Load`, `RadioChannel.setActiveScript` with loop and maxloops, `LoadAiringBroadcast`, `setTimeSynced`, `simulateScriptsUntil(days, false)` | compared (73 `init` commands): no file; the player's real file (CRLF), also with 5 months and 3 or 9 nights behind the world; 28 hand-made files (spaces and tabs, blank lines, unknown channels, 6 and 8 fields, unknown scripts, `none` in any case, negative and huge numbers, `+1`/`01` forms, bad numbers at every field, `DaysSinceStart` without `=`, with two `=`, repeated, with a prefix, `LvObfuscation` empty/yes/TRUE, CR, CRLF, no final newline, a byte order mark, bad UTF-8, an empty file, duplicate channel lines); three files `Save` wrote; the same files over a world with a day count, to see which ones fall back to the options | `init 100` |
| `UpdateScripts`, `Save`, the dedupe of an unchanged file | `ZomboidRadio.UpdateScripts` (the day counter at hour 0), `Save`, `RadioScriptManager.Save` | compared: the text of the file (`DaysSinceStart`, `LvObfuscation`, one line per channel in insertion order) after 8:00, 8:01, midnight, 5:59, 12:00, 23:45 and so on, and whether the file is rewritten | `updatescripts`, `saveto` |
| `ZomboidRadio.update` and the channel tick | `update`, `RadioScriptManager.update`, `RadioChannel.update` (`airCounter -= 1.25F * GameTime.getMultiplier()`, the line text, `minmod`/`maxmod`, `airCounterMultiplier`), `SendTransmission`, `applyWeatherInterference`, `scrambleString`, the obfuscation of a channel, `disableBroadcasting`, `postRadioSilence` after 14 days | compared: 27144 tick lines (counter bits, line number, last aired line) and the Rand draw count of every sending; multipliers 0.5, 1, 5, 40; weather interference 0 (not running, or strength 0), 0.00035, 0.175 (rain 0.5, tropical storm 0.25), 0.63 (blizzard 0.9), 0.7 (thunderstorm 1.0), 1.05 (rain 3.0); flags `disable`/`louisville`; days 0, 14, 15, 30 | `tick`, `listen`, `weather`, `flags` |
| Name tables | `addChannelName`, `removeChannelName`, `getRandomFrequency` (`Rand.Next(min, max) / 200 * 200`, retried while known), `knownFrequencies`, `categorizedChannels` | compared | `addname`, `removename`, `randfreq` |
| Text effects | `scrambleString` (percent <= 0, >= 100, with and without BBCode, custom scramble, Java whitespace including U+001C, U+000B, U+2028, not U+00A0), `getRandomBzztFzzt`, `computerize` (`Character.isLetter`, simple `toLowerCase`/`toUpperCase`) | compared: 28 scrambles, 20 bzzt, 7 computerize (Latin, Greek, Cyrillic, Arabic, Hebrew, Thai, CJK, special case mappings); the char tables themselves for all 65536 UTF-16 units (377 letter ranges, 370 digits, 2375 case mappings) | `scramble`, `bzzt`, `computerize`, `charmap` |
| `RadioTranslationData` (`ReadFile`, `loadTranslations`, `validate`) | the same | compared: 21 files (`[Info]`, `[Translations]`, `[Collection]` with members, unclosed, before open, missing fields, bad versions, unknown and other languages, `=` inside values, CR and CRLF, no-break spaces, bad UTF-8, a byte order mark, missing file) | `trans` |

`sh tools/oracle.sh radio` and `cargo test --release -p zomboid-engine --test oracle_hashes radio_matches_original` print `OK`; `moddata` (1338), `sounds` (160014), `javachars`, `luastring`, `translator`, `erosionini` and `scriptparser` stay `OK` after the changes to `java.rs`.

Measured (each a line of the oracle, the port reproduces it):
- `ZomboidRadio.Load()` returns TRUE after a file whose lines all loaded. The decompiled text (`return result; ... finally { result = true; }`) says false and misled the first port; the bytecode (`javap -c`: `RadioScriptManager.Load`, `iconst_1; istore_1`, `iload_1; ireturn`) and the oracle say true, so `Init` keeps the file's `DaysSinceStart` (30, 4, 7, 8, even -5) and `LvObfuscation` and simulates only the channels the file did not mark synced. Any exception while reading (a bad `DaysSinceStart`, a `DaysSinceStart` or `LvObfuscation` line without `=`, a bad number in a channel line) returns false and `Init` recomputes `(int)((timeSinceApo-1) * 30.5F) + nights survived`; the channel lines before the bad one stay applied, the others have no script.
- `Load` clears every channel's script first, marks every channel named in a line synced even when the line has not 7 fields, ignores a line for a channel that is not registered, ignores an unknown script name, and reads the day and the line only of a script/broadcast that is not `none`; `LoadAiringBroadcast` with a negative line only stores `lastBroadcastId`.
- `LvObfuscation = yes` is false (`Boolean.parseBoolean`, any case of `true` is true); `ZomboidRadio.louisvilleObfuscation` (like `disableBroadcasting`) is static and survives `Reset()`, so a later `init` sees the value of the earlier one (the oracle's `init` copies it; `flags` sets it explicitly where it matters); `Init` sets `postRadioSilence` to false first.
- Every vanilla `main` script has loops 1-1 and no exit option (`init_infection` gets one from `checkGameModeSpecificStart`); its last broadcast ends between stamp 1410 (95000, one day) and 40110 (204, about 28 days), after which `UpdateScripts` makes the current script `none` (`getNextScript` finds no exit option; a `Rand.Next(100)` is still drawn). A new game with 5 months behind it (`days=152`) has no script left at its first `UpdateScripts`. `simulateScriptsUntil` calls `UpdateScripts(currentTimeStamp, i*24*60)` with the time stamp of the manager (0), so it does not end a script that has a broadcast.
- `RadioChannel.setActiveScript` draws `Rand.Next(min, max)` for the number of loops only when the maximum is -1 and `min != max && min <= max`; `AddExitOption` refuses an option that takes the total above 100 (negative chances count), `RadioScript.AddBroadcast` refuses stamps that start before the previous end, are negative or end at or before the start unless the broadcast is a segment.
- `RadioData` takes attributes with `getNamedItem(name).getTextContent()` and `trim`: a missing attribute is the helpful `NullPointerException` and ends the load, what was read before stays (channels in `getRadioChannels`). `Integer.parseInt` takes `+5`, `-5`, Arabic-Indic and other BMP digits (`java::parse_int` now does), rejects spaces and `1000.0`.
- The XML parser is Xerces: a byte order mark or the first bytes choose UTF-8 or UTF-16, then the `encoding` of the declaration (ISO-8859-1, ISO-8859-15, windows-1252, US-ASCII work; a UTF-8 BOM before ISO-8859-1 is skipped; a UTF-16 stream declaring UTF-8 fails; an unknown name, bytes that are not valid in the encoding, `version="2.0"`/`"1.2"`, a control character, two roots or text after the root fail; `"1.1"` is fine; entities of an internal DTD expand; `&nbsp;` is an error). The port decodes the same way (`decode_xml`) and reads the result with `pz_xml_util`.
- Only a text that starts with `${t:` (after `trim`, any case) is looked at, and the pattern `\$\{t:([^}]+)\}` is case-sensitive, so `${T:4}` is left in the text. The number is lower-cased and trimmed before `Float.parseFloat`: `NaN` and `Infinity` become `nan` and `infinity` and fail, `1e2`, `1.5f`, `1d`, padded numbers and hex floats parse. A failed parse removes the tag and leaves the air time -1; a parsed value is the line's air time and the text gets the prefix `[cdt=<Float.toString>]` only when it is >= 0 (`java::parse_float` reads hex floats now: one rounding, ties to even, compared on 28 literals).

Ported: `zombie.radio.ZomboidRadio` (`Init`, `Load`, `Save`, `UpdateScripts`, `update`, `PlayerListensChannel`, `SendTransmission` without devices, `scrambleString`, `computerize`, `getRandomBzztFzzt`, `getRandomFrequency`, the name tables, `ObfuscateChannelCheck`, `checkGameModeSpecificStart`), `RadioScriptManager`, `RadioChannel` (with `DynamicRadioChannel`), `RadioScript` (with `ExitOption`), `RadioBroadCast`, `RadioLine`, `RadioData` (`fetchAllRadioData` for the vanilla folder, `ReadFile`, every `load*`), `RadioTranslationData`, `ChannelCategory`, the time stamp arithmetic of `RadioAPI`; in `java.rs`: `parse_int` digits of every script, hex floats, the simple case maps; in `java_chars.rs`: `is_letter`, `digit10`, `to_lower_char`, `to_upper_char`; `Translator::radio_data_mut`.

The Lua side is stood in for, and proved only for the game's Lua: of the `OnLoadRadioScripts` handlers only `media/lua/server/radio/ISDynamicRadio.lua` touches the radio (it registers the `DynamicRadioChannel` "Automated Emergency Broadcast System", uuid `EMRG-711984`, category Emergency, a frequency range 88000..108000 drawn with `getRandomFrequency` on the first run and then kept in `getGameTime():getModData().dynamicRadio`, air counter multiplier 1.0, `AddChannel(channel, false)`); `ISWeatherChannel.lua`'s handler only calls `WeatherChannel.Init()`. `pz-dump radio` passes a Rust closure with that behaviour as `on_load_radio_scripts`; the probe resets the Lua state per scenario by reflection, so the five scenarios (`reset`, 100400, 93200 taken, 5 out of range, none) compare the real Lua with the closure. A mod's handler is not covered.

UNKNOWN / not ported:
- Single player and client: the harness is a dedicated server (`GameServer.server`), so `getGameMode()` is `Server`; the `SinglePlayer` and `Client` branches (device wake-up in `UpdateScripts`, the player-speech loop of `update`, `GameClient.sendRadioServerDataRequest`, `LouisvilleObfuscationCheck`, which is a no-op on a server) are not compared.
- Devices: `DeviceData` and `WaveSignalDevice` lookups (`RegisterDevice`, `DistributeTransmission`, `DistributeToPlayer`, `doDeviceRangeDistortion`) are not compared (written later, see "Radios and televisions that play"; the server has no device; the oracle sees a transmission only through the Rand draws of its scrambling), nor `RecordedMedia.init`/`save`, `StorySoundManager`, `FreqListEntry`, and the network (`GameServer.sendIsoWaveSignal` and `sendRadioPostSilence` loop over no connection; `WriteRadioServerDataPacket`).
- Mods (`RadioData.fetchRadioData` over mod folders), the community translation files of `loadRadioScripts` (language other than EN with content translations enabled; `currentTranslation` is read by `checkForTranslation`, which nothing calls, so the output would not change), `getTranslatorNames` and the order of several `media/radio/*.xml` files (the port sorts the names; the game has one file, so `File.list` order is unobserved).
- XML decoding: only the encodings listed above; any other JDK charset name (the original accepts many) fails in the port, UNKNOWN; XML features beyond those in the crafted files (external entities, namespaces) are unmeasured.
- The Unicode tables of `Character.isLetter` come from the JDK that runs the oracle here (`java` 27.0.1); the game's own JRE (25) may differ for characters added in Unicode 17 (UNKNOWN). `String.toLowerCase`/`toUpperCase` (full mappings) are untouched.
- The probe sets weather interference through the weather period's fields, the time of day, nights and the multiplier through `GameTime`'s fields; `GameTime.getMultiplier` is computed in the port for a server that is not fast-forwarding (`multiplier * fps * bias * perObject * slomo * 0.8F`, compared on 7 values).

## Save files by direct port (2026-11-16)
E53 measured which files the original game writes into a save folder and which of them its loaders read, against what was already compared, then ported the loaders that have decompiled Java and proved each against the ORIGINAL loader inside the booted server (`ServerHarness`: a headless dedicated server on the pinned jar, a fresh scratch cache and save folder; the probe copies the player's real file in, or writes one with the ORIGINAL writer, calls the original loader and prints the state it leaves; `pz-dump` prints the same from the port). The real data is the isolated profile's save (`profile/Saves/Sandbox/2026-11-07_22-34-13`, world version 249). Every hand-made or writer-made input is committed under `tests/<format>_crafted/` (tiny, none is game data) and read by the Rust side by file name. Loaders swallow exceptions (`ExceptionLogger`), so what is compared is the state left after a failure too: a table, a symbol list or a chunk list keeps what was read before the failing element.

| Format (file in the save) | Original loader (writer) | Status | Case (`sh tools/oracle.sh <case>`) |
|---|---|---|---|
| Global object systems `gos_<name>.bin` (5 real files: farming 10464 bytes, campfire, feedingTrough, rainbarrel, trap) | `SGlobalObjectSystem.load` (`save`), `KahluaTable.load`, `SGlobalObjects` lookup | compared: the real files, a file the original writer makes (tables of every type, NaN and infinities, unicode, extreme and out-of-map coordinates), hand-made headers and payloads, the writer file cut at every length | `gos` (1186 lines) |
| `map_worldgen.bin` | `WorldGenParams.load` (`save`) | compared (real, writer, hand-made, every cut) | `savemeta` (873 lines) |
| `map_symbols.bin` | `MapItem.LoadWorldMap` / `WorldMapSymbols.load` (`SaveWorldMap`) | compared | `savemeta` |
| `statistics.bin` | `StatisticsManager.load` (`save`), with the achievements the values unlock | compared | `savemeta` |
| `metadata.bin` | `MetaTracker.load` body: `Helicopter.load`, `AmbientStreamManager.load` (`save`); the class's own `load()` runs on the real file | compared (the dedicated server's helicopter branch; the single-player branch of `Helicopter.load` is not ported) | `savemeta` |
| `map_visited.bin` (4,016,044 bytes) | `WorldMapVisited.getInstance` load, legacy format included (`save`) | compared: real file, files made by the original's own mutators and `save()` (the port re-applies the same commands and writes the same hash), hand-made headers, short and long bodies, `MapAllKnown` | `visited` (80 lines) |
| `isoregiondata/datachunk_*.bin`, `RegionHeader.bin` (40 chunks) | `IsoRegionWorker.loadSaveMap`, `JobChunkUpdate.addChunkFromFile`/`readChunksPacket`, `DataChunk.load`, `DataRoot` lookups (`JobChunkUpdate.saveChunksToDisk`) | compared (the saved flags); the regions derived from them are not ported (below) | `isoregion` (151 lines) |
| `erosion.ini` | `ErosionConfig.readFile` (`writeFile`) | compared: real file and 41 hand-made files | `erosionini` (3655 lines) |
| `map_ver.bin`, the `GMTM` header of `map_t.bin` | `IsoWorld.readWorldVersion`, the `map_ver.bin` read of `IsoWorld.init`, `GameWindow.ReadString(DataInputStream)` (`GameWindow.save`) | compared; the new-game `map_ver.bin` writer is also compared for five map names | `mapver` (40 lines), `newgamesave` (5 lines) |
| `map_t.bin` body (GameTime), `map_sand.bin`, `map_meta.bin`, `map_zone.bin`, `map_basements.bin`, `metagrid/*`, `map_animals.bin`, `z_outfits.bin`, `global_mod_data.bin`, `iTrack.bin`, `fishingData.bin`, `recorded_media.bin`, `WorldDictionary.bin`, `map/<x>/<y>` chunk files, `vehicles.db`, `players.db` | | compared before E53 (the sections below: `gametime`, `sandbox`, `mapmeta`, `mapzone`, `animalzones`, `outfits`, `moddata`, `FishingSaveProbe`, `chunksave`, `worlddictionary`); `DictionaryData.saveToByteBuffer` compared for empty and loaded dictionaries; `WorldDictionary.init` compared with empty load lists; `PlayerDB.SQLPlayerStore.add` with an existing serialized player row; `ObjectIDManager.checkForSaveDataFile(true)` after `clear`; `GameTime.save(DataOutputStream)` plus the single-player climate body for a synthetic new game with no running weather or mod data; `Nutrition.save` and `Fitness.save` with synthetic populated fields | those cases; `newgamesave` (30 lines) |
| `zpop/zpop_*.bin`, `zpop/zpop_ids.bin`, `zpop/zpop_virtual.bin`, `chunkdata/chunkdata_*.bin` | native code (`PZPopMan64`, `MapCollisionData`) | NOT compared, no Java loader exists (below) | none |
| `reanimated.bin` (8 bytes: version 249, 0 zombies) | `ReanimatedPlayers.loadReanimatedPlayers` | NOT compared: it reads `IsoObject.factoryFromFileInput` and `IsoZombie.load`, and `IsoZombie` is not ported; the real file holds no zombie | none |
| `entity_data.bin` (4 bytes: 0 entities) | `GameEntityManager.load` (`MetaEntitySystem.saveMetaEntities`) | NOT compared: needs the entity engine and component loaders; the real file holds no entity | none |
| `radio/data/RADIO_SAVE.txt` (649 bytes, CRLF, 19 channels) | `ZomboidRadio.Load` (`Save`) | compared by E56 (section `Radio data and scripts by direct port`): the real file, 28 hand-made files and files the original's own `Save` wrote, with the channels that `RadioData.xml` creates | `radio` |
| `map.bin` (12 bytes: `IsoCell.save`'s width, height, max height) | written by `GameWindow.save`; no loader in the game (only the legacy `WorldConverter` reads such a file) | nothing to compare | none |
| `mods.txt` | `ActiveModsFile` read/write (E50, section below) | not re-compared here | none |
| `id_manager_data.bin`, `important_area_data.bin` | inline in `IsoWorld.init` (`ObjectIDManager.load`, ...) | NOT compared: not in this save, so there is no real data, and `init` cannot run on the server | none |
| `thumb.png`, `WorldDictionaryLog.lua`, `WorldDictionaryReadable.lua`, `players.db-journal`, `apop/` (empty) | written outputs, never read back by the game | nothing to compare | none |

`sh tools/oracle.sh gos savemeta visited isoregion erosionini mapver` all print `OK`; `chunksave` (90883), `mapmeta` (4926), `moddata` (1338) and `sounds` (160014) stay `OK`. `cargo test -p zomboid-engine --test oracle_hashes` checks the six new sha256 files without Java.

Measured quirks (each is a line of an oracle, and the port reproduces it):
- File loaders read the file into the shared 10 MiB `SliceY.SliceBuffer` and `limit(n)` it. A `GameWindow.ReadString(ByteBuffer)` whose count runs past the limit reads whatever the buffer held beyond the data, so a truncated `map_symbols.bin` symbol string or `gos_*.bin` payload gives a result that depends on the buffer's earlier use. The probes zero the buffer before such loads and the port models it as zeros (`ByteBuffer::wrap_slice_buffer`); a count that passes the buffer's capacity is the original's `IllegalArgumentException: newLimit > capacity: (P > C)` (`StringUTF.load`'s `limit()` call). UNKNOWN: what a real session's stale bytes would be (the live game never starts a load on a zeroed buffer).
- `KahluaTable.load` empties the table first and keeps every entry read before a failure; `WorldMapSymbols.load` appends one symbol at a time and keeps the earlier ones when a later one fails (a bad type or texture string ends the list there).
- `WorldMapVisited`: flags passed to `setFlags`/`clearFlags` are not masked and the unit arithmetic is on signed bytes, so a flag value with bits above the unit's two spills into the higher units of the same byte (or is cut off at the byte's end) exactly as in the original; the legacy format's rows are read through one buffer, so a short row keeps the previous row's tail.
- `IsoRegions`: `DataChunk.load` activates levels from `min(highestZ, 31)` down to 0 (`ensureSquares` ignores 32 and above) but keeps the file's `highestZ` (`hz=32` and `hz=40` print as read); a byte count that is smaller or larger than the flag array fails only past the end of the array (the bytes before it are kept). A chunk file whose length field is 3000 or -4 stops the whole load after the discovery list got its id (`disc=[...]`, no chunk). A header that names chunks without a file makes the original warn and throw `IsoRegionException` ("previously discovered chunks have not been loaded") after the files were queued, and the loaded chunks stay.
- `ErosionConfig.readFile` splits each line with `split("=")`: `a = ` gives two pieces (`"a "` and `" "`), so an empty value fails `Integer.parseInt` (the read stops with false and keeps what was read before), while `a =` gives one piece and is only logged as unknown; `a = 5=` is a valid line (trailing empty pieces are dropped), `a = 1 = 2` is unknown. `debug.enabled` is `Boolean.parseBoolean` (`tRuE` is true, `yes` is false); a UTF-8 BOM in front of a key is not removed by `trim()`, so that key is unknown; invalid UTF-8 inside a value fails the number.
- `IsoWorld.readWorldVersion` reads `map_t.bin`'s `GMTM` magic on a server and `map_ver.bin`'s first int otherwise (-1 for a missing, short or foreign file); `GameWindow.ReadString(DataInputStream)` returns `""` for length 0, throws `RuntimeException` over 65536 and `NegativeArraySizeException` for a negative length (`new StringBuilder(len)`), then reads that many UTF-16 chars.

How the probes get the cases the real save does not have: the gos, savemeta and isoregion writers are the ORIGINAL classes (`SGlobalObjectSystem.save`, `WorldGenParams.save`, `MapItem.SaveWorldMap`, `StatisticsManager.save`, `Helicopter.save`, `JobChunkUpdate.addChunkFromDataChunk` + `saveChunksToDisk`), and `map_visited.bin` is made by the original's own `save()` (4 MB, so only the commands are committed). Probe-side shortcuts that are not the original's code path: `MapVerProbe` switches `GameServer.server` off for the length of one `readWorldVersion` call and repeats the three lines `IsoWorld.init` runs on `map_ver.bin` (`init` cannot run on a server); `IsoRegionProbe` constructs an `IsoRegionWorker` without starting its thread and runs the queued `ChunkUpdate` jobs through `JobChunkUpdate.readChunksPacket` itself, with the job pool emptied and the worker's static 2076 byte buffer zeroed first (a pooled job keeps the stale bytes of an earlier one); the chunk files are handed to the port in file-name order, while the original lists the directory in file-system order (every multi-file scenario loads all files without a failure, and the discovery list is printed sorted).

Ported: `zombie.globalObjects` (`SGlobalObjects`, `SGlobalObjectSystem` load, `GlobalObjectLookup`), `KahluaTable.load` (`load_into`), `zombie.statistics` (`StatisticsManager`, `Statistic`, `StatisticType`, `StatisticCategory`, `Achievement`), `zombie.iso.MetaTracker` (`Helicopter.load` on the server, `Alarm`, `AmbientStreamManager.load`), `WorldGenParams.load`, `WorldMapSymbols.load` and `MapItem.LoadWorldMap`, `WorldMapVisited` (grid, mutators, `save`, `load` with the legacy format), `zombie.iso.areas.isoregion` (`IsoRegions.hash`, `DataChunk`, `DataRoot` select/get, `JobChunkUpdate`, `IsoRegionWorker.loadSaveMap`), `zombie.erosion.ErosionConfig` (fields, `readFile`, `writeFile`), `IsoWorld.readWorldVersion` and the `map_ver.bin` read (`zombie/iso/world_version.rs`). `ByteBuffer` (`java_nio.rs`) now has a capacity and `GameWindow.ReadString(ByteBuffer)`'s behaviour past the limit.

UNKNOWN / not ported:
- `zpop/*` and `chunkdata/*` are written and read by native libraries (`ZombiePopulationManager` has `private static native` methods `n_init`, `n_config`, `n_updateMain`, `n_save`, ... and loads `PZPopMan64`; `MapCollisionData` has `n_init`, `n_chunkUpdateTask`, `n_save`, ... and only hands the sub-folder names `chunkdata` and `zpop` to the native side with `n_setGameState`). The Java side has no loader to port, so this is outside the direct-port method (porting decompiled Java); the formats are not documented anywhere in the Java, and nothing here was attempted on the native side. The real save's `zpop_32_45.bin` (28,280 bytes), `zpop_virtual.bin` (11,830), `zpop_ids.bin` (6) and `chunkdata_32_45.bin` are therefore unchecked.
- Isoregion data derived from the saved flags (`IsoChunkRegion`, `IsoWorldRegion`, `DataRoot.processDirtyChunks`, flood fill and merging) and the network packet forms of the same data are not ported; the `isoregion` case compares the loaded `DataRoot` (levels, flags, square lookups by world coordinate) only. The writers (`JobChunkUpdate.saveChunksToDisk`, `DataChunk.save`) run from the original in the probe (the port's own came later: "Leftovers of the map and the farm"; the probe writes the crafted `RegionHeader.bin` itself, in the format the worker thread writes: version, count, ids), so the case compares only the port's reading of them; `gos` and `savemeta` still compare readers only. The writers that are ported and compared are `WorldMapVisited.save` (equal file hashes), `ErosionConfig.writeFile`'s text (the file I/O around it is not), the `map_ver.bin` part of `GameWindow.save` (equal bytes for five map names), `DictionaryData.saveToByteBuffer` (equal bytes for an empty dictionary and one loaded from the isolated save), `IsoMetaGrid.save` for the synthetic single-player grid described below, and the 209-byte `map_t.bin` from `GameTime.save(DataOutputStream)` with a non-running climate, no mod data table and fixed date, time, helicopter schedule and climate offsets. `newgamesave` compares that full file byte for byte (`RUSTC_WRAPPER="" sh tools/oracle.sh newgamesave` → `OK   newgamesave: 32 lines identical`). The same `newgamesave` run compares `Nutrition.save` and `Fitness.save` buffers for synthetic populated values, including two stiffness keys and all five Fitness collections. Synthetic complete `IsoPlayer.save` blobs with an empty inventory and with two identical plain items are compared; the actual menu character and HashMap key collisions remain UNKNOWN. Active weather, climate mod data and a client save have writers but remain UNKNOWN by oracle. `WorldDictionary.init` with empty script, erosion and XUI lists now writes `WorldDictionary.bin` and `WorldDictionaryReadable.lua` identically in the headless probe; it writes no log in this empty case. The vanilla item, entity and erosion lists are now registered and their combined 115,385-byte binary is oracle-identical; script/string registers and the full WorldDictionary.init files remain NOT PORTED. The client now writes the partial dictionary and a continuable new-game folder (trace below).
- `newgamesave` also compares all 16,384 bytes of a new `players.db` after the original `PlayerDB.SQLPlayerStore.add` and the Rust writer insert the same row (id 1, world version 249, position/name/death flag and 4,363-byte `data` blob read from the isolated save). The only SQLite library difference before the Rust writer set the original header value was the version number at offsets 98–99: original JDBC SQLite 3.48.0 versus bundled rusqlite SQLite 3.46.0. This verifies the database container and insert for that row, which still uses the source blob; the separate synthetic `IsoPlayer.save` blobs are compared, while byte parity of the actual menu character remains UNKNOWN; the client now writes and reloads a character row (trace below). The same case compares `IsoMetaGrid.save(ByteBuffer)` for a synthetic 2×2 new-world grid, both empty and with one authored room and building plus two user-defined entries that the original excludes. The Rust writer matches those bytes. It has not been checked over the actual loaded map; nonempty safehouse, zone, faction and stash lists have no writer yet, so a complete new-game `map_meta.bin` remains UNKNOWN. `Stats.save(ByteBuffer)` now writes the 24 ordered floats; `sh tools/oracle.sh newgamesave` printed `OK   newgamesave: 23 lines identical` (2026-12-13, Windows), including non-default Hunger/Panic and clamped Boredom/Temperature. The complete new-character player blob remains UNKNOWN.
- `newgamesave` compares the full 41 bytes of a new `id_manager_data.bin` after `ObjectIDManager.clear` and `checkForSaveDataFile(true)`: version 249, four permanent types (Item, Container, DeadBody, Vehicle) with last ID zero. Saving counters after IDs have been allocated is UNKNOWN.
- `newgamesave` now also compares `CharacterTraits.save` for SlowReader, Brave and a repeated SlowReader in insertion order, and `BodyDamage.save` for a newly constructed player with all 17 parts, conditional bandage/infected-wound/splint fields on the left hand, changed cold/pain fields and a full `Thermoregulator.save` node array. `sh tools/oracle.sh newgamesave` printed `OK   newgamesave: 23 lines identical` (2026-12-13, Windows). The complete synthetic `IsoPlayer.save` blob is compared below; a real menu-selected character save remains UNKNOWN.
- The same 23-line diff compares `IsoGameCharacter.XP.save` for a constructed player with nonzero total XP and a single Cooking perk XP/multiplier. Multi-key `HashMap` iteration order, perk-level entries and the complete new-character XP blob remain UNKNOWN.
- `SurvivorDesc.save` is compared with a synthetic name, profession, two extras, one Cooking XP boost and voice. `HumanVisual.save` is compared for the original newly constructed player's visual after fixed colours, hair model, skin texture and non-attached hair, with an `ItemVisual` body entry. The same case now compares `ItemContainer.save` for two empty containers (constructor defaults and changed type, exploration, looted and capacity), `PlayerCraftHistory.save` for zero entries and one UTF-16 recipe key, and `PlayerCheats.save` for zero and two enum flags. `RUSTC_WRAPPER="" sh tools/oracle.sh newgamesave` printed `OK   newgamesave: 32 lines identical` (2026-12-13, Windows). The same case also compares `InventoryItem.saveWithSize` for a plain item with changed uses, condition and favourite, and the full `IsoPlayer.save` blob of a newly constructed player both with an empty inventory and with two identical plain items compressed into one group (32 lines). Clothing and other starting-item subclasses and byte parity of the actual menu-selected character remain UNKNOWN; the client save/load round trip is measured below.
- `Helicopter.load`'s single-player branch, `MetaTracker.save`, `StatisticsManager.save`, `WorldGenParams.save`, `MapItem.SaveWorldMap` and the `gos` writer exist only in the original (they produced the committed inputs).
- (E56 fixed the first part: `java::parse_int` takes the BMP digits of every script and `java::parse_double`/`parse_float` read hex floats, both measured in the `radio` oracle and by unit tests; the E53 cases still print `OK`.) A Java string holding an unpaired surrogate (a `map_ver.bin` map list written with one) comes out of the port with U+FFFD, since a Rust `String` cannot hold it (that case was left out of `mapver`).
- The speed scaling `ErosionMain.initConfig` applies after reading `erosion.ini`, `ErosionConfig`'s network `save`/`load` (`ByteBufferWriter`), and everything that happens to these states after the load.

## Zombie AI states by direct port (2026-11-17)
`sh tools/oracle.sh zombieai` -> `OK   zombieai: 36893 lines identical` (E62: 24 scenarios, 18,365 lines; E65a added the animation root movement, collision and `separate`: `zsq` and 16 moving scenarios; about 3 minutes; `tests/oracle_hashes.rs::zombieai_matches_original`); `actioncontext` (143826 lines), `zombie` (2997), `animsets` (91705) and `climate` (306807) stay identical. `ZombieAiProbe` runs the ORIGINAL `zombie.characters.IsoZombie` AI inside the booted dedicated-server harness: one zombie on the square (8280, 11670, 0) (seeded as `zombie`/`actioncontext` do) and a player stand-in at (8280.5 + dx, 11670.5 + dy), ticked as the world ticks its objects (`preupdate(); update(); postupdate();`). Scenario `zai:<seed>:<ticks>:<dx>:<dy>:<force|none>`; `force` sets `setTarget(player)` and `timeSinceSeenFlesh = 0` before every tick, `none` leaves the zombie without a target. Per tick it prints the draws of the global `Rand`, the ActionContext state and children, the AI state (`getCurrentState().getClass().getSimpleName()`), position (`Float.toString`), direction, forward vector, look angle, health, target, the player's health, the path behaviour's goal and 40 animation variables (the ones the states and transitions read, including the `AnimationPlayer` angles and twists, `previousState`, `bStopLunging`, `distanceToTarget`, the ragdoll getters); before the first tick it prints all 164 game variables of the zombie (`VAR name Type value`).

How the original zombie AI runs headless (decided by measurement; the decision for E57/E60 was left open): (1) a standalone state without the server harness was not tried (the zombie needs `SandboxOptions`, the AnimSets, `ScriptManager` and the world's squares the harness already boots). (2) The dedicated-server harness with `GameServer.server = false` from before the zombie is constructed until the scenario ends works and is the recipe: on a dedicated server every `IsoZombie.setVariable` overload is a no-op (E60: `getGameVariables()` = 0, the ActionContext never leaves `idle`), so no transition can fire; with the flag false the zombie registers its 164 variable callbacks (102 Boolean, 35 Float, 24 String, 3 Int; enums are strings), `IsoGameCharacter.updateAnimationTimeDelta`/`postUpdateInternal` take the client paths (the animation updates every 5th tick, so the first animation frame and the first state change are on tick 5), `IsoCell.getGridSquare` goes through an `IsoChunkMap` (built over chunks 1034..1035 x 1458..1459 around the player, `numPlayers` 1) and `IsoZombie.update` needs `ServerLOS.init()` (without it a NullPointerException as soon as a target is set). The player stand-in is an `IsoPlayer` made BEFORE the RNG is seeded (its construction draws are not in the zombie's sequence) with `IsoCamera.setCameraCharacter`, `IsoMovingObject.setIDCount(0)` first (the player is object 1, the zombie object 2: `WalkTowardState` reads `getID()`), and the options and `GameServer.server` restored after each scenario.

Ported (`crates/zomboid-engine/src/zombie/ai/states/`, `zombie/characters/iso_zombie_sp.rs`, `zombie/ai/walking_on_the_spot.rs`; every fn opens with the Java class and method it follows): `ZombieIdleState` extended (the wander test also counts the player's square; `IsoGameCharacter.pathToAux` with `PolygonalMap2.lineClearCollide` sets `bPathfind` or `bMoving` in single-player), `PathFindState` (`enter`/`execute`/`exit`), `LungeState`, `AttackState` (`enter`, `execute`, `exit`, `animEvent` for `SetAttackOutcome`), `ZombieFaceTargetState`, `WalkTowardState` (`enter`, `execute` for a zombie without a target, `exit`), `WalkingOnTheSpot`; the single-player zombie in `iso_zombie_sp.rs` (the 164-slot variable table, read lazily as the original's callback slots are, through `IAnimationVariableSource` views for the ActionContext and the animator; `updateInternal`/`postUpdateInternal`/`postUpdateAnimating` with the order of the draws; `StateMachine.changeRootState`, `StateMachineComponent.actionStateChanged`; `bAttack`, `blunge`, `bstoplunging`, `isFacingTarget`, `distancetotarget`, `turndirection`, the turning flags and `setTurningAround` with the `Turn180Started`/`Turn180TargetChanged` global anim events; the `Footstep` anim event); `AnimationPlayer` angles (`updateForwardDirection`, `setTargetDirection`, `DoAngles` twist, `getLookAngle`; the bones and poses are not ported); `PathFindBehavior2.update` up to the point a path is found; `LineClearCollideMain` (`isNotClearOld`, `canStandAtOld`, `supercover` over the squares); `IsoGridSquare.isDoorTo`/`isSomethingTo`; `PZMath.degToRad`/`radToDeg`/`getClosestAngle`.

The 24 scenarios (all in `tools/oracle.sh`): attack range (`zai:<seed>:60..200:0.6:0:force`, 5 seeds): idle until tick 5, then `AttackState` (`ctx=attack`, `AttackType` bite from the next tick) for 5 ticks, back to `ZombieIdleState` on tick 10, again attack on tick 15, and so on with a period of 10 (`canSeeTarget` stays false headless, so the zombie's own `bAttack` transition keeps dropping out); a target at 0.6 to the south, north or west faces it first (`ctx=face-target`, `ZombieFaceTargetState`, `faceThisObject` every tick, the twist going to its limit of 15 degrees and `isTurningAround` raising the `Turn180Started` global anim event); a target at 0.6 to the south-east and targets at 2 to 3 squares east, south, west, north (9 ticks: idle, then `LungeState` from tick 5); forced targets that cannot be lunged at (`-1,-1` and `-2,+2`: behind a wall to the west, `lineClearCollide` blocked; `5,5`: farther than 3.5; 60 ticks): `bLunge` false and `ZombieIdleState` only, 3 draws on tick 5 (the idle state's own); no target for 1,389 to 2,269 ticks (seeds 12345, 7, 2, 12, 3, 1, 9): the wander event at a seed-dependent tick (none within 2,000 ticks for seed 7) sets `goal=Location`, then `pathToAux`: a clear line sets `bMoving=true`, `bPathfind=false` and the state becomes `WalkTowardState` on the next animation frame, a tick that is a multiple of 5 (seeds 3, 1, 9: ticks 1385, 2265, 1770; these three E62 scenarios end 4 ticks later, before the first deferred movement; E65a runs the same walks on for 3,000 ticks), a blocked one sets `bPathfind=true` and the state becomes `PathFindState` (seeds 12345, 2, 12: ticks 1635, 1310, 1980), where it stays: the finder's progress never leaves `notyetfound`, 2 draws per tick (`Rand.Next(1000)` of the animation frame increase and `damageSheetRope` `Rand.Next(30)`). No scenario includes the zombie's deferred movement (see UNKNOWN), so `x`/`y` are compared exactly as the original prints them.

Measured on the way (each a line of the oracle): the first animation update frame is tick 5 and the `AnimationPlayer` is made there (angle 0, `maxTwist` 15 degrees); `getLookAngle` is the animation player's `angle + twist` once it exists and the forward direction's angle before; `isBoneTransformsNeedFirstFrame` stays true headless so `animAngle` equals `angle`; reading `numtwistbones`, `grappleanim`, `anygrappleanim`, `canragdoll`, `isupright`, `isonback` or `useragdollvehiclecollision` creates the animation player (the probe prints `?` before tick 5 and reads them afterwards: 5 twist bones, `canRagdoll` true for a zombie in a state, the others false); `bMovingNetwork` is a constant true; `GameServer.server` false changes nothing in the construction's 22 draws.

NOT PORTED / UNKNOWN (each is an `Err` where the original would run it on state this port can reach, never a guessed value): (E65a ported the deferred root movement, the collision passes and `separate()` for the player stand-in: see the next paragraph), `ensureOnTile`, `RespondToSound` (assumed: no world sound exists), `ZombieGroupManager.update` for a lone zombie, `tryThump` (the feeler is the zombie's own square), vehicles, doors and windows on the line, stairs and sloped squares (`Err`), `OnZombieUpdate` and `OnAIStateChange` Lua handlers, `NetworkZombieAI.extraUpdate`/`mindSync`, `ParameterZombieState` audio, `canSeeTarget` (the squares' `couldSee` is never computed headless: always false), `IsoZombie.spotted` (it never acquires a target headless: no scenario sets one without `force`), a found path (`PathFindState` never completes headless; the port returns `Err` for `Found`/`Failed`/`Succeeded`), `WalkTowardState` with a target (E65h ported the arrival within 0.25 of the path target), a sprinter's slow factor on the player (`Err`; E65h ported the defence test and the bite), the crawler variants, `lastTargetSeenX` paths.

E65a, deferred (animation root) movement, collision and `separate` (2026-11-18; `zombieai` 36,893 lines identical, `zombie` 2,997, `body` 738, `animsets` 91,705, `climate` 306,807 unchanged). The chain is ported literally: every 5th tick the animation frame (dt 5/60) runs `AnimationTrack.updateDeferredValues` (the deferred bone `Translation_Data`, axis Y: the movement is `(x, -z)` of the key frames, counter-rotated by the track's rotation when `useDeferredRotation`), `AnimationPlayer.calculateDeferredMovementAccumInternal` blends the live track entries (sorted by layer, priority and weight, from the top down until the remaining weight is at most 0.001; `applyRotationToDeferredMovement` with `renderedAngle = angle + PI / 2`; times the `MotionScale` of `media/AnimSets/Defaults.xml`, read from the file), the next animation-updating `IsoZombie.update` takes it in `IsoGameCharacter.doDeferredMovement` (`getDeferredMovement(result, true)`, the `WalkTowardState` clamp to the path target) into `IsoZombie.moveUnmodded`, and `IsoMovingObject.postupdate` turns `nextX/nextY` into the position (the two `DoCollide` passes with the favoured axis alternating from tick to tick, the second pass after a collision with `len`/`lnx`/`lny`, `getGlobalMovementMod`, `setX/setY`, `doStairs`, `handleSlopedSurface`, `findCurrentGridSquare`, `snapZ`) before `postUpdateAnimating`. The key frames come from the game's own clips (E59: `native::assimp::import_file` plus `ProcessedAiScene::process` with `LoadMode::AnimationOnly`, skinned to the Human animation skeleton; the `AnimationClips` table by name from `anims_X/{Bob,Kate,Zombie}`), `fdlibm` `cos/sin` for `Vector2.rotate`, the `HelperFunctions` quaternion angles and slerp. Measured on the way: (1) collision reads each square's STORED `collideMatrix`: `IsoChunk.loadInWorldStreamerThread` computes it with a `ChunkGetter` that knows only the chunk's own squares, so every bit that points over a chunk border stays blocked (the initial 134217727), and the main-thread border recalculation (`IsoChunk` lines 2735-2835) never runs in the probe: a zombie lunging south at the player stops at `y = 11671.573` in front of the border `y = 11672` between chunks 1458 and 1459; `zsq` prints the collide, path and vision matrices of every square of the four chunks (340 lines) and Rust and Java agree byte for byte; (2) `separate()` (the player stand-in on the zombie's square or on a square of its `nav`, which `doGridNav` linked within the chunk, not blocked: `len < width + width` pushes `nextX/nextY` away by `(twidth - len) / 8`; `isPushableForSeparate` is false in `AttackState` and `ZombieFaceTargetState`) matches at contact in the same chunk (`zai:10:300:0.3:0.3:force`) and across the chunk border (`zai:6:300:-0.7:0:force`); (3) `getGlobalMovementMod` sets `RenderEffectType.Vegetation_Rustle` on the trees and bushes of the zombie's square and of the feeler square (`isBush`: sprite tileset `f_bushes_1` or the property `Bush`), and with no effect set yet `ObjectRenderEffects.getNew` draws `Rand.Next(45.0F, 60.0F)` once per object (single-player: `GameServer.server` is false); the headless world never updates the object, so the effect stays and a bush draws once per run (`zai:1:200:0:2.0:force`: one extra draw on tick 180); (4) `WalkTowardState.isMoving` is true, so a walking zombie whose target twist passes one degree starts the turning flags (`isBehaviourMoving`; found by `zai:9:3000:3.0:0:none`, tick 1815); (5) the probe leaked state between the scenarios of one JVM (the zombie stayed in the `getMovingObjects()` list of every square it left, a ghost that pushed the next zombie by `separate`; a rustled bush kept its effect): the probe now removes both after every scenario (an artifact of the oracle, not of the game). Proof (registered): `zsq`, twelve forced scenarios (`zai:12345:200:2.0:0:force`, `zai:1|2|3:200`, `zai:4|5:300`, `zai:12345:400:5.0:5.0`, `zai:6:300:-0.7:0`, `zai:7:300:0.45:0.2`, `zai:10:400:1.0:1.0`, `zai:13:400:4.0:-3.0`, `zai:10:300:0.3:0.3`: lunge, attack, the push after it, contact, the stall at the chunk border) and four 3,000-tick wander walks with turns (`zai:3|1|9|2:3000:3.0:0:none`); 12 more scenarios (seeds 6 to 13, other directions, `zai:12:3000`, `zai:12345:3000`, `zai:11:300:-1.0:-1.0:force`) were compared in a scratch run and match. NOT PORTED (each an `Err` where the original would run it): a collision whose squares carry a hoppable, collide, window or door flag (`checkBreakHoppable`, `checkHitHoppable`, `checkBreakBendableFence`, `climbOverFence`, `Collided`'s Lua event, `testCollideSpecialObjects`), a crawling zombie, stairs and sloped surfaces, `virtualizeZombie` (a zombie leaving the loaded area on a path), a zombie without a square, `doTreeNoises` (only collects the square for the tree sound manager, no state the oracle reads), the `OnCharacterCollide` Lua event (no handler exists in `media/lua`), `separate` against anything but the player stand-in (no second moving object exists), a vehicle (`PolygonalMap2.resolveCollision` returns the position it is given without one).

E65b, the melee hit, StaggerBackState, ZombieFallDownState, ZombieOnGroundState, ZombieGetUpState (2026-11-20; `sh tools/oracle.sh zombiehit` -> `OK   zombiehit: 16678 lines identical`, 44 scenarios, about 2 minutes; `tests/oracle_hashes.rs::zombiehit_matches_original`; `zombieai`, `zombie`, `actioncontext`, `body`, `animsets`, `climate` unchanged, see PORT.md). `ZombieAiProbe` takes `hit<N>[,<M>...][@<weapon>[@<damage split>[@c]]]` as the mode (default weapon `Base.BaseballBat`, split 1.0, `c` = the wielder's critical hit flag): like `force`, and at those ticks the player stand-in hits the zombie through the REAL `IsoZombie.Hit(weapon, wielder, damageSplit, false, 1.0f, false)` (the item is made by `InventoryItemFactory.CreateItem` first, as the game does when a weapon is equipped: its draws come before the hit's). Ported literally (`zombie/characters/iso_zombie_hit.rs`, `iso_zombie_fall.rs`, `iso_zombie_states.rs`): `IsoZombie.Hit` (the `hitTime` damage scaling of repeated hits, `staggerTimeMod`, the AI state test that sends a zombie in `AttackState`/`LungeState` within 0.9 to `StaggerBackState`), `IsoGameCharacter.Hit`/`calculateHitDirection`/`processHitDamage` (every modifier, in order, with `int`/`float` widths), `hitConsequences` (`applyGlobalDamageReductionMultipliers` 0.15, `applyDamage`, `splatBlood(2, 0.2F)` for weapons with `splatBloodOnNoDeath`, the `wasHit` event, `CombatManager.processHit`/`calculateShotDirection`/`applyBlood` and the wall/floor splat draws, `setTarget`, `setKnockedDown(critical || onFloor)`, `shouldBecomeCrawler`'s `NextBool(30)`), `StaggerBackState`, `ZombieFallDownState`, `ZombieOnGroundState` (the reanimate timer `Rand.Next(60) + 30`, `isBeingSteppedOn`), `ZombieGetUpState`, the anim events `FallOnFront`, `SetOnFloor`, `SetKnockedDown`, `IsAlmostUp`, `PlaySound`. Measured on the way (each a line of the oracle): (1) a hit's draws come in this order: the item creation (`Next(MAX_INT)` for the id, `Next(n)` of `synchWithVisual` for a weapon with a model list, `Next(2146250223)`), body part `Next(2)`, `NextBool(7)`, `NextBool(3)` on a critical hit, the splat draws of an axe or knife, `usePhysicHitReaction`'s `nextFloat`, `calculateShotDirection` `Next(9)`/`Next(4)`, `applyBlood` `Next(6)`, `shouldBecomeCrawler`, then the tick's own draws; (2) `IsoZombie.setEatBodyTarget(null, false)` evaluates `Rand.Next(0.64F, 0.96F)` for its `eatSpeed` argument whatever the target is: one `nextFloat` when `ZombieFallDownState` and `ZombieOnGroundState` are entered; (3) the `PlaySound` anim event (`BodyHitGround` at 50% of every fall-down clip) draws `Rand.Next(clips.size())` in `GameSound.getRandomClip` (`BodyHitGround` has one clip, so `nextInt(1)`; `GameSounds.getSound` makes a one-clip sound for a name no script has; `addSound` draws nothing); it reads the port's own `GameSounds` (E64's scripts); (4) the player stand-in answers the hit chain with `getShovingMod` 0.75, no traits, endurance 1, `knockbackAttackMod` 1, weapon level 0, not shoving, not aiming at the floor, forward (-1, 0), empty hands (a two-handed weapon gets the 0.5 one-handed penalty); (5) a plain hit of a zombie in `AttackState`/`LungeState` within reach: `StaggerBackState` for 20..30 ticks of `stateEventDelayTimer`, then `ZombieIdleState`, `LungeState`, `AttackState` again; a critical hit: `staggerback-knockeddown` (close range) or `lunge` -> `falldown` (`ZombieFallDownState`, tick 20) -> `onground` (`ZombieOnGroundState`, tick 105: the clip's `SetOnFloor`) -> `getup-fromOnBack`/`FromOnFront` once `reanimateTimer` (30..89 ticks, counted down by the 30 fps multiplier) is spent; (6) in the headless world the animation player has a valid pose: the original restarts the reanimate timer (a `Next(60)` draw at tick 189 of the player-0.5-away scenario) because `isBeingSteppedOn` finds the player stand-in standing on the lying zombie (`PZ_RANDTRACE`: the draw is `ZombieOnGroundState.execute` -> `startReanimateTimer`). The scenarios: 20 plain hits (bat, axe, knife, pipe, bare hands, seeds 11 and 12, the player 2.0 and 0.5 away, 150 ticks), 5 critical hits (200 ticks), 6 critical hits that run on to the get-up (400 ticks, player 3.0 or (4, -3) away), 8 hits from other directions (north, west, south, south-east, north-west, close range, a hit with 25 ticks of delay) and 5 with repeated hits (2 to 5 hits, a damage split of 0.5). UNKNOWN / not ported (each an `Err`, never a guessed value): (the kill is ported since E65c, see the next paragraph) `ZombieEatBodyState` (it needs a second zombie to find the corpse; `setEatBodyTarget` with a target); `isBeingSteppedOn` while the player stand-in is within 1.92 of a lying zombie (it tests the world positions of the spine, calf and head bones: `Model.boneToWorldCoords` needs the animation player's bone pose, `AnimationPlayer.Update` beyond the track times is not ported; the 0.5-away scenarios therefore stop before the reanimate timer runs out, `zai:47:180`); the conversion to a crawler (`shouldBecomeCrawler` is drawn; when it is true `ZombieOnGroundState` returns `Err`: stage 3), a Sharpness other than 1.0, ranged and explosive weapons (the ballistics path), a shove, traits and perks of the wielder, the `OnHitZombie` Lua handler's visual damage, the `IsoWallBloodSplat` objects (their draws are reproduced, the objects are not kept), `ThumpState` (`IsoThumpable`), `ClimbOverFenceState`, `BumpedState` and the other states: no scenario so far reaches them.

E65c, the kill (2026-11-25; `sh tools/oracle.sh zombiekill` -> `OK   zombiekill: 9785 lines identical`, 24 scenarios; `tests/oracle_hashes.rs::zombiekill_matches_original`; `zombiehit`, `zombieai` unchanged). A melee hit that takes the health to 0 or less (`Base.BaseballBat`/`Axe`/`HuntingKnife`/`LeadPipe`/bare hands at damage split 100, plain and critical, from four directions and 0.5 to 4 away, and a bat hitting every 40 ticks until the zombie dies) is ported literally in `zombie/characters/iso_zombie_kill.rs`: `IsoGameCharacter.Kill`, `IsoZombie.onKilled`, `DoDeath`, `doDeathSplatterAndSounds` (`playDeadSound` -> `HeadSmash` clip draw; with BloodLevel 3 the `SplatNumber` of the weapon (script, default 2) wall splats of `splatBlood(3, 0.3)`, `splatBloodFloorBig`'s `Rand.Next(20)`, the `BloodSplatter` clip draw, the `IsoZombieGiblets` constructors' draws (`Next(4000)` twice and `Next(3)` each) for the head, `4 x Next(3)`, `6 x Next(0)` and the eye), then `die()` (from `ZombieOnGroundState.enter`/`execute`) -> `becomeCorpse` -> `IsoDeadBody(died)`: the `CORPSE T <tick> ...` line compares position, square, the angle (`getAnimAngleRadians` is the forward direction's angle in the headless world), forward direction, fall on front, sex, flags, `zombieRotStageAtDeath` and the empty item counts. Measured on the way: (1) the kill hit tick makes 43 draws for a bat and 63 for a critical axe hit, all in the order the port has them; (2) the action context goes `falldown` on the hit tick (the `IsoDeadBody` is made on tick 105 when `onground` starts, inside `postUpdateAnimating`'s `actionContext.update`): the constructor's `removeFromWorld(); removeFromSquare()` leaves the zombie without a square until the next `IsoMovingObject.postupdate`, so on the corpse's tick `getCurrentSquare() != null` skips the advanced animator update (its `startLiveNodeTracks` draw comes five ticks later), and the next tick's `IsoGameCharacter.updateInternal` (`if (current != null)`) does not run: `stateEventDelayTimer` is not counted down once; (3) `HumanVisual.copyFrom` calls `getSkinTexture()` on the zombie, which picks `zombieRotStage` 1 with an `OutfitRNG.Next(100)` draw (stage 1 is certain on world day 0; UNKNOWN for later days). UNKNOWN / not ported (each an `Err`): a dead zombie no hit killed (`die()` calling `Kill(getAttackedBy())`), a long blade weapon (`isKilledBySlicingWeapon` reads the wielder's attacking weapon), a crawling zombie's corpse, `DoZombieInventory` (the harness zombie wears nothing), the corpse's `deathTime`, save and the Lua events `OnZombieDead`/`OnDeadBodySpawn` (no handler draws or changes anything measured), the radial splash of bare hands on a lying zombie and the other values of BloodLevel (the code follows the Java, only level 3 is measured).
E65d, `isBeingSteppedOn` (2026-11-26; `sh tools/oracle.sh zombiestep` -> `OK   zombiestep: 4484 lines identical`; `tests/oracle_hashes.rs::zombiestep_matches_original`; `zombiehit`, `zombiekill`, `zombieai` unchanged). `IsoGameCharacter.isBeingSteppedOn` and `ZombieOnGroundState.isCharacterStandingOnOther`/`DoCollisionBoneCheck` are ported literally (`zombie/characters/iso_zombie_fall.rs`): the 3x3 squares around the lying zombie, the spine (0.32), calf (0.18) and head (0.28) bones against the stander's position plus forward * 0.3 * delta, delta 0.1..1.0. Measured by reading and then by the oracle: the headless animation player never poses its bones (`IsoGameCharacter.updateAnimPlayer` sets `updateBones = false`, so `AnimationPlayer.updateInternal` only runs `updateAnimation_NonVisualOnly`; `modelTransforms` stay identity and `boneTransformsNeedFirstFrame` stays true), so `Model.boneToWorldCoords` gives every bone the zombie's own position; no skeleton pose port is needed for this and none is claimed (a bone pose of a zombie with a model slot, i.e. the real game's rendered zombie, is UNKNOWN). The same fact is why the corpse's `angle` (`getAnimAngleRadians`) is the forward direction's angle. 7 scenarios up to 500 ticks (player 0.2 to 0.9 away from a lying zombie: the reanimate timer restart, the get-up, repeated cycles) are identical; the former `Err` for a player within 1.92 of a lying zombie is gone.
E65e, crawlers (2026-12-01; `sh tools/oracle.sh zombiecrawl` -> `OK   zombiecrawl: 6825 lines identical`, 6 scenarios up to 3,400 ticks; `sh tools/oracle.sh zombiecrawlmove` -> `OK   zombiecrawlmove: 13376 lines identical`, 5 scenarios; `tests/oracle_hashes.rs::zombiecrawl_matches_original` and `zombiecrawlmove_matches_original`; `zombieai`, `zombiehit`, `zombiekill`, `zombiestep` unchanged). Ported literally: the conversion (`shouldBecomeCrawler`'s true branch: `ZombieOnGroundState.execute` -> `setCrawler`, `setCanWalk(false)`, `setReanimate(true)`, `setBecomeCrawler(false)`), `IsoZombie.updateInternal`'s switch to the `zombie-crawler` action group and animation set (`OnAnimDataChanged(false)`, `initializeStates`' crawler AI state table, `ActionContext.setGroup`), `ZombieReanimateState`, `CrawlingZombieTurnState` (and no `ensureOnTile`/sheet rope/separate while it turns), the `turndirection` variable, `WalkTowardState` for a crawler with the player as target (`PathFindBehavior2.pathToCharacter`) and its collision branch (`isPathClear`, `pathToLocation`), `getShouldAttack` of a crawler (Manhattan distance under 1.3), the `crawlertype` int variable (0: nothing ported writes it), no random draw while a crawler waits for a path, and the crawler's corpse (`crawling`, `fallOnFront` unless it is reanimating). The scenarios reach the conversion with the flag `k` (both sides set `becomeCrawler` before the first hit); one scenario (seed 351) draws it itself (`NextBool(30)`). Measured: the zombie crawls from x 8280.73 toward the player until it reaches `AttackState` (seed 301), turns toward a player behind it, collides with a wall and asks for a path, and a killed crawler leaves a corpse with `crawling=true`. UNKNOWN / not ported (each an `Err` unless said): a found path (the headless harness never completes a request, so a crawler in `PathFindState` only waits), `AttackState`'s defence test (a crawler's attack stops the run there, as an upright zombie's does), `ZombieGetUpFromCrawlState` (reached only from `pathfind`/`walktoward` with `bGetUpFromCrawl`), `ThumpState`, a crawler against a fence, window or door edge, re-entering `WalkTowardState` after a collision (`IGNORE_TIME` is the wall clock), `ZombieRagdollOnGroundState`, a fake dead or reanimated-player zombie.

E65f, thumping (2026-12-01; `sh tools/oracle.sh zombiethump` -> `OK   zombiethump: 22407 lines identical`, 13 scenarios up to 3,300 ticks; `tests/oracle_hashes.rs::zombiethump_matches_original`; `zombie`, `zombieai`, `zombiehit`, `zombiekill`, `zombiestep`, `zombiecrawl`, `zombiecrawlmove`, `actioncontext`, `animsets`, `body`, `pathsearch`, `chunkobjects`, `chunksave`, `collide`, `specialcollide`, `erosion` unchanged). Ported literally: `ThumpState` (enter's `ThumpType` draw, the thump events counted from the animation track, facing and sliding off the edge, `timeThumping`, the thump flag and condition, the end of the state, exit's `thumpTimer`), `IsoZombie.collideWith`/`tryThump` for a door or window, `IsoWindow.Thump` up to the smash (`smashWindow`, its sound draw, the broken glass), `IsoGameCharacter.climbThroughWindow` as far as its event, `IsoDoor.Thump` with `getSurroundingThumpers` and the extra damage at lore Strength 1, the render effect draw of each door thump, `IsoDoor.destroy` (the break sound, the planks or material drops, doorknob and hinges with their draws, the removal and `RecalcAllWithNeighbours`), and plank barricades (`getThumpableFor` of a window and a door from either side, `IsoBarricade.Thump`/`Damage`/`chooseSprite`, the plank break sound, removal, `canClimbThrough` false while barricaded, the 0.47 distance from the edge; `hasBlockedWindow` counts a barricaded window as blocked). Compared per tick: the zombie, the object's health/destroyed/sprite/index, the thump fields, the barricade's planks, and at the end the collide/path/vision matrices and object classes of the 25 squares around. Measured: a map window has health 50 and breaks on the 17th thump of a strength 3 zombie, after which `EventClimbWindow` has no transition in the thump state and the zombie goes idle; a map door has health 500 and takes no damage from a lone zombie; with 20 zombies standing within 1.5 a Strength 1 zombie takes 45 off per thump and breaks it at tick 1835; the thump interval follows the animation (75 to 160 ticks in the scenarios); with the window smashed in front of a barricade on the far side the barricade becomes the thumpable but the state ends (the window itself is the invalid target). Forced the same way on both sides (each scenario says so): the thump target (`thump=`), or a walk to a sound with the path finder's turn switched off (`walk=`; the headless harness never completes a path, so no unforced approach to a door or window was measured), the lore Strength, the standing zombies, the barricade and its planks' health; the probe gives the dropped items an empty texture because the server loads none. One early Java run of the seed 307 scenario counted 5 draws instead of 4 on the smash tick; two reruns and the oracle case counted 4 (cause UNKNOWN). UNKNOWN / not ported (each an `Err`): a zombie whose cognition opens the door or window, climbing a window or hoppable door, window frames, `IsoThumpable` (player-built walls and doors), bent and hoppable fences, metal sheet and metal bar barricades, saved doors and barricades, double and garage doors, the house alarm, attached glass, an invincible window, the lunge at a player behind a broken door, the path to the last seen target. E65g ported the climb through a map window (below).

E65g, climbing and bumps (2026-12-01; `sh tools/oracle.sh zombieclimb` -> `OK   zombieclimb: 10011 lines identical`, 9 scenarios up to 3,300 ticks; `tests/oracle_hashes.rs::zombieclimb_matches_original`; `zombie`, `zombieai`, `zombiehit`, `zombiekill`, `zombiestep`, `zombiecrawl`, `zombiecrawlmove`, `zombiethump`, `actioncontext`, `animsets`, `body`, `pathsearch`, `chunkobjects`, `chunksave`, `collide`, `specialcollide`, `erosion`, `doortoggle` unchanged). Ported literally (`zombie/characters/iso_zombie_climb.rs`): `ClimbOverFenceState` and `ClimbThroughWindowState` for a walking zombie (enter, execute with the slide past the edge, exit, their anim events, `isIgnoreCollide`, `canRagdoll`), `IsoGameCharacter.climbOverFence` and `climbThroughWindow` with the move to the window, `checkHitHoppable`, the window branches of `IsoZombie.collideWith` and `tryThump`, `shouldDoFenceLunge`, `BumpedState` (enter, exit with the path to the target, its anim events), `setBumpType` and `updateZombieTripping`. Measured: a lunging zombie climbs hoppable railings north, south, east and west (squares around 8280,11685 and 8259,11670; the success and lunge outcomes), an open window from both sides, and a window it smashed itself once it lunges again (the idle zombie after the smash does nothing until its target is within 3.5 with a clear line); the thump state and the walk toward a sound have no transition on `EventClimbWindow`, so a zombie walking at the smashed window stays in front of it until the walk ends (compared outside the case, 3714 lines identical). Forced the same way on both sides: the player stand-in is moved behind the obstacle during the lunge (`move=`), a window starts open (`open=1`), the bump type is set as a collision would set it (`bump=`), and the scenario stands on another 2x2 chunk block (`chunks=`). Found on the way: the decompiled text of both climbing states shows `y++` / `x++` where the class file adds `1.1F` (`javap -c`; the port follows the class file); the probe must load a chunk block while `GameServer.server` is still true, else the squares have no objects; the game's arm64 `libjassimp` gives some rotation keys one ulp off its x86-64 build (`Zombie_Idle_LungeTurn90L`, key at 0.2: z -0.25790793 against -0.2579079, compared with `AiSceneProbe` under both), which the server probes (arm64 JVM) pass on to the root rotation: one turning scenario differs from the port in 55 of 869 lines, from tick 15, only in the look and twist angles, and is not in the case. NOT PORTED (each an `Err`): bendable fences (`BentFences`), a crawler thumping a fence or window frame (`checkBreakHoppable`), a sprinter's vault, fences on stairs, falling off a climb, `attackFromWindowsLunge` with the player in reach, resuming a path to a character after a climb, a window frame behind an obstacle, blood from broken glass, a hit on a climbing zombie, hoppable doors, `IsoThumpable` and window frames, sheet ropes, a falling bump, and the sprinter's trip itself: the original picks the ragdoll node `sprinterTripping_RAG` (ragdoll simulation UNKNOWN).
E65h, the end of the attack and eating (2026-12-01; `sh tools/oracle.sh zombieattack` -> `OK   zombieattack: 13025 lines identical`, 11 scenarios up to 3,600 ticks; `tests/oracle_hashes.rs::zombieattack_matches_original`; `zombie` 2997, `zombieai` 36893, `zombiehit` 16678, `zombiekill` 9785, `zombiestep` 4484, `zombiecrawl` 6825, `zombiecrawlmove` 13376, `zombiethump` 22407, `zombieclimb` 10011, `actioncontext` 143826, `animsets` 91705, `body` 738, `pathsearch` 914, `chunkobjects` 1347, `chunksave` 90883, `collide` 1315, `specialcollide` 5112, `erosion` 51097, `doortoggle` unchanged). Ported literally: `AttackState` (the target defence test `testDefense` with `testDotSideEnum`, `isBehind` and `getSurroundingAttackingZombies`, the `AttackCollisionCheck` and `EatBody` events, the player's reaction with the side suffix, `isSomethingTo`, the damage and the player's death) in `ai/states/attack_state.rs` (284 lines), the player it bites in `characters/iso_player_combat.rs` (620 lines: `BodyDamage.AddRandomDamageFromZombie` with the `BodyPart` wound setters, `addBlood` on the `HumanVisual`, then `BodyDamage.Update` of the E61 body port on the zombie world's `Rand`; `BodyWorld.server` and `adjustForFramerate` follow `GameServer.server`), and `IsoZombie.setEatBodyTarget`, `updateEatBodyTarget`, `updateSearchForCorpse` and `ZombieEatBodyState` in `characters/iso_zombie_eat.rs` (393 lines). Also `WalkTowardState` arrival within 0.25 of the path target (`setX`/`setY` set the next position too), `IsoZombie.moveUnmodded` for a staggering sprinter, `Vector2.setLengthAndDirection`. Found on the way (all by the oracle): the original's `IsoZombie.isPushableForSeparate` is false for `ThumpState` and `ZombieEatBodyState` and `isSolidForSeparate` is false for `ZombieFallDownState`, `ZombieOnGroundState` and `ZombieGetUpState` (the port had only `AttackState` and `ZombieFaceTargetState`: an eating zombie 0.54 from the player was pushed back one ulp). Measured: a standing zombie bites from the front, behind and the side (19 draws at the bite, a defence test per attack, the `Bite`, `BiteRIGHT` reactions, the voice choice, blood bytes on the player's parts, the stats and every body part field after `BodyDamage.Update`), a crawler that was knocked down walks up and bites the legs (`CrawlerBite`), a player whose parts are hurt (`hurt=40`) dies at the first bite and the zombie eats it (`eatSpeed`, the eating list), a corpse beside the zombie, walked to from the west, the east and the north (`pathToLocationF` 0.5 short of it) and eaten, a corpse with two zombies already on its list is eaten and one with three is left alone. Forced the same way on both sides (`see=1`): every square of the chunk block is visible to player 0 (`isCouldSee`, never computed headless), the zombie has seen its target for a second before every tick (`targetSeenTime = 1.0`), the weather is fixed (22 degrees, no rain or wind, daylight), the player's sound emitter is the game's `DummyCharacterSoundEmitter` (the real one needs FMOD), the zombie keeps its target while the player lives (`force`); `hurt=` sets the player's body part health; `corpse=<x>,<y>[,<n>]` lays the corpse of another player and puts n made-up zombies on its eating list (they are not ticked: no second zombie is simulated) and ends the zombie's wait before it searches for corpses. (see E65i below) NOT PORTED / UNKNOWN: a player that wears or holds anything, the drag-down death (`Err`), a sprinter's slow factor on the player (`Err`), a hit on a zombie that eats (`Err`), a hit zombie that wears clothes (the hole/condition draws of `addHole` over worn items), a corpse that is a zombie, a skeleton or an animal, the eating zombie's sound parameter, the hit-reaction variables the player's own state machine sets, the walk after a collision (`IGNORE_OFFSET` is true: its age is the wall clock, `Err`), and one difference that is the platform, not the port: `zai:363:900:0:-0.6:force:see=1` (a bite from the north side) differs on the arm64 JVM in 10 of 1082 lines (ticks 15 to 24, only `look`, `-0.73855007` against `-0.73855036`, during the turn to the target). The same probe on the game's bundled x86_64 JRE with the x86_64 slice of its natives (Rosetta) is byte-identical to the port, and `look` is the sum of the animation player's lerped angle, which takes the clip's deferred rotation: it is the arm64 `libjassimp` rotation keys one ulp off (see E65g, `Zombie_Idle_LungeTurn90L`). `sh tools/oracle.sh zombieattackx` -> `OK   zombieattackx: 3710 lines identical` (that scenario and three more turning ones, run on the x86_64 JRE: `server_case_x86` in tools/oracle.sh; `tests/oracle_hashes.rs::zombieattackx_matches_original`).

## ActionContext and animator runtime by direct port (2026-11-16)
`sh tools/oracle.sh actioncontext` -> `OK   actioncontext: 143826 lines identical` (about 3 minutes); `zombie` (2997 lines), `animsets` (91705) and `climate` (306807) stay identical. `ActionContextProbe` runs the original classes inside the booted dedicated server (`ServerHarness`) and `pz-dump actioncontext` prints the port's state in the same text; the scenarios are in `tools/oracle.sh` and `tests/oracle_hashes.rs::actioncontext_matches_original`. Ported (each fn opens with the Java method it follows): `zombie.characters.action.ActionContext` (state, child states, previous state and history, `peekNextState`, `canTransitionToState`, events with their per-state scope, the states-changed callbacks, `setGroup`), `ActionStateContainer`/`ActionContextEvents`, the condition runtime (`CharacterVariableCondition`, `EventOccurred`/`EventNotOccurred`, `LuaCall` as UNKNOWN), the `AnimationVariableSource` slots (`Bool`, `String`, `Float`) and handle pool, `AdvancedAnimator` (`init`, `setState` with sub layers, `update`, `reset`, `GenerateTransitionData`/`ProcessTransitions` through `TransitionNodeProxy`, the while-alive flag counters, `cleanUpEmptyLayers`), `AnimLayer` (`transitionTo`, `updateLiveAnimNodes` with `AnimState.getAnimNodes` and `AnimNode.checkConditions`, `Anim2DBlendPicker`, `startLiveNodeTracks` with its draws, `updateInternal`, `getMaximumTwist`, the local events), `LiveAnimNode` (weights, blend in/out, transition in/out, main tracks, random anims, `getMainInitialRewindTime`), `SubLayerSlot`, `AnimationTrack` (time, looping, `UpdateKeyframes`, track events), `AnimationClip` durations (the `.X` reader: 1844 clips, identical to the Java table, scenario `clips`) and `zombie.util.FrameDelay`.

The zombie (`IsoZombie::{preupdate, postupdate}`): `updateAnimationTimeDelta` (a `FrameDelay(4)`: the animation updates every 5th tick with dt 5/60 = 0.083333336, other ticks 1/60, `animationTimeScale` 5 or 1), then `ActionContext.update` with its callbacks (`AdvancedAnimator.setState`, the AI state machine `changeState`), `AdvancedAnimator.update`, the `ActiveAnim*` events cleared, `AnimationPlayer.Update` (the track times and their listeners). **The E57 MEASURED-ONLY draw is gone**: the third draw of the first tick is `AnimLayer.startLiveNodeTracks` `randomAlpha = Rand.Next(0, 1)` of the live node `defaultIdle`, derived from `media/AnimSets/zombie`; tick 1 draws 3 times (`damageSheetRope`, the idle wander interval, `randomAlpha`), one per tick after, as before (`zombie` is byte-identical, same hash). Measured on the real zombie (`zanim:12345:1200`, `zanim:7:600`): tick 1 live node `defaultIdle` weight 0.0045351484 (raw 0.047619052, blending in), track `Zombie_Idle` time 0.004027848 speed 0.24167086 (seed 12345); the weight is 0.99546486 at tick 12 (ticks 5 and 10 are the 5/60 updates).

The animator is proven by scripted-character fuzz (`anim:<set>:<seed>:<ticks>[:states]`): the real `AdvancedAnimator` of an animation set on a `Proxy` character (variables = a real `AnimationVariableSource`, events logged, the player a zombie's `AnimationPlayer` after `reset()`), driven by a seeded `java.util.Random` that sets the variables the set's conditions read (every condition of every node and transition: 47 variables for `zombie`, 129 for `player`), clears some, picks root and sub states (also unknown names, which `AnimationSet.GetState` turns into a new empty `AnimState`), and calls `AdvancedAnimator.reset` now and then, with 8 dt values. Per tick it prints the draw count, root state, every layer's live nodes (weights, blend flags, transition-in) and every track (time, speed, blend and field weight, flags) and every event with its layer and state. 9,900 scripted ticks over the sets `zombie`, `zombie-crawler`, `player`, `player-vehicle` in 7 scenarios (and 1,800 real-zombie ticks in 2): in the whole case 68 distinct event names, 436 distinct nodes, 10,895 sub layer lines, 360 ticks with a transition-in track (`player` transitions with `m_AnimName`; the `zombie` set has transitions without clips), 4,549 blend-field node lines (2D blend pickers), 910 node lines with `FlagWhileAlive` flags, `maxTwist` writes, 77 unknown-state selections, 95 resets, ticks with up to 5 draws (random anims, `randomAdvanceFraction`, ragdoll start window, `randomAlpha`). A scripted run on the `mannequin` set (clips that do not exist: `Anim Clip not found`) was identical too; not in the case.

Debug options the port assumes (printed by the probe as `OPTS`, and compared): `Core.debug` false, `allowEarlyTransitionOut` true, `disableAnimationBlends` false, `physicsHitReaction` true, `logStateChanges` false, `allowAnimNodeOverride` false.

Measured facts about the server zombie: every `IsoZombie.setVariable` overload is a no-op on a dedicated server, so its game variable store is empty (`getGameVariables()` is 0 on every tick) and the only variables the conditions can read are the action states' own. The zombie's ActionContext therefore stays in `idle` (AI `ZombieIdleState`) in every tick of a real run; a target (`setTarget(player)` after `ServerLOS.init()` with `timeSinceSeenFlesh = 0`, the player on a square; 400 ticks, exploration) changes nothing: ctx `idle`, no child state, target kept, position unchanged. A zombie whose target is not refreshed loses it in the first `update` (`timeSinceSeenFlesh > memory`). Only event conditions can fire its ActionContext on this server; the exits from idle lead to unported AI states. A dropped track listener on a released layer: a transition track keeps the layer that started it as a listener (`startTransitionAnimation` on the old node's layer) and outlives it; the original's `AnimLayer.onReleased` clears `parentAnimator`, so its events do nothing (the port ignores them; found by the fuzz).

NOT PORTED / UNKNOWN (each returns `Err` where the original would run it on state this port can reach, never a guessed value): bone poses and bone masks (`AnimationPlayer.Update` beyond the track times), (the deferred (root) movement of a track is ported since E65a; `AnimationPlayer.DoAngles`/`updateForwardDirection`/turning flags since E62), ragdoll nodes and the ragdoll controller (`startRagdollTrack`; ragdoll states are left out of the fuzz), node blend curves (`track.blendCurve`; only `onground-ragdoll-breathing` has one), grappling (`updateInternalGrapple`, the grappler/grappled nodes), the animation recorder and the debug monitor, `IsoGameCharacter.OnAnimEvent` handlers other than the no-op ones (`PlaySound`, `Footstep`, `SetVariable` on a zombie, ... return `Err` in the zombie; the scripted character logs them), `NetworkZombieAI.extraUpdate` on state changes, `ActionContext` `LuaCall` conditions, the AI states other than `ZombieIdleState` (E62 ported `LungeState`, `WalkTowardState`, `PathFindState`, `AttackState` and `ZombieFaceTargetState` for the single-player zombie, see "Zombie AI states by direct port"; `StaggerBackState`, `ZombieFallDownState`, `ZombieOnGroundState`, ... (ported for the single-player zombie by E65b): the dedicated-server zombie port returns `Err` when the action context leaves idle), crawling zombies (the `zombie-crawler` set is proven by the fuzz only), the pre-sort order of the `Anim2DBlendPicker` hull when two clips are equal and the precedence of duplicate clip names in the `.X` table (no duplicates exist in the shipped files), the original's `Pool` reuse of released layers/nodes/tracks (a released layer that is allocated again would receive the events of an old track; the port gives every object a new id), and the track events: the original calls a listener from inside the track's tick, the port collects the events of one track's tick and dispatches them after it (a listener sees the track's final time; none of the ported ones reads it, the fuzz found no difference). Stage "hit/knockdown on the real zombie" is done for the single-player zombie by E65b (`IsoZombie.Hit`, `StaggerBackState`, `ZombieFallDownState`, `ZombieOnGroundState`, `ZombieGetUpState`; oracle `zombiehit`, see "Zombie AI states by direct port"); on the dedicated-server zombie those transitions stay covered by the `ctx:zombie` ActionContext scenarios (28,042 lines, E60a) and the animator fuzz on the `zombie` states they lead to.

## Zombies by direct port (2026-11-16)
`sh tools/oracle.sh zombie` -> `OK   zombie: 2997 lines identical` (about 2 minutes; the 9 long scenarios run 6,000 to 15,000 update ticks each). The original `zombie.characters.IsoZombie` runs headless inside the booted dedicated server (`ZombieProbe` in `ServerHarness`) against `pz-dump zombie`. The probe sets all twelve `ZombieLore` options itself to a fixed preset (speed 2, strength 2, cognition 3, memory 2, sight 2, hearing 2, `ActiveOnly` 1, ... the booted server's own preset is speed 4, sight 5, hearing 5, so it must not be relied on), seeds the global `Rand` with `java.util.Random(seed)` (draw counter `RandAbstract.id` at 0) and `OutfitRNG` likewise.

Stage (a), construction (`IsoZombie(IsoCell)`, 11 scenarios with 350 zombies, plus the 9 one-zombie tick scenarios: 359 zombies in all; 21 to 25 global draws per zombie, 22 for the first zombie of seed 12345 under the preset), in the original's order: `IsoGameCharacter` patience (`Rand.Next(20, 150)`), health `1.8F + Rand.Next(0, 0.3F)`, `IsoDirections.getRandom`, `HumanVisual.randomBlood` (18 `OutfitRNG.Next(0, 1)`, not the global Rand), `SurvivorFactory.CreateSurvivor` (type `Next(3)`, gender `Next(2)`, `SurvivorDesc.doStats` 6 draws, `randomName` 2), palette, `InitSpritePartsZombie` (`zombieId = Rand.Next(10000)`), three tints, `DoZombieStats` (cognition/strength/memory/sight/hearing branches of the lore options, `doZombieSpeed` with `determineZombieSpeed`, sprinter/fast shambler/fake shambler/shambler, walk type, `speedMod`), `initCanCrawlUnderVehicle`. The branches exercised (as printed per zombie): speedType 1, 2 and 3 (75, 228, 56 zombies), strength 1/3/5 and the random 1..4, memory 25/500/800/1250 through the fixed and the two random settings, sight and hearing 1..3 (fixed and random settings), cognition -1/0/1, crawl-under chances 0/5/10/25/50/75/100 %. The name lists (`SurvivorFactory.FemaleForenames` 1320, `MaleForenames` 993, `Surnames` 3799) are the effect of `media/lua/shared/NPCs/MainCreationMethods.lua` (`OnGameBoot`) with the game's translations; the Rust side reads that file's `addSurname`/`addFemaleForename`/`addMaleForename` lines (STAND-IN for running the Lua on the ported VM, named as such in `SurvivorFactory::from_main_creation_methods`) and the first, middle and last name of each list are in the oracle.

Stage (b), the idle zombie (`IsoZombie.update` with no target; 9 scenarios, 6,000..15,000 ticks): one zombie alone on the square (8280, 11670, 0) of the loaded chunks 1034..1035 x 1458..1459 (no player, no sound, no other zombie, a dedicated server's `GameTime.getMultiplier()` 0.8, not raining), `preupdate(); update(); postupdate();` per tick. Measured and ported: the tick order (on the first tick `update` runs with no AI state and only draws `damageSheetRope`'s `Rand.Next(30)`; the action system enters ZombieIdleState in `postupdate`, which draws `pickRandomWanderInterval` = `Rand.Next(400, 1000)` x 1.5 when not raining), one global draw per tick afterwards, the state timer counting down by `getThirtyFPSMultiplier()` (0.5) while `timeSinceSeenFlesh` grows by `getMultiplier()` (0.8), `timeSinceRespondToSound` and `checkForCorpseTimer` by 0.5, `allowRepathDelay` clamped down by 0.8, and the wander event of `ZombieIdleState.execute` when the timer reaches 0 (new interval, `Rand.Next(8) - 4` twice, `IsoGridSquare.isFree(true)` of the square, then `PathFindBehavior2.pathToLocation` and `allowRepathDelay = 200`): 38 events in the scenarios, 32 with a free square (goal `Location`, target x/y + 0.5) and 6 on a square that is not free (3 draws, no path). The position never changes (movement is animation driven and no animation runs headless) and the state stays idle.

Measured and NOT ported (UNKNOWN beyond the oracle): (resolved by E60: the `AnimLayer.startLiveNodeTracks` draw of one float (`randomAlpha = Rand.Next(0, 1)`) on the first state entry is now derived from the AnimSets by the ported animator, the MEASURED-ONLY constant is removed; see "ActionContext and animator runtime by direct port".) `IsoGameCharacter.pathToAux` (`PolygonalMap2.lineClearCollide`, then `setMoving`/`bPathfind`): after a wander path the original reads `moving=true`, `bPathfind=false` and still does not leave idle (on a dedicated server every `setVariable` is a no-op; E62 ported the single-player pathToAux, where the same wander goes on to `WalkTowardState`/`PathFindState`). `RespondToSound` is a no-op under `GameServer.server`; `ZombieGroupManager.update` ran every tick (timeSinceSeenFlesh > 2000) and left no trace in what is printed for a lone zombie; `separate`, `tryThump(null)`, `ensureOnTile`, the corpse scan (the Rust tick returns `Err` when `checkForCorpseTimer` reaches 0, after 20,000 ticks), sheet ropes (`Err`), farming plants and campfires of the square, `OnZombieUpdate` Lua handlers (no draws seen), and `GameTime.isZombieInactivityPhase` with `ActiveOnly` other than 1 (`Err`; it needs the season's dawn and dusk).

Stage (c), target acquisition and attack: BLOCKED on the dedicated server, with evidence (exploration only, not an oracle case; resolved by E62 for the single-player zombie, see "Zombie AI states by direct port"). A `new IsoPlayer(cell, null, x, y, z)` can be made in the booted server (ID 2, `numPlayers` 1), but `IsoZombie.spotted(player, true)` four squares away sets no target; with `ServerLOS.init()` (`ServerLOS.instance` is null on this server, so `IsoZombie.update` throws a NullPointerException as soon as a target is set) and `setTarget(player)` + `timeSinceSeenFlesh = 0`, 400 ticks later the zombie is still in ZombieIdleState (action state "idle", not moving, position unchanged, target kept). The transitions to WalkTowardState/LungeState/AttackState/PathFindState come from the `zombie` ActionGroup's transitions evaluated by the ActionContext (E60: now ported); they do not fire here because the server zombie's game variables are empty (E60 measured `getGameVariables()` = 0, ctx stays `idle` for 400 ticks with the target kept: the `ServerLOS.init()` NullPointerException and `timeSinceSeenFlesh` need setting as above); sight (`spotted`) reads the square's `lighting[playerIndex]` (a client structure) and the `LosUtil` results of the player's chunk map. Everything about those states, `ZombiePopulationManager` (native), `VirtualZombieManager.createRealZombie`/`addZombieToWorld`, `ZombiesZoneDefinition` (outfit and spawn rules: read in full, not ported), `ZombieGroupManager`, `MovingObjectUpdateScheduler` and `dressInRandomOutfit` is UNKNOWN / not ported.

## Erosion by direct port (2026-11-16)
`sh tools/oracle.sh erosion` -> `OK   erosion: 51097 lines identical` (about 40 s). The original `zombie.erosion.*` runs inside the booted dedicated server (`ErosionProbe` in `ServerHarness`, committed d739da1) against the port (`pz-dump erosion`). Per scenario the probe sets the sandbox options (`ErosionSpeed`, `ErosionDays`, `TimeSinceApo`, `Temperature`) and the date, deletes the save's and the cache's `erosion.ini` (unless `keep=1`), makes a new `ErosionMain` (config, the four noises, the season, the ice queen, the regions with their eight categories), loads chunks of the real map with `CellLoader.LoadCellBinaryChunk` (global `Rand` on `java.util.Random(12345)`) and `IsoChunk.loadInWorldStreamerThread`, puts them into `ServerMap.cellMap` as loaded cells, and runs the server's order: every square with objects through `ErosionMain.LoadGridsquare` and every chunk through `ChunkLoaded` (the order of `ServerCell.RecalcAll2`/`IsoChunk.doLoadGridsquare`), then per simulated day the date advances and `ErosionMain.EveryTenMinutes` (`mainTimer`) runs 144 times. Compared per scenario: the set-up line (options, `ticks`/`eTicks`/`epoch`/`tickUnit`, date, season, season day/days/progression, snow, number of sprites the `ErosionMain` constructor created), the draw counter of the global `Rand` before the load, after it and at the end (always 0: erosion takes no `Rand` on a server), at each dump day the same state plus, per chunk, `ErosionData.Chunk.save` (hex) with moisture and minerals, and per square with objects, sorted by x, y, z: `ErosionData.Square.save` (hex: the noise bytes, soil, magic number and every region's category data), the kudzu noise (float bits), `haveRoof`, the property flags in `getFlagsList` order, `hasTypes`, and every object as class, name, sprite and attached sprites (a tree with its `size`); at the end the `erosion.ini` the original wrote (every line).

Scenarios (all in `tools/oracle.sh` and `tests/oracle_hashes.rs`, 19, 43 dumps, 49,496 squares): the load alone of a 6 by 6 chunk stretch of Rosewood; the same from October 1993 for 200 days (autumn, winter, spring: ErosionSpeed 1, dumps every 40 days); the flowerbeds' chunks (1017..1020 by 1418..1421) and a town (1327..1332 by 1285..1290) from April 1993 for 100 days; default options (speed 3) over 400 days of a 3 by 3 stretch; `speed` 2, 4, 5; `edays` 30 and -1; `apo` 7 and 13 (with speed 5); `temp` 1, 2, 4, 5; and a chain of three scenarios that read back the `erosion.ini` the previous one wrote (`keep=1`: the file wins over the options). All eight categories grow objects in them: trees (`NatureTrees`), bushes, plants and flowers (`NatureBush`, `NaturePlants`), grass (`NatureGeneric`), `Flowerbed`, `d_streetcracks` (676 sprites), `d_wallcracks` (319), `f_wallvines` (451).

Ported (`crates/zomboid-engine/src/zombie/erosion/`): `ErosionMain` (constructor/`start`/`initConfig` for a server with the speed's scaling of the tick unit, `TimeSinceApo`, `ErosionDays`, the temperature modifier on the season; the four `Noise2D` layer sets; `loadGridsquare`, `initGridSquare`, `getChunk`, `initChunk` with `soilTable`, `loadChunk`, `mainTimer` with its date change and the per-chunk re-run, the `erosion.ini` text it writes), `ErosionConfig` (E53's `readFile`/`writeFile`, taken as it is on main; the speed scaling and `TimeSinceApo` are applied in `ErosionMain.initConfig`), `ErosionData` (`Chunk` and `Square`: `set`, `save`, `load`, the category data of every category, `rand` on a server), `ErosionRegions` (the four regions, their categories, `getCategory`), `ErosionWorld` (`init`, `validateSpawn`, `update`), `ErosionCategory` and the eight categories (`NatureTrees`, `NatureBush`, `NaturePlants`, `NatureGeneric`, `StreetCracks`, `WallCracks`, `WallVines`, `Flowerbed`), `ErosionObj`, `ErosionObjSprites`, `ErosionObjOverlay`, `ErosionObjOverlaySprites`, `ErosionIceQueen` (the winter sprites it makes and `setSnow`, which only `ClimateManager` calls: no scenario turns snow on, `snow=0` throughout); and what the erosion run needs of the iso layer: `IsoChunk.loadInWorldStreamerThread` (squares around objects, `assignRoom`, `ensureNotNull`, `haveRoof` under rain blocking tiles, the dirty flag and the neighbour `RecalcAllWithNeighbours`), `ServerMap` (cells, `getGridSquare` through loaded cells, `AddTileObject`, `RemoveTileObject`, `RemoveTileObjectErosionNoRecalc`, `IsoCell.checkHaveRoof`), `IsoGridSquare` (`erosion` data, the property-dirty rules of `RecalcProperties`).

Measured on the way (each a line of the oracle):
- Erosion on a server draws no global `Rand`: `ErosionData.Square.rand` reads a static 90 by 90 table of percentages (`rands[x % 90 + y % 90 * 90]`) and `min((int) (r * max), max - 1)`. The Rust side reads that table from the compiled `zombie/erosion/ErosionData$Square.class` of the player's own `projectzomboid.jar` when it runs (the `zip` crate was added to `zomboid-engine` for it, like `zomboid-content` uses it); no game data is in the source.
- `IsoTree.setSprite` calls `initTree` again, so a tree's `size`, log yield and damage come from the `tree` property of the sprite of its current erosion stage (a map tree `vegetation_trees_01_8` of size 2 becomes size 3 or 4 when `NatureTrees` gives it `e_dogwood_1_2` or `_3`), and `initTree` also sets the sprite's tile type to `tree` on the shared sprite.
- `ErosionGlobals.Boot` (from `IsoWorld.init`) has already made an `ErosionMain` before any probe runs, with the ice queen's 90 winter sprites; the scenarios' own `ErosionMain` creates none (`newSprites=0` in all 62 lines). `pz-dump erosion` makes that boot `ErosionMain` first for the same reason.
- `media/data/erosion.ini` does not exist in the install, so the config is the defaults changed by the sandbox options until a save has an `erosion.ini`; `mainTimer` writes it at every tick (the probe prints the last text). `ErosionMain.epoch` is not read from the file.
- `media/lua/shared/Util/CustomTileProps.lua` (`OnServerStarted`) changes sprite properties before a probe runs (the bathtubs' `waterPiped`, bed types, materials); the square flags of the oracle show it. The ported Lua VM does not expose `IsoSpriteManager` yet, so `pz-dump erosion` reads the three tables of that file at run time and applies them in the file's order (`SetPair`, `RemovePair`, `SetFlag`); a statement of another shape is an error.

UNKNOWN / not ported: the client side of `ErosionMain` (`GameClient` branches, `sendState`, `receiveState`, `DebugUpdateMapNow`, `updateMapNow`, the config over the network), the Lua event `OnInitSeasons` (only `LastStand/WinterIsComing.lua` listens), `snowCheck` (empty in the original), the roof-snow setters of the ice queen (nothing calls them), `consolePrint`; of the chunk load, the border squares of a server cell (`EnsureSurroundNotNull` and `RecalcAllWithNeighbours` across cells), the collide, path and vision matrices of the neighbour recalculation, the other steps of `IsoChunk.doLoadGridsquare` (grass regrowth, the Lua `LoadGridsquare` handlers, zombies, `OnObjectAboutToBeRemoved` handlers, barricades), and `IsoChunk.save`/`load` integration of the erosion data beyond the bytes (`ErosionData.Chunk.save/load` and `Square.save/load` are ported and compared as hex). The order in which `ErosionIceQueen` visits its sprite `HashMap` is not defined by the source: the port visits in creation order, which only decides the order in which missing winter sprites would be created (the boot made them all, so no scenario creates any). Whether other Lua of the install changes sprites at server start is UNKNOWN (the oracle shows none beyond `CustomTileProps.lua` in the squares it covers: Rosewood and a town, with trees, bushes, plants, flowers, flowerbeds, street cracks, wall cracks and wall vines).

## Loot generation (ItemPicker) by direct port (2026-11-16)
`sh tools/oracle.sh loot` -> `OK   loot: 339123 lines identical`. The original `ItemPickerJava` (`LootProbe`, a `game_case`: `LuaGameProbe.init` with the shared and server Lua, the three distribution merge events, `Parse`, `InitSandboxLootSettings`, `StashSystem.init`) against the port (`pz-dump loot`). Stage a (`Parse` and the tables) compares the 61672 lines of the parsed tables as before. Stage b compares 5155 scenarios of `tests/loot_scenarios.txt` (61025 containers filled one after another from one seeded `java.util.Random`, as `climate` swaps its generator; 206116 `ITEM` lines; 142 fills end in a Java exception that the port reproduces): per container the `RandAbstract.id` draws it took, the item count and the items' full types in order (`EXC <class>` when the original throws, e.g. the `NullPointerException` of `Clothing.getVisual()`), then one `ITEM` line per item (its path, `id`, `getCurrentUses()`, `getCondition()`, the bits of `getActualWeight()` and `getSharpness()`, `getCurrentAmmoCount()/getMaxAmmo()`, `getUnequippedWeight()`, `isContainsClip()`, the charge; per class the key id, the radio channel, the alarm time, the fluid amount and the `Food` state: age, off ages, cooked/burnt/rotten, cooking time, hunger, thirst, endurance, boredom, unhappiness, stress, fatigue, flu, sickness, pain, calories, carbohydrates, proteins, lipids, poison power, `freezingTime` and frozen; for a bag its `getCapacity()`, its container's capacity, `getWeightReduction()`, item count, the bits of `getContentsWeight()` and `getUnequippedWeight()` and the explored flag, followed by the lines of its own items, path `n.m.k`); per scenario the generator's counter after the last container (`END ... rand=N`). Scenario `seed:room:container:times[:capacity[:same|fresh[:rooms of the building joined by +[:world]]]]`: `times` containers of that type on a square of a room `room` in a building with the given rooms (default just `room`), filled by `ItemPickerJava.fillContainer` (`same` keeps one room, so its `proceduralSpawnedContainer` counts persist; `fresh`, the default, builds a new one each time); `veh/<VehicleDistributions key>` as room fills from that vehicle distribution's normal room with `fillContainerType` and no square; `corpse/<outfit>` as room fills the container (`inventorymale` or `inventoryfemale`) of an `IsoDeadBody` whose `HumanVisual` outfit is `<outfit>` (the probe builds the body on the cell, sets its square and calls `setContainer`); the optional last field `world` is a comma list of `name=value` with `nights` (`GameTime.nightsSurvived`), `tod` (time of day) or a sandbox option (`MaximumDiminishedLoot`, `DaysUntilMaximumDiminishedLoot`, `ElecShutModifier`, `FoodRotSpeed`, `FridgeFactor`, ...), applied for that scenario and put back after it (the building field must then be given; use the room name). The list (E55: 868 scenarios; E58: the bag pairs, a sweep of every distribution pair, feature-heavy pairs with other seeds and capacities, and the world, zombie and corpse scenarios): 2982 plain scenarios (the room/container pairs of the distributions, their vehicle containers, `same`, capacities 4, 8 and 15, a second room in the building for `forceForRooms`); 1897 with a `world` field (`nights` 3 to 400, `tod` 2.5 and 19, `TimeSinceApo` 2 to 4, `ElecShutModifier` -1 to 20 so the fridges and freezers meet the electricity shut-off, `FoodRotSpeed` 1 to 5, `FridgeFactor` 1 to 5, `MaximumDiminishedLoot` 30 to 70 over 0 to 120 days, so the diminished-loot percentage is above 0); 326 zombie containers (`inventorymale`/`inventoryfemale` with no parent) and corpses of each of the 125 `Outfit_<name>` tables of `Distributions.lua` and of one unknown outfit (294 `corpse/` scenarios). Every scenario of the list runs to the end: each of the 61025 fills is compared whole.

Measured (each is a line of the oracle or of `loot.java.err`):
- `Rand.Next(10000)` per item per roll dominates the draw count (a kitchen fridge: 185 draws with no item, then 3 per item: the item id, the `OutfitRNG` seed `Rand.Next(Integer.MAX_VALUE)` taken around `synchWithVisual`, and `StashSystem.checkStashItem`'s `Rand.Next(100)`).
- A procedural container (most real ones) does nothing unless its `sourceGrid` is set, so the probe gives every container a square (`IsoGridSquare(null, null, x, y, 0)`) in an `IsoRoom`/`IsoBuilding` made without a cell; the `IsoBuilding` constructor draws from `Rand` and is built on a scratch generator, the seeded one put back. The headless square has no objects, no zones, no meta chunk and a `RoomDef` with no bounds: `forceForItems`, `forceForTiles` and `forceForZones` find nothing to force (a `forceForItems` entry still takes its `if` branch); `forceForRooms` draws `Rand.Next(n)` once per listed room that exists in the building (`IsoBuilding.getRandomRoom(String)`).
- Sandbox of the standalone state: `MaximumDiminishedLoot` 20 with `DaysUntilMaximumDiminishedLoot` 3650 (the Apocalypse preset), world age 9:00 of day 0 (`GameTime.getWorldAgeDaysSinceBegin` = 0.0833), so the diminished-loot percentage is 20 * 1 / 3650 = 0; `ZombiePopLootEffect` 0; `AnnotatedMapChance` 4 (no change of the stash chance 60); `reloadDifficulty` 2; `getZombieDensityFactor` is 0 (no player, no meta chunk). Above day 0 the probe sets `GameTime.nightsSurvived`/the time of day and the sandbox options in Java and the port sets its `GameTime` and `SandboxOptions` (`set_by_name`) the same (the `world` field of a scenario): `getCurrentDiminishedLootPercentage` then rises with the world age and `Food.setAutoAge` ages the spawned food by `getWorldAgeDaysSinceBegin`; `GameTime.getMinutesPerDay` is 30.
- `isEmptyFluidContainer` in `doRollItemInternal` is declared outside the loops and never reset: once an `...Empty` item was met every later fluid-container item of that call is emptied (ported as is).
- `DrainableComboItem` chances: `LessFull` items draw `Rand.Next(100) < 80` and, when it fails, the second branch draws again (`< 40`); the amount `randomizeUses` draws twice for `LessFull`.
- `HandWeapon`: the `Rand.Next(100) < 40` of `randomizeGeneralCondition` is drawn for every weapon, but `randomizeCondition` (`Rand.Next(conditionMax + 1)`) runs only when the weapon has a `PhysicsObject` (thrown bombs, `PipeBombSensorV2`); `randomizeFirearmAsLoot` draws `Rand.Next(100) < 90`, then (reload difficulty 2, no magazine) `Rand.Next(100) < 30` and `Rand.Next(1, maxAmmo)`.
- `FluidContainer.readFromScript` draws `FluidContainerScript.getInitialAmount()` twice per item (once in the `&&` test, once for the value) when the amount is a range, and `Rand.Next(size)` for `PickRandomFluid`; `getContentsWeight` of such an item is the fluid amount, which the port only bounds (see below).

- A bag spawned by `ItemSpawner.spawnItem` is filled at once from its own `containers` distribution (`rollContainerItem`, with its junk) and is then filled again by `doRollItemInternal` (`bags` of the container's distribution, or its `containers` distribution one time in `fillRand`); the inner rolls use `rollContainerItemInternal`, which has its own order (no `Rand.Next(100) < 40` before `randomizeGeneralCondition`, no shop test, no cooking, no `rotItem`).
- `ItemContainer.hasRoomFor` of a bag: capacity `min(Capacity, 50)`, `MaxItemSize` refuses a heavier item, and the bag's weight in the container that holds it is checked too (`tryAddItemToContainer`); a bag's `getContentsWeight` is the full weight of its items (the weight reduction applies only when worn).
- `ItemContainer.isItemAllowed` refuses a non-clothing item in a `clothingrack` (unless it has `FitsClothingRack`) after the item was created (its draws are spent) and a bag's `AcceptItemFunction` item (`KeyRing`, `Wallet`, `AmmoStrap_Bullets`, `AmmoStrap_Shells`, `HolsterShoulder`; the five functions of `media/lua/server/Items/AcceptItemFunction.lua` are evaluated natively as stand-ins for the Lua, proven only by the scenarios that reach them).
- Headless, `Clothing.getVisual()` is null (the `ClothingItem` asset is never ready), so `Clothing.addRandomDirt` and its siblings throw a `NullPointerException` in the original (`trashItem` of a clothing item, `clothingwasher` and `clothingdryer` fills): the port returns `not ported` there, since the real game does not throw.
- `Food.setAutoAge` runs for every spawned food: the age is `ageIncrease * FoodRotSpeed` with the fridge branch (`FridgeFactor`) and the freezer branch (once the world age passes `ElecShutModifier` days, `freezingTime` falls by `0.0095999995 * turnToHour * elapsedHours`, `daysFrozen` is the day it thawed; `setFreezingTime` caps at 100 and sets `frozen`, at 0 or less clears it); `Food.isFreezing` needs `isPowered()`, false for a probe container (no parent object), so no probe container is a powered freezer. Both sides print `frz`/`fr`.
- `FluidContainer.getAmount()` snaps to the capacity when `capacity - amount < 0.001` (a cologne bottle with 100 percent initial fluid prints 0.1, not 0.0987); the amount is exact per item now (percent list normalised in `OnScriptsLoaded` unless the script picks a random fluid); the lower/upper bound of the first stage remains only as a fallback for a multi-fluid mix with random percentages, which no item script of the game has.
- `AlarmClock` and `AlarmClockClothing` draw their alarm in `InstanceItem` (a full type with `Classic` in it keeps -1:-1, not set); `Radio` draws `Rand.Next(min, max)` rounded down to a multiple of 200 for its channel (`ZomboidRadio` registered no channel list headless, so no preset and no extra draw); a `Map` item draws `PZArrayUtil.pickRandom` of the `LootMaps.Init` keys (the client Lua that defines `LootMaps` is not loaded headless: the port reads the string keys of that table from the Lua state, "Default" without a draw when none); a `Key` takes its key id (`takeKeyId`) and `ItemPickerJava` removes a building key again (no `BuildingDef` headless) and a car key (no vehicle); a `Moveable` changes the weight of its script once per type and process (`moveables_instanced`: later instances weigh 1.0 in `tryAddItemToContainer`; the probe keeps the set across scenarios and the port is given the same set); `WeaponPart` uses are `floor(1 / useDelta)`.
- Firearms: `randomizeFirearmAsLoot` rolls the `containsClip`/`roundChambered`/attachment state and spawns the magazine and the ammunition box (`magazineType`, `ammoBox`, `ammoType`) into the container; `doGunStorageContainer` and `DoWeaponUpgrade` (the `WeaponUpgrades` table) draw in the original order; `HeadCondition`, `Regional` (`onCreateRegion` with the "General" region: `getSquareRegion` is "General" with no zones), `SpawnCooked`, recorded media (`RecordedMedia` registered nothing headless, so no draw), the trash/worn/rotten flags, `spawnWith` (`copyClothing` fails on the missing visual before it changes anything), cooking of spawned food and `NeverEmpty` follow the Java statement order. `ApplyOwnerName` names the item only for an `IsoDeadBody` that has a descriptor; neither the container of a room nor the probe's corpse (no `SurvivorDesc`) has one.
- A zombie container (`inventorymale`/`inventoryfemale`, which `ItemContainer.isCorpse` tests by type) takes its own branch of `fillContainerInternal`: the bags it holds first (the `bags` of the outfit table unless the bag has `BagsFillException`, else its own `containers` table one time in `fillRand`), then the table `Outfit_<getOutfitName()>` of the `all` room (the outfit name needs an `IsoDeadBody` parent; with none the key is `Outfit_inventorymale`) and, unless that table sets `defaultInventoryLoot` false, the `inventorymale`/`inventoryfemale` table of `all` (a skeleton `IsoDeadBody` is not filled at all; the probe's corpse is never one). `ItemContainer.isItemAllowed` refuses an item whose type contains `Corpse` in a body's container, and a bag lying directly in it is not asked for room.

Ported: `ItemPickerJava` (`fillContainer`, `fillContainerType`, `fillContainerTypeInternal`, the zombie/corpse branch of `fillContainerInternal`, `rollItem`, `rollProceduralItemInternal` with `getDistribInHashMap` in `HashMap` order, `doRollItemInternal`, `rollContainerItem`/`rollContainerItemInternal`, `itemSpawnSanityCheck`, `tryAddItemToContainer`, the key bookkeeping, `onCreateRegion`, `getActualSpawnChance`, `getLootModifier`, `getLootType`, `getLootModifierFromType`, `doSandboxSettings`, `NO_GENERIC_LOOT_CONTAINERS`), `ItemSpawner.spawnItem(String, ItemContainer)`, `InventoryItemFactory.createItemInternal`, the draw path of `Item.InstanceItem` (`Clothing` palette, colour, dirt, blood and holes up to the missing visual, `FluidContainer.readFromScript`, the `OutfitRNG` seed, the model index of `synchWithVisual`, the alarm, radio channel, map and key branches), `ItemContainer.hasRoomFor`/`floatingPointCorrection`/`getContentsWeight`/`isItemAllowed`, `Food` (`getActualWeight`, `setAutoAge` with the fridge and freezer branches, `setFreezingTime`, `setCooked`, cooking of spawned food), `DrainableComboItem` (`getMaxUses`, `updateWeight`, `randomizeUses`), `HandWeapon` (`randomizeFirearmAsLoot`, `doGunStorageContainer`, `DoWeaponUpgrade`, head condition), `StashSystem.checkStashItem` (the draw; no item here names a stash), `SandboxOptions.getCurrentDiminishedLootPercentage` and `lootItemRemovalListContains`; the script side `FluidContainerScript` (capacity, initial percentages and amount range, `PickRandomFluid`, fluid count) in `Item`. Item classes: `Normal` (ComboItem), `Food`, `Literature`, `Drainable`, `Weapon`, `Clothing`, `Container` (`InventoryContainer` with its own `ItemContainer`), `WeaponPart`, `Key`, `Radio`, `Moveable`, `AlarmClock`, `AlarmClockClothing`, `Map`; the components `FluidContainer`, `Durability` and `ContextMenuConfig`.

UNKNOWN / not reproduced (each is a guard that returns `Err("not ported: ...")`; no scenario of the list reaches one: E55 ended with 1155 of the 1938 room/container pairs running to the end (30 fills each from seed 3, a scan on the Rust side not kept in the repo), E58 stage 1 (bags) with 1282, `Key`/`Radio`/`Moveable`/`AlarmClock`/`Map`/`WeaponPart` and the item flags with 1581 and 1866, the stash roll and exact fluid amounts with all 1938; the 4491 `world` variants of those run to the end too):
- Item classes outside the 14 above (the gate `item class ...`), a component other than `FluidContainer`, `Durability` and `ContextMenuConfig`, two `FluidContainer` blocks, a `FluidContainer` with a whitelist or blacklist together with an initial fluid, several initial fluids that mix with no random pick (no script of the game has one), an `OnCooked` function other than `RecipeCodeOnCooked.cannedFood`, recorded media with data (`RecordedMedia` registers nothing headless: CDs and VHS take the no-media branch), a `NeverEmpty` bag with `spawnWith`, `Food.setCurrentUses` (`consumeHunger`), `randomizeGeneralCondition` with `ConditionMax` 0, a head condition of 0 (`setCondition(0)` plays a sound), a spawned item id equal to one already in the container, a sandbox option the port's `SandboxOptions` lacks.
- Not measured against a running game (the headless state has none): the Moveable `PickUpWeight` from sprites (weights use the script), `Radio` channel lists and presets (`ZomboidRadio` registers none), the `LootMaps` definitions of the client Lua (only the key list is read), a stash item (`doStashItem`) and the stash annotation with a loaded map (`getMetaGrid().getRoomAt` is null, so no stash can be picked), the tables of `RecordedMedia`, the visual copied by `copyClothing` (tint, texture, decals, dirt, blood, holes: `getVisual()` is null), the owner an `IDcard` takes from a corpse's `SurvivorDesc`, `Food.isFreezing` in a powered freezer (`isPowered` needs a parent object), the vehicle `specific` rooms and `fillContainer` of a vehicle part, the `OnFillContainer` event (its only handler, `LootLog.lua`, returns at once without `ISLootLog`; the port does not fire it), `initialiseItem` (game thread only), `ItemConfigurator` (no item script has an item config) and a non-zero `getZombieDensityFactor` (no player, no meta chunk; `ZombiePopLootEffect` 0).
- Weights: a `FluidContainer` item's `getContentsWeight` is the fluid amount, exact now for one initial fluid; the lower/upper bound path stays for a mix with random percentages and `hasRoomFor`, the weight of a weapon or a bag returns an error when the amount is only bounded (never in the list). `HashMap` order for `getDistribInHashMap` uses `java::hash_map_order` (bins of 8 or more keys with 64 or more buckets, which the JDK treeifies, may iterate differently; the procedural lists have at most 12 keys).
- Stage c (full item objects): `LootItem` holds the script, `id`, uses (`Food.getCurrentUses` from the hunger), condition, actual weight, sharpness, ammunition, clip, charge, key id, radio channel, alarm, fluid amount and the whole `Food` state, all compared. Not compared: the clothing visual and colours, `ItemPickInfo`, mod data (for example the `printMedia` of a region newspaper and the new name of a spawned newspaper), the model index beyond its draw, and the real `InventoryItem` subclasses (the save-oriented `InventoryItem` of `inventory_item.rs` is not filled by the roll).


## Sound scripts by direct port (2026-11-16)
`sh tools/oracle.sh sounds` → `OK   sounds: 160014 lines identical`. The booted original server (`SoundsProbe` in `ServerHarness`) against the port (`pz-dump sounds`). Compared: all 3036 `sound` scripts of `media/scripts` (`ScriptManager.getAllGameSounds`, in its order: per module the `HashMap` order of the names kept; all in module Base, none dropped) with every field of `GameSound` and `GameSoundClip` by reflection in declaration order (floats with `Float.toString`) and the values derived from them (`getMaxDistanceOfClips`, `getMasterName`, `isLooped`, `getUserVolume`, `hasMinDistance`, `hasMaxDistance`, `isStopImmediate`, `getEffectiveVolume`), each script's module, `enabled`, `debugOnly`, script version and body count; then the `GameSounds` registry `ScriptsLoaded` filled (the `sounds` list in order, `soundByName` by sorted key as the position of its sound in the list, `soundIsPaused`, `getCategories()` and `getSoundsInCategory` of each of the 10 categories); the 5 `soundTimeline` scripts (`getAllSoundTimelines`: `eventName` and `positionByName` by sorted key) and the 4 `vehicleEngineRPM` scripts (`getAllVehicleEngineRPMs`: name and the eight `rpmData` slots). Then 120 crafted commands (`tests/sounds_cases.txt`, generated content only) run on the emptied registry, the exception (`toString`) and the state after each: `GameSoundScript.Load`, `GameSoundScript.reset`, `SoundTimelineScript.Load`/`getPosition`/`reset`, `VehicleEngineRPM.Load`/`reset`, `addSound`, `getSound`/`getOrCreateSound`, `isKnownSound`, `getSoundsInCategory`, `setUserVolume`/`getUserVolume` (with `SystemDisabler.setEnableAdvancedSoundOptions`), `getRandomClip` (the generator replaced by `new Random(seed)`), `loadINI` over crafted `sounds.ini` files (written into the original's cache folder and the port's scratch folder) and `Reset`.

Measured on the real scripts: `BaseSoundBank.instance` is null on the booted server and `SystemDisabler.getEnableAdvancedSoundOptions()` is false; no clip has an FMOD event description (`initClipEvents` does nothing when `GameServer.server`), so `getUserVolume` is always 1 and `getEffectiveVolume` is the clip's volume; nothing called `getSound` before the server was up (no "AUTO" sound in the registry). All 3036 sounds have one clip (3035 with an `event`, one with a `file`), priority 5 (`Load` never sets it), `is3D` true, user volume 1; 32 loop, `maxInstancesPerEmitter` is 2 for 22 and -1 for the others, `master` is Primary (2986), Ambient (31), VehicleEngine (18) or Music (1); 278 clips have a `distanceMax` (init flag 2); one clip sets `volume` (0.5) and none sets `distanceMin`, `pitch`, `reverbFactor`, `reverbMaxRange` or `stopImmediate`, so those paths are proven by the crafted cases only. Two sounds have a second body (`ResetExisting`: `GameSoundScript.reset()` runs before it, so `reloadEpoch` is 1 on the sound and its clip).

Measured quirks (each a line of the oracle): `GameSoundScript.Load` sets `gameSound.name` first, so a body that throws leaves a named sound with what was read before the throw (the bucket then drops the script); every value of the sound or clip block is `value.string.split("=")` and `ss[1]` is read at once, so a value without `=`, with nothing after it (`category=`) or with only `=`s throws `ArrayIndexOutOfBoundsException` (`Index 1 out of bounds for length 1`, and `Index 0 out of bounds for length 0` for a value that is `==`), also for `enabled`/`debugOnly`/`loop` and unknown keys; `a=b=c` gives `b`; an empty key is ignored; the last value of a block without a trailing comma is dropped; `//` comments are not stripped in `Load` (only by `LoadFile`: the text becomes part of the key and the value is ignored); `master` is `Enum.valueOf` (case-sensitive: `No enum constant zombie.audio.GameSound.MasterVolume.music`); `distanceMin/Max` are `Integer.parseInt` (a decimal, an empty value or 2147483648 throw `NumberFormatException: For input string: "..."`) stored as float (16777217 gives 1.6777216E7) and set their init flag only after parsing; `pitch`, `volume`, `reverbFactor`, `reverbMaxRange` are `Float.parseFloat` (`1e1`, `.5`, `5f`, `2.5D`, `NaN`, `Infinity`, `-0` accepted; an empty value is `NumberFormatException: empty String`); `loop`/`is3D` are `parseBoolean` (any case of true); `maxInstancesPerEmitter` is `tryParseInt` with -1; the body's own name is ignored (`load(name, ...)` decides). `addSound` of a name already in `soundByName` replaces the first sound of that name in `sounds` at its place; `getOrCreateSound` files an unknown name as an "AUTO" sound with one empty clip under the name without ".wav" and ".ogg", so a name ending in either is never found again (every call adds a new sound), and a later `addSound` of the stripped name finds the key but no sound of that name in the list and throws `IndexOutOfBoundsException: Index N out of bounds for length N` with nothing changed. `setUserVolume` clamps to 0..2 and keeps NaN. `loadINI` (`ConfigFile.read` of `<cache dir>/sounds.ini`): lines trimmed, `#` and blank lines skipped, a line without `=` only logged, `Version=n` sets the version (a non-number is only logged), keys are not trimmed (`A2 = 1` names `A2 `, not found), the value is `ss[1]` (`A=b=c` gives `b`, `A=` gives ""), applied only when the version is at most 1 and with `tryParseFloat(value, 1.0F)` (a non-number or empty value resets to 1); a line of only `=`s, `Version=` or an empty key (`IllegalArgumentException`) ends the read with false and nothing is applied (the options read before it are kept in the `ConfigFile` but `loadINI` ignores them). `VehicleEngineRPM.Load`: `VERSION` 0 or 1 is required (`unknown vehicleEngineRPM VERSION "2"`, and `"vehicleEngineRPM"`, the block type, when it is missing), every child must be `data` (at most 8), a data value must be `gearChange` or `afterGearChange` (`tryParseFloat`, 0 on a bad number), `reset` zeroes the slots without removing them. `SoundTimelineScript.Load`: every value is a marker `tryParseInt(value, 0)` (also `enabled` and an empty key); `getPosition` of an unknown marker is -1.

Ported: `zombie.scripting.objects.GameSoundScript` (`Load`, `LoadClip`, `reset`), `zombie.audio.GameSound` (defaults, `MasterVolume`, `setUserVolume`, `getUserVolume`, `getRandomClip`, `getMaxDistanceOfClips`, `reset`) and `GameSoundClip` (defaults, the init flags, `getEffectiveVolume`), `zombie.GameSounds` (`addSound`, `isKnownSound`, `getSound`, `getOrCreateSound`, `getCategories`, `getSoundsInCategory`, `ScriptsLoaded`, `loadINI`, `Reset`), `zombie.config.ConfigFile.read` with the `StringConfigOption` it creates, `zombie.scripting.objects.SoundTimelineScript`, `zombie.vehicles.VehicleEngineRPM` and `EngineRPMData`, and the three script buckets in `ScriptManager` (`sounds`, `sound_timelines`, `vehicle_engine_rpms`, with the `game_sounds` registry after `ScriptsLoaded`). `PZMath.tryParseFloat`, `Math.max(float, float)`. The generic bucket loader (`load_bucket`, E49) loads all three.

UNKNOWN / not ported: everything that needs FMOD or a client. `GameSounds.initClipEvents` and the event, `.ogg` and `.wav` lookups of `addSound`/`getOrCreateSound` (they run only off the server, and with `BaseSoundBank.instance instanceof FMODSoundBank`, which a standalone or `-nosound` run does not have), the debug-only unused-event report of `ScriptsLoaded` (`Core.debug`), `loadNonBankSounds`, `OnReloadSound`, `saveINI`, the sound preview, `fix3DListenerPosition`, `GameSound.numClipsUsingParameter`, `GameSoundClip.hasSustainPoints`/`hasParameter`/`getEventDescription`/`checkReloaded` (hot reload), the `FMOD_STUDIO_EVENT_DESCRIPTION` fields (always null here and printed as null), and `zombie.audio.parameters.*` / `FMODParameter*` / `FMODAmbientWalls` / `ObjectAmbientEmitters` / `SoundInstanceLimiter` (they read FMOD state at run time). `ScriptManager::load` has no cache folder, so it runs `GameSounds.ScriptsLoaded` without its closing `loadINI`: a caller with a cache folder runs `game_sounds.load_ini(dir)` (the oracle's server has no `sounds.ini` at start). `addSound` of a sound without a name (never made by a script) is UNKNOWN (`Err`). Number parsing keeps the limits of `java::parse_int` (ASCII digits only) and `java::parse_float` (no hexadecimal floats), neither is in the vanilla data. `ScriptModule.disabled` modules are not modelled (as for the other buckets). The music tables of E41 (`MusicIntensityConfig`, `MusicThreatConfig`) are filled by Lua and were already ported then.

## Mod loading by direct port (2026-11-16)
`sh tools/oracle.sh mods` → `OK   mods: 1627 lines identical`. The original standalone (`ModsProbe`, a `game_case`: `setCacheDir(<scratch>/java)`, `ZomboidFileSystem.init`, `Languages.init`) against the port (`pz-dump mods`, cache dir `<scratch>/rust`, made afresh). Both run the commands of `tests/mods_cases.txt` (generated content only): they first write 29 crafted mod folders under the cache dir's `mods` and 7 outside it (`ws/Contents/mods/...`, `ws/<number>/mods/...`) plus `mods/default.txt`, then call the original API: `GameVersion.parse`, `getGameVersionIntFromName`, `getModVersionDirName`, `setModFoldersOrder`/`getAllModFolders` (orders `mods`, `mods,mods,workshop,steam`, `steam`), `ChooseGameInfo.getModDetails`/`getAvailableModDetails`/`readModInfo`, `ActiveMods.getById`/`setModActive`/`isModActive`/`removeMod`/`checkMissingMods`, `loadMods(list)`, `loadMods("default")` (reads `default.txt`), `loadMods("Custom")`, `getString`, `getDirectoryString`, `isKnownFile`, `getAbsolutePath`, with `Translator.setLanguage` EN then FR. Printed: every result, the state of `ChooseGameInfo` (`Mods`, `MissingMods`, the shared `tempStrings`) and of the file system (`modIdToDir`, `modDirToMod`, `mods`, `modFolders`, `modFoldersOrder`), every `ActiveMods` list and `s_loaded`, the file map's size, `allAbsolutePaths`' size and its entries that point into the cache dir, and at the end every `ChooseGameInfo.Mod` of `modDirToMod` with all its fields (the folders `baseFile`/`mediaFile`/`actionGroupsFile`/`animSetsFile`/`animsXFile` as absolute and canonical paths, posters, require/incompatible/loadAfter/loadBefore, name, desc, id, url, author, modVersion, icon, category, workshopId, source, availableDone/available, versionMin/Max, packs with flags, tiledefs, read, valid). Paths print as `$S` (cache dir) and `$G` (game folder). `cargo test --test oracle_hashes mods` reruns `pz-dump mods` under `target/tmp`. The golden is for this machine's file system (APFS, case-insensitive): the mod folders are listed in directory order (both sides list the same names), and one case relies on `Common/` answering for `common/`.

Measured (each a line of the oracle): a mod folder counts when it has `common/mod.info` or `<version folder>/mod.info`; `examplemod` (any case) is never listed; a `mod.info` that is a folder is listed and then fails to read. The version folder is, of the names in the mod folder (files too), the last listed of those with the highest `getGameVersionIntFromName` from 42.0 to 42.21 (`42.5` over `41`/`42`/`43`; `42.21` and `42.21.7` tie at 42021 and the later listed wins; `+42` counts as 42; a file named `42.9` is picked and `mod.info` then comes from `common`); none: `42.0`, even when missing. `mod.info` is read as UTF-8 without dropping a BOM (a BOM line `id=...` is ignored, a BOM `name=` keeps U+FEFF in the name; CRLF and bare CR end lines; a bad byte becomes U+FFFD); each line goes to the first key it *contains* (`id=`, `versionMin=`, `versionMax=` only at the start), so `url=https://pzwiki.net/name=x` sets the name to `url=https://pzwiki.net/x`; descriptions concatenate; `require=` with nothing makes the list `[""]`, which makes the mod unavailable; `\` is dropped from id lists; a url outside Steam/projectzomboid/theindiestone/pzwiki is not kept; a poster or icon not in the version folder is taken from `common` even when missing there. Invalid (the mod is `null`, its fields as far as read stay): `pack=` with no name, `pack=abtype=ui` (no space: the StringIndexOutOfBoundsException), `tiledef=` without two fields, with a non-number or outside 100..8189, a `versionMax`/`versionMin` that does not parse or has a minor above 999, a `Mod.json` translation that is not JSON. Pack flags: 68 (compression option 4 | 64), `.floor` 64, `type=ui` 2, another type keeps 68. `Translator.readModTranslation` reads `Mod.json` of the language stack from common then the version folder (FR after EN: a FR file with only a description changes only that). Two folders with one id: the one earlier in `getAllModFolders` keeps the id (`ModY` stays with its own folder although `ModN` claims it too); a mod read from outside the mod folders (index -1) takes the id over (`DupWs` becomes `ModE`). The source is `Workshop` when the folder two levels up is `Contents` (any case, after `Paths.normalize`: `Contents/mods/../mods//WsMod` too), `Steam` with that name as workshop id when it is a Steam id (0..2^64-1: `18446744073709551615` yes, `18446744073709551616` and `-5` no). Availability: `versionMin` 42.30 or `versionMax` 42.10 make a mod unavailable, both at 42.21 do not; a missing required mod makes it unavailable; the require cycle `ModP`↔`ModQ` is available. `tempStrings` is shared: after a lookup that lists the folders it holds the folder list, not the ids seen. `loadMods` orders required mods first (`[ModB, ModC, ModG]` with ModC unavailable → `[ModA, ModB, ModG]`), `checkMissingMods` drops unavailable ids from the end, `default.txt` is read with its lines joined (`MOD = ModB ,` counts, `mod = ,` and `map = ...` in `mods` do not). `loadMod` puts each file of the common folder, then of the version folder, into the file map under its path relative to that folder: a mod's `media/newtiledefinitions.tiles` shadows the game's (case-insensitive lookups), the later mod wins (`ModB` over `ModA`), files at a mod's top become top-level names (`getString("icon.png")` finds ModA's icon), folders under `media/maps/` are entries without a trailing '/' (found only as `media/maps/modamap/`), and a version or common folder that does not exist is itself the entry `""` (`getString("")` returns it). `ActiveMods.getById` trims for the lookup but creates the list under the id as given (`" Other "` and `"Other"` become two lists); a whitespace id is the IllegalArgumentException.

Ported: `zombie.gameStates.ChooseGameInfo` (`getModDetails`, `getAvailableModDetails`, `readModInfo`, `readModInfoAux`, `getMinRequiredVersion`, `Reset`), `ChooseGameInfo.Mod` (constructor with the version folder, `PZModFolder`s and source; `isAvailable`, `isAvailableSelf`, `isAvailableRequired`, getters, `setUrl`), `PackFile`, `TileDef`; `zombie.ZomboidFileSystem` mod side (`setCacheDir`, `getCacheDir(Sub)`, `getModVersionDirName`, `getGameVersionIntFromName`, `getAllModFolders(Aux)`, `setModFoldersOrder`, `resetModFolders`, `setModIdToDir`, `getModDir`, `getModInfoForDir`, `loadMod`, `loadModAndRequired`, `loadModsAux`, `loadMods(List)`, `loadMods(String)` outside a client, `readDefaultModsTxt`, `getModIDs`, `getRelativeFile(URI, String)`, `getDirectoryString`, `isKnownFile`, `getAbsolutePath`, `Reset`, `PZFolder`, `PZModFolder`) and `File.getCanonicalPath` (`JDK_Canonicalize`); `zombie.modding.ActiveMods` (statics and instance methods but `renderUI`, `checkMissingMaps`), `ActiveModsFile.read`/`fromString`; `zombie.core.GameVersion`; `Translator.readModTranslation`. `getRelativeFile` now relativizes as `URI.relativize` does for any root (the game folder's own path gives "", with a '/' kept from the argument); `fonts`, `animsets`, `translator`, `luaload` rerun identical.

UNKNOWN / not ported: the Steam folders (`workshop`, `steam` in `-modfolders` need Steam mode; standalone they add nothing, as measured), the file watchers, `loadModPackFiles`/`loadModTileDefs` (the packs and tiledefs are parsed only), the client's translation-only mods (`loadTranslationMods`), `ActiveModsFile.write` (so `mods/loaded.txt` and `saveModsFile` give an `Err`), `checkMissingMaps` (`MapGroups`; a list with maps gives an `Err`), `isModded`, `getWorkshopItemMods`, `searchForModInfo`, the poster texture (`Mod.getTexture`). `loadModAfter`/`loadModBefore`/`incompatible` are only parsed: the Java side never applies them (the Lua mod selector does, `ModOrderListBox.lua`, not ported). A require cycle passed to `loadMods` recurses without end in the original (StackOverflowError by reading the code; not run). Unicode digits in a Steam id or in `tiledef=`/`Integer.parseInt` are not taken as digits here (Java takes them). Not measured: a case-sensitive file system, a cache dir behind a symlink, `getString`'s `relativeMap` cache (not kept; a cache).

### ChooseGameInfo: maps, and the rest of Mod (2026-12-07, Linux)

`sh tools/oracle.sh choosegameinfo` → `OK   choosegameinfo: 588 lines identical`. The original standalone (`ChooseGameInfoProbe`) against the port (`pz-dump choosegameinfo`), over `tests/choosegameinfo_cases.txt`. Measured: `getMapDetails` of every folder of `media/maps` and `media/maps/challengemaps` in EN and FR (every `Map` getter, floats as bits); crafted maps in a mod's `42` and `common` folders (every key, `\r` line breaks, a BOM, malformed UTF-8, a bad `zoomX`, empty/half/unknown/upper-case `only_for_game_mode`, `map.info` as a folder, broken translation JSON, a mod's map over a vanilla one, a mod's translation over the game's); a failure is not cached, a success is until `Reset`; every `Map` and `Mod` setter; `getTexture` (no poster, null, ready and failed texture, cached); `SpawnOrigin`. All 76 method names are cited. `mods`, `metagrid` and `translator` rerun identical.

UNKNOWN: the real textures. Headless, the original's `getSharedTexture` of a file gives null and `getWhite` aborts the JVM (no GL context), so both sides answer from textures without pixels placed in `Texture`'s shared table; the oracle shows which name is asked for only where one was placed. The port's `Textures` has no failed state (`ChooseGameInfoHost::is_failure`). Not covered by the oracle: `getWhite` throwing inside `getTexture`; game modes a mod registers (`ChooseGameInfoHost::game_mode` answers the base six); the `IOException` while reading `map.info`. The meta grid still reads `map.info` from the game folder alone (the free `get_map_details`): no file map, so a mod's map or override is not seen there. Nothing in the client calls the cached `getMapDetails` or `getTexture` yet.

## Weather and climate by direct port (2026-11-16)
`sh tools/oracle.sh climate` → `OK   climate: 306807 lines identical` (about 56 s). The original `zombie.iso.weather.ClimateManager` runs inside the booted dedicated server (`ClimateProbe` in `ServerHarness`) against the port (`pz-dump climate`). The probe: the global `Rand` (`RandStandard`) is swapped for a `java.util.Random(seed)` (the draw counter `id` is printed, so the number of draws is compared too); `GameTime` is set to the scenario date and hour (60 minutes per day, multiplier 1, fps multiplier 2, so `getMultiplier()` is 1.6 on a server); the erosion season (the object `ClimateManager.init` takes from `ErosionMain`) is moved by `setDay` the way `ErosionMain.mainTimer` does on a new date; then `new ClimateManager()` (the server's `ClimateMain.lua` handler runs), `init(metaGrid)`, and per tick the clock core of `GameTime.update` (time of day, nights at 7:00, midnight `advanceOneDay`, minute stamp, ten-minute mark with `updateEveryTenMins`) followed by `ClimateManager.update()`. Scenarios are `seed:year:month:day:hour:days[:options]` (month and day 0-based); the JVM's zone is pinned to UTC. Printed: the set-up (sandbox options, game mode, map bounds), the colours, all 36 season colours, the 40 forecasts after `init` and after every day change (values, fronts, dummy periods), and at every climate tick (each game minute) all 13 climate floats (final and internal), colours, the snow bool, the air masses, snow state, fog, moon phase, view distance, the current front, the weather period (header when it starts or stops, every stage, the running stage) and the thunder clouds and, when it changes, the thunder event the server would send. Floats and doubles are printed with `Float.toString`/`Double.toString`.

Scenarios (all in `tools/oracle.sh` and `tests/oracle_hashes.rs`): a summer week; four spring days with storm stages and running thunder clouds; five winter days with a blizzard; five days with a tropical storm; two days each of `ClimateCycle` 6 (endless blizzard), 3 with `FogCycle` 3 and `Rain` 5, 2 with `FogCycle` 2 and `Rain` 1, and 5 (endless snow); `DayNightCycle` 2 and 3; and the game modes Winter is Coming (5 days), The Descending Fog and A Storm is Coming (the last only sets a flag in `ClimateManager`).

Ported: `ClimateManager` (`AirFront`, `ClimateFloat`/`ClimateColor`/`ClimateBool`, `DayInfo`, `SeasonColor`, `update`, `updateSandboxOverrides`, `updateValues`, `updateSnow`, view distance, `CalculateWeatherFrontStrength`, `load`), `ClimateValues`, `ClimateForecaster` (the forecast objects live in an arena so the shifting array and the overlap references alias as in Java), `ClimateMoon`, `WeatherPeriod` (pattern creation with the period's own `Random(1984)` reseeded per date, stage creation and pooling, `update`, `updateCurrentStage`, `Collections.shuffle`), `ThunderStorm` (`startThunderCloud`, `setCenter`, `update`, `triggerThunderEvent` on a server), `SimplexNoise`, `ErosionSeason` with `Noise2D`, `GameTime` (`getMultiplier`, the clock core, `AnimTimer`), `GregorianCalendar` fields and `add`, `Random.setSeed`.

Measured on the way:
- On the dedicated server there is no wind tick and `updateFx` is `IsoPuddles` only; a thunder cloud meant to follow a random player (`ThunderStorm.startThunderCloud`) logs "Thundercloud couldnt target player..." and returns null when no player is connected, after the draws for the angle and the centre have been made (so storms of strength 0.7 or more start no cloud for their first cloud, tropical storms none; a second cloud and weaker storms run). A cloud that never ran keeps its start time, which the probe prints.
- `ClimateHistory` is a 12-line stub: `init` and `updateDayChange` do nothing.
- `Double.toString` and `Float.toString` (JDK 25): when the exact value lies halfway between two shortest candidates the even last digit is taken (2.35019683837890625 prints as `2.3501968383789062`); the shortest-digit routine of Rust rounded up, `java.rs` now takes the correctly rounded decimal of the shortest length when it reads back.
- HotSpot's `Math.cos`/`sin`/`tan`/`acos` intrinsics and the fdlibm port (`java_fdlibm.rs`) gave identical results at every value these scenarios reach (the thunder cloud tracks, the season day lengths, the climate curves); other inputs are not measured.

UNKNOWN / not reproduced:
- `ClimateMain.lua` (the only `OnClimateManagerInit` handler in the game's Lua): the handler is replayed by `climate_main_lua.rs`, which reads the player's `media/lua/server/Climate/ClimateMain.lua` at run time and replays exactly its statement forms (colour getters and `setExterior`/`setInterior`, `setSeasonColorDawn/Day/Dusk`), failing on anything else. It is not run on the Lua VM: ClimateManager, ClimateColorInfo and WeatherPeriod are not exposed to Lua yet. The Lua events `OnWeatherPeriodStart/Stage/Stop/Complete`, `OnInitModdedWeatherStage`, `OnUpdateModdedWeatherStage`, `OnClimateTick`, `OnThunderEvent` are not triggered.
- Network: `transmitClimatePacket`, the client's interpolation (wall clock) and `IsoPuddles` sync. Client and single-player parts: `windTick`, lightning application (`applyLightningForPlayer`), thunder sounds, thunder clouds that follow a player (players are not ported), `ClimateManager.updateFx`.
- Options not measured: `PerformanceSettings.fogQuality` other than 0 (the `== 2` branches are ported, untested), the weather shader and offscreen-buffer branches (`weatherShader`/`offscreen` 0 only), `Core.debug`, the sandbox Temperature option (the harness's `ErosionMain` season is the default 3), `Core.getOptionDisableLightningDuringStorms` (the default is assumed), `GameTime` rates other than 60 minutes per day with multiplier 1 and fps multiplier 2, the single-player sleeping multiplier, the time zone and daylight saving time of a player's machine (the port is UTC, as the probe pins), the harness world's meta grid bounds (-250..250 cells, taken from the probe's SETUP line; why that world reports them is UNKNOWN).
- The forecast `name` text (`Translator.getText("IGUI_Forecaster_Day")` plus the date) is not made: the date is kept in `name_date`.
- `climateHistory`, world flares and the climate-related statics of `Core` other than `forceSnow` are not modelled.

## The client's startup before the main menu, on the ported Lua VM (2026-11-16)
`sh tools/oracle.sh luagame` → `OK   luagame: 340482 lines identical` (2026-11-26, Windows 11, JDK 27 probes, en_US: the whole main menu, no slice cut, with the probe inputs below; 228482 on 2026-11-23 with the first cut, 201101 before `Keyboard.create` and the GL check let the menu run). `LuaGameProbe` runs the ORIGINAL client's steps in the original's order, headless, and then what `luaboot` runs (`LoadDirBase("shared")`, `LoadDirBase("client")`, `ZomboidGlobals.Load`, the boot events), and dumps what `luaboot` dumps plus the UI the scripts built (`UI toAdd|toRemove|UI`, `UICHILD`, `UITABLE`: every `UIElement` with its fields as raw bits and its Lua table, depth first). `pz-dump luagame` does the same on the port (`zombie::game_window::ClientStartup` before `LuaManager.init`, `exposed_game::init_shared` after it). The client is the one `-nosound` starts (`Core.soundDisabled`: the Dummy sound managers and bank, no FMOD). `luaload`, `luaserver`, `luaclient`, `luaboot`, `sandbox` and `translator` are unchanged (104755, 271055, 146715, 155934, 539, 119451 lines identical): their Lua state is the standalone one, only `luagame` has a client's startup behind it.

Steps of the original, in order (read from the decompiled `MainScreenState`, `GameWindow` and the game states; each run by the probe and ported unless listed under "cannot run"):
- `MainScreenState.main`: `RandStandard`/`RandLua.init`, `Bullet.init`, the `-nosound` argument, `InitDisplay`'s language option (no `options.ini` on a fresh cache: from `user.language`), the asset managers.
- `GameWindow.mainThreadInit`: `DebugOptions.init`, `GameProfiler.init`, the Dummy sound managers and `DummySoundBank`, `VoiceManager.loadConfig`, `ZomboidFileSystem.init`.
- `GameWindow.init`: `TextManager.Init` (fonts), the mods (`resetModFolders`, `resetDefaultModsForNewRelease`, `loadMods("default")`, `loadModPackFiles`), `Languages.init`, `Translator.language = null`, `initFonts`, `Translator.loadFiles`, `LuaManager.init`.
- `GameWindow.initShared`: the texture packs UI, UI2, IconsMoveables, RadioIcons, ApComUI, Mechanics, WeatherFx and their lookup, `IsoCursor`, `IsoReticle`, `PerkFactory.init` (42 `AddPerk` rows, the 47 perks, names translated), `CustomPerks`, `CustomSandboxOptions`, `ModRegistries`, `ScriptManager.Load` (items, trait and profession definitions, `Item.tags`), `SpriteModelManager`, `ClothingDecals`, `BeardStyles`, `HairStyles`, `OutfitManager`, `VoiceStyles`, then `RandStandard`/`RandLua.init` again, `Mouse.initCustomCursor`, the tile geometry, depth-texture assignment, seam and seating managers, `GameInput.initControllers`.
- `GameWindow.init` ends with `LoadDirBase` (shared, client), `ZomboidGlobals.Load`, `OnLoadSoundBanks`; `GameWindow.enter` (the tile texture packs of `texture2x`, `TileSeamManager`, `VoiceManager.InitVMClient`), `OnGameBoot`, `OnGameStateEnter` (a `TermsOfServiceState`) and `OnMainMenuEnter`.

Cannot run headless (each measured by running it in the probe):
- `ZomboidFileSystem.loadMods` needs `RandStandard.init` first (NullPointerException otherwise); `ScriptManager.Load` needs `Bullet.init` (the vehicle scripts call it); both are in the steps above.
- `Core.loadOptions` (`InitDisplay`) fails on the GLFW display modes (no display): left out; every option keeps its initialiser and the language comes from `user.language`.
- FMOD record devices (`Core.getOptionVoiceRecordDevice`, `VoiceManager.RecordDevices`) need a sound system: `-nosound` gives device 0 and an empty table.
- `Keyboard.initKeyNames` runs headless (`Keyboard.create`, the field names; the GLFW key-name branch needs a window: the layout's names are UNKNOWN).
- OpenGL: the probe runs with `tests/original_probe/GlChecksAgent.java` (`-javaagent`, luagame only), which puts LWJGL's own capability check (`GL.getCapabilities()`, `Checks.CHECKS`) in front of every native `org.lwjgl.opengl` function, so a GL call without a context throws LWJGL's `IllegalStateException: No GLCapabilities instance set for the current thread. ...` instead of aborting the JVM in LWJGL's function-missing handler. No GL state is made up. The texture uploads the menu's Lua causes (`getVideo`, `Texture.getWhite`, `getTexture`) run in `RenderThread.queueInvokeOnRenderContext`, whose `RenderContextQueueItem.invoke` logs the exception and carries on, so the original's `OnMainMenuEnter` callback completes (`true`).
- `ModelManager.create` and `TileDepthTextureManager.init` abort the JVM without OpenGL (exit 134); `TileDepthMapManager.init` needs the latter's textures (NullPointerException): left out.
- `RandStandard`/`RandLua` take their seed from `SecureRandom` (`PZSeedGenerator`): the probe gives both a `CellularAutomatonRNG` with a fixed seed after `initShared`'s `init` (`{0,0,0,1}`, `{0,0,0,2}`), which the port uses too (nothing draws between).
- `Bullet.getPZBulletVersion` is a native library call: the measured value `"1.0.0.28"` is a constant in `zombie/core/core.rs`; `Core.getGitSha` is `"4a0e9546ec"` when `Core.IS_DEV` is false.

What the Lua does after `OnMainMenuEnter` (`MainScreen.lua:1686`): `MainScreen:instantiate` builds the main-menu UI, the options screen, character creation, the sandbox and server screens; both the original and the port run it to the end (`true`, compared line for line since 2026-11-26).

Probe inputs (luagame only; the locale applies to the original only):
- The main menu plan's gates (2026-11-26, Windows 11, JDK 27, rustc 1.100): `luaload` 104755, `luaserver` 271055, `luaclient` 146715, `luaboot` 155934, `translator` 119451, `luagame` 340482, `menudraw` 445 lines identical (one case per `oracle.sh` call). `sandbox` not run here: its input is a save of the isolated profile (`profile/Saves/Sandbox/2026-11-07_22-34-13/map_sand.bin`), which exists on the macOS machine only (`FAIL sandbox (java probe)`: NoSuchFileException). `sh tools/check.sh --quick`: `cargo fmt --check` fails only on `crates/zomboid-scene/src/scene.rs:1331` (formatting older than this work); clippy `-D warnings` fails on 30 lints older than this work (`chunks_exact_to_as_chunks` 19, `needless_range_loop`, `needless_late_init`, `too_many_arguments`, ... in assimp, erosion, zones, radio, `zomboid-content/src/rng.rs`; none in the files of the menu slices); the tests pass but `zomboid-engine --test oracle_hashes` (25 of 88 failed on Windows: the goldens were macOS hashes, e.g. `luaload`'s Rust output hashes to the Windows original's `cdb11536...`, the golden was `0597a268...`; `loot` exceeds Windows' command-line length). Fixed the same day: the goldens are per platform since (see "Golden hashes per platform").
- No slice cut (2026-11-26, branch feat/date-format, Windows): `LuaGameProbe`, `MenuDrawProbe` and pz-dump no longer cut anything; the whole `MainScreen:instantiate` (every screen it creates, to `startNormalMainScreen`) runs on both sides and `OnMainMenuEnter` returns `true` on both. `sh tools/oracle.sh luagame` → `OK   luagame: 340482 lines identical` (2026-11-26, Windows 11, JDK 27 probes, en_US), `menudraw` → `OK   menudraw: 445 lines identical` (the frame now draws the whole menu: 326 lines with the earlier cuts); `luaboot` 155934, `luaclient` 146715, `luaload` 104755, `luaserver` 271055, `translator` 119451 unchanged. A probe input pins the clock instead (`LuaGameProbe.clock`, pz-dump's `luagame_clock`, applied where the cut was): the JVM's default zone becomes UTC and `getInstance` in the global class table `PZCalendar` (also the global `Calendar`) returns `new PZCalendar(c)` for a GregorianCalendar in UTC at 1764163925123 ms, so MapSpawnSelect's save name is `2025-11-26_13-32-05` on both sides (the real client passes the host's wall clock to `MenuSession::boot`). Ported for the move: `zombie.util.PZCalendar` (`getInstance` at the platform's `current_time_millis`, `getTime`, `getTimeInMillis`, `setTimeInMillis`; LuaManager.exposeLuaCalendar's global `Calendar`), `java.util.Date`, `java.text.SimpleDateFormat(String, Locale)` (SimpleDateFormat.compile: letter runs, quotes, IllegalArgumentException for other letters) and `format(Date)` for the numeric fields y M d H k K h m s S (zeroPaddingNumber with English digits; `yy` keeps two digits), in UTC (`zombie::lua::exposed_calendar`); `Texture.getWhite` (`white = new Texture(32, 32, "white", 0)`; without a render context the GL upload throws after `white` is set, so the first call from Lua gives nil and the shared table gets no `white.png` entries, later calls give `white`: measured, the headless original's `ModInfoPanelDesc.tex` is nil); `ServerSettingsManager` (`zombie::lua::exposed_server_settings`: `instance` and `getServerSettingsManager()`, `getSettingsFolder` = getCacheDir's string with `File.separator` + `Server` (backslashes on Windows, measured in the dump), `readAllSettings` (the folder made with mkdirs; a settings `.ini` found would make a ServerSettings: not ported), `getSettingsCount`, `getSettingsByIndex`, `isValidName`, `getNameInSettingsFolder`, the length checks, `getSuffixes`); `getModDirectoryTable` (getAllModFolders; a listing not made yet is made without being kept, ZomboidFileSystem's `peek_all_mod_folders`). For menudraw's frame: `TextManager.MeasureFont` from Lua, `getGameTime()`/`GameTime.getInstance()` (`GameTime.instance`, the field initialiser's object) with `getMultiplier` (no IsoPlayer, so not the sleeping branch: 0.8 with the initial fields), `MainScreenState.getInstance()` = null (`instance` is set by MainScreenState.enter, which neither the probe nor the port's client runs, so MainScreen:prerender skips the logo block on both sides; the real game draws it: the port's client does not yet). Exposure spliced from the same day's Windows luaexpose measurement: `zombie.util.PZCalendar` (176), `zombie.network.ServerSettingsManager` (177), `zombie.GameTime` (178), `zombie.gameStates.MainScreenState` (179). UNKNOWN: a player's own time zone and locale (the port formats in UTC with English symbols), month/day names and the other pattern letters (not ported), ServerSettings objects (a cache with server settings files), mods in the cache's `mods` folder (none in the oracle's fresh cache).
- The previous cut (moved 2026-11-26, branch feat/world-map, Windows): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace `new` in the global class table `SimpleDateFormat` with a `LuaGameProbe$Cut` that throws `RuntimeException("slice cut: java.text.SimpleDateFormat.new")`, reached from `MapSpawnSelect:create` line 953 (`SimpleDateFormat.new("yyyy-MM-dd_HH-mm-ss", Locale.ENGLISH)`, whose `format(Calendar.getInstance():getTime())` becomes the save name entry's text and its table's `title`: the wall clock's date in the default time zone, so comparing past it needs both sides to read the same clock, a probe input not designed yet). `sh tools/oracle.sh luagame` → `OK   luagame: 284752 lines identical` (2026-11-26, Windows 11, JDK 27 probes, en_US), `menudraw` → `OK   menudraw: 326 lines identical`; the other Lua cases keep their counts (`luaboot` 155934, `luaclient` 146715, `luaload` 104755, `luaserver` 271055, `translator` 119451). Now compared: `MapSpawnSelectImage:instantiate` (the map panel's table with its `javaObject` UIWorldMap and `mapAPI` UIWorldMapV3) and `MapSpawnSelect:create` up to the save name entry. Ported for the move: `zombie.worldMap.UIWorldMap` (`zombie::world_map::ui_world_map`: `UIWorldMap(KahluaTable)` as a UIElement with its own fields `mapEditor` and `doStencil`, its `apiV3` object, `getAPI`/`getAPIv3`, `isMapEditor`/`setMapEditor`, `setDoStencil`, UIElement's methods on it; `render` does nothing for a hidden map and is not ported for a visible one), WorldMapRenderer's 49 boolean options in declaration order with their defaults, and UIWorldMapV1's `setBoolean`/`getBoolean` on the API object (an unknown name: nothing / false). Exposure spliced from the same day's Windows luaexpose measurement: `zombie.worldMap.UIWorldMap` (java class 171), `UIWorldMapV3` (172), `java.text.SimpleDateFormat` (173, for the cut), `java.util.Locale` (174, `Locale.ENGLISH` is evaluated before the cut is called) and `java.lang.Character` (175, the class of Locale's Character statics). UNKNOWN: the option values the Lua sets (internal to the renderer: no line of the dump shows them, and nothing before the cut reads them back); the map data, style, markers, symbols, view and drawing (not ported).
- The previous cut (moved 2026-11-26, branch feat/server-list, Windows): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace `new` in the global class table `UIWorldMap` with a `LuaGameProbe$Cut` that throws `RuntimeException("slice cut: zombie.worldMap.UIWorldMap.new")`, reached from `MapSpawnSelectImage:instantiate` (MapSpawnSelect.lua line 17, from `MapSpawnSelect:create` line 926, `MainScreen:instantiate` line 726): the world map element and its `getAPIv3` options, not ported. `sh tools/oracle.sh luagame` → `OK   luagame: 284647 lines identical` (2026-11-26, Windows 11, JDK 27 probes, en_US), `menudraw` → `OK   menudraw: 326 lines identical`; the other Lua cases keep their counts (`luaboot` 155934, `luaclient` 146715, `luaload` 104755, `luaserver` 271055, `translator` 119451). Now compared: the rest of `MultiplayerUI:create` after `refreshList` and what `MainScreen:instantiate` runs up to `MapSpawnSelect:create`. Ported for the move: `zombie.savefile.AccountDBHelper` `create` and `getServerList` (`zombie::savefile::account_db_helper`, rusqlite on the same file with the same SQL: `<cache>/db/ServerList.db`, the folder made with mkdirs, the `server` and `account` tables made when the file is new, `PRAGMA JOURNAL_MODE=TRUNCATE`, `setAutoCommit(false)` as the driver's `begin;`, the servers by most recent account logon with their accounts, the connection closed at the end; `getInt` as `sqlite3_column_int`, `parseDateTime` `yyyy-MM-dd HH:mm:ss`), the parts of `zombie.network.Server`/`Account` it sets (`zombie::network::server`), and the global `getServerList` (a table 1..n of Server objects). The oracle's scratch folder is shared by both sides and the probe runs first, so the oracle case covers the port opening the original's file; the port making the file was checked by a pz-dump run on a copy of the scratch without `db` (dump identical to the probe's, and the two `ServerList.db` files have the same `sqlite_master` and 0 servers, read with Python's sqlite3). The exposure of `zombie.worldMap.UIWorldMap` (java class 171) is spliced from the same day's Windows luaexpose measurement, for the cut. UNKNOWN (not ported or not reached: the server list is empty on a fresh cache): the Server and Account methods from Lua (the objects reach Lua as `zombie.network.Server` without a metatable), an account icon (a Texture from the BLOB: the port refuses it), the import of an old `<cache>/Lua/ServerList.txt` (`parseInputFile`: refused), Steam mode's `ServerListSteam.db`, `parseDateTime` beyond four-digit years.
- The previous cut (moved 2026-11-26, branch feat/colors, Windows): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace the global function `getServerList` (over `zombie.savefile.AccountDBHelper.getServerList`, the SQLite `ServerList.db` in the cache's `db` folder that the port does not have) with a `LuaGameProbe$Cut` that throws `RuntimeException("slice cut: getServerList (zombie.savefile.AccountDBHelper.getServerList)")`, reached from `MultiplayerUI:refreshList` (`MultiplayerUI:create` line 315). `sh tools/oracle.sh luagame` → `OK   luagame: 281766 lines identical` (2026-11-26, Windows 11, JDK 27 probes, en_US), `menudraw` → `OK   menudraw: 326 lines identical`; the other Lua cases keep their counts (`luaboot` 155934, `luaclient` 146715, `luaload` 104755, `luaserver` 271055, `translator` 119451). Without any cut the original's `OnMainMenuEnter` callback returns `true` (measured the same day, 340482 lines); without the cut the port's next stops after `namedColorToTable` were `PZMath.clamp_01` and `isPublicServerListAllowed` (both ported), then `getServerList`. Ported for the move: the exposure of `zombie.core.Colors` (java class 168, with `Colors$ColNfo` 169 and `Colors$ColorSet` 170; its Color statics are class 88) spliced from a Windows luaexpose measurement of the same day; its static Color fields are real `ColorObject`s with the original's values (`zombie::lua::exposed_colors`: one object per colour instance of the tables, so `Colors.White` and `GetColorByName("white")` are the same object, `Fuchsia`/`Aqua` the Magenta/Cyan ones); initShared gives the objects the colours ScriptManager's `XuiManager.ParseScripts` left (game colours set in place, new ones added); `GetColorByName`, `CB_GetColorByName`, `GetColorInfo`, `ColorExists`, `CB_ColorExists`, `GetColorsCount`, `CB_GetColorsCount`, `GetColorFromIndex`, `CB_GetColorFromIndex`, `GetColorNameFromIndex`, `CB_GetColorNameFromIndex` (an index out of range is ArrayList's `IndexOutOfBoundsException`); `ColNfo` with the constructor's copies (`getR/G/B`, `getRInt` = `(int)r * 255`, the cast binding first, `getHex`) and `getColor`/`getColorSet`/`getColorSetIndex`/`getName`; `ColorSet.getIndex`; `PZMath.clamp_01` (the `float` clamp to [0, 1], its only overload); `isPublicServerListAllowed` (`isDebugEnabled()` or, Steam mode being off, `true`). `namedColorToTable("ProgressYellow")` (CoopOptionsScreen) finds no colour on either side: x_colors.txt names it `C_ProgressYellow`, so env.lua's fallback `{1,1,1,1}` is what the compared UI holds. UNKNOWN (not ported, not reached): `GetRandomColor`/`CB_GetRandomColor` (Rand), `getNameFromColor` (HashMap order), `GetColorNames`/`CB_GetColorNames` (the live lists), `AddGameColor` from Lua; a Lua `set` on a Colors colour before initShared would be overwritten by initShared's values in the port.
- The previous cut (moved 2026-11-26, branch feat/credits-role-group, Windows): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace the global function `namedColorToTable` (media/lua/shared/env.lua, the helper over `zombie.core.Colors.GetColorByName`; the port does not expose `zombie.core.Colors` yet, so the cut cannot sit inside its class table) with a `LuaGameProbe$Cut` that throws `RuntimeException("slice cut: namedColorToTable (zombie.core.Colors.GetColorByName)")`. `sh tools/oracle.sh luagame` → `OK   luagame: 280000 lines identical` (2026-11-26, Windows 11, JDK 27 probes, en_US), `menudraw` → `OK   menudraw: 326 lines identical`; the other Lua cases keep their counts (`luaboot` 155934, `luaclient` 146715, `luaload` 104755, `luaserver` 271055, `translator` 119451). Without any cut the original's `OnMainMenuEnter` callback returns `true` (measured the same day): `MainScreen:instantiate` runs to its end headless. Now compared: all of `CreditsScreen:create` (`doCreditsText` over every role group, role and name, the translator credits, then `ISRichTextPanel:paginate`) and what `MainScreen:instantiate` runs after it up to the cut. Ported for the move: `zombie.core.CreditsName`, `CreditsRole` and `CreditsRoleGroup` (`zombie::core::credits_*`: the constants in declaration order, `getName`, `getSort` = the given sort or the last word of `name.split(" ")`, upper-cased; `getNames` sorted by `getSort` with a stable sort unless declared unsorted, as FOUNDERS; the `credits_role.`/`credits_role_group.` titles; `getLogo`; `getRoles`), `CreditsRoleGroup.getAll`, `CreditsRole.getTranslatorCredits` (`Files.walk` of `media/lua/shared/Translate` at depth 1 in the file system's order, every language folder other than the default with a non-empty `Translator` string in `Credits_Translator.json`, split at newlines; the DebugLog lines of its failure paths are kept by the port but not printed), the `List.of`/`Stream.toList` lists they return (`ImmutableCollections$ListN`/`List12`, whose `size`/`get` Kahlua finds in `java.util.List`'s metatable through the superclass chain; the port's `is_instance` now follows superclasses and interfaces like `Class.isInstance`), and `isDesktopOpenSupported` (`return true`). Exposure spliced from a Windows luaexpose measurement: `zombie.core.CreditsRole` (java class 164), `zombie.core.CreditsName` (165), `java.util.List` (166) and the class of CreditsRole's `Path` statics (167, `sun.nio.fs.WindowsPath` on Windows, `UnixPath` elsewhere). `tools/gen_lua_expose.py` now decodes the probe's `\uXXXX` escapes in string keys (four CreditsName constants have non-ASCII names, e.g. `NICOLÁS_SOSA_IALAZZO`; no earlier key had one). Measured: the original's `PZMath.clamp` overload is a property of the JVM run, as noted below: one of four Windows luagame runs took the `float` overload (`viewDimensions.previewHeight` 396.0 instead of 396.00000000000006, and the panels laid out from it), the other three the `double` one that the port follows. UNKNOWN: `getTranslatorCreditsList` called from Lua (not ported), `CreditsRoleGroup.values`/`valueOf`.
- The previous cut (moved 2026-11-25, branch feat/laststand): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace `getAll` in the global class table `CreditsRoleGroup` with a `LuaGameProbe$Cut` that throws `RuntimeException("slice cut: zombie.core.CreditsRoleGroup.getAll")`, reached from `CreditsScreen:create`'s `doCreditsText` (`MainScreen:instantiate` line 718). `sh tools/oracle.sh luagame` → `OK   luagame: 273281 lines identical` (2026-11-25, Linux; 273362 with the intermediate cut at `getVideo`), `menudraw` → `OK   menudraw: 326 lines identical`. `LastStandPlayerSelect:create` (no saved players on a fresh cache) and all of `SandboxOptionsScreen:create` (the five vanilla presets, each a `SandboxOptions.new()` with `loadGameFile`, then `settingsToUI` of the selected one) and all of `NewGameScreen:create` (with its preview video) are now compared. Ported for the move: `getVideo` (`VideoTexture.getOrCreate` without the Bink player: a video file that exists counts as opened, measured in luagame's state with an ad hoc probe: `getVideo("Apocalypse.bik", 1920, 658)` gives `VideoTexture{ name:"null", w:1920, h:658 }`; UNKNOWN: a missing file, taken as null), `getLastStandPlayersDirectory`, `getLastStandPlayerFileNames` (`<cache>/Lua/LastStand`, made when missing), `getSandboxPresets` (`<cache>/Sandbox Presets`, the `.cfg` names sorted), `SandboxOptions.loadGameFile` on any SandboxOptions object, the sandbox option objects of any SandboxOptions (not only `SandboxOptions.instance`; `getNumOptions`/`getOptionByIndex`/`getOptionByName` on the receiver), `getValue` of the boolean, double, integer and enum options, `PZMath.clamp` (the `double` overload: measured in luagame's state with an ad hoc LuaGameProbe that wraps the function, `clamp(431.8125, 0, 396.00000000000006)` = 396.00000000000006; MultiLuaJavaInvoker takes the first overload in getMethods() order a Double fits, and a standalone exposer of PZMath alone reached the `float` one, 0.10000000149011612 for `clamp(0.1, 0, 0.7)`: the order is a property of the JVM run, UNKNOWN in the real game). Exposure spliced from the Linux measurement: `zombie.core.math.PZMath` (java class 161), `zombie.core.textures.VideoTexture` (162), `zombie.core.CreditsRoleGroup` (163, for the cut). UNKNOWN: `listFiles()` order with several LastStand or preset files (the port reads the directory in the platform's order; the presets are sorted afterwards, the LastStand names are not); `loadGameFile`'s catch of a Lua error (the port propagates it). The previous cut (branch feat/traits): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace the global function `getLastStandPlayerFileNames` with a `LuaGameProbe$Cut` that throws `RuntimeException("slice cut: zombie.Lua.LuaManager$GlobalObject.getLastStandPlayerFileNames")`, reached from `LastStandPlayerSelect:createPlayerList` (`MainScreen:instantiate` line 715, the screen after the profession screen). `sh tools/oracle.sh luagame` → `OK   luagame: 234261 lines identical` (2026-11-25, Linux), `menudraw` → `OK   menudraw: 326 lines identical`. OnGameBoot's `DoTraits`/`DoProfessions` now run over the trait and profession definitions on both sides (descriptions rewritten with the XP boosts), and all of `CharacterCreationProfession:create` (profession, trait and bad-trait lists, `onSelectProf` of the first profession) is compared. Ported for the move (`zombie::lua::exposed_definitions`): `CharacterTraitDefinition.getTraits`/`getCharacterTraitDefinition` and `CharacterProfessionDefinition.getProfessions`/`getCharacterProfessionDefinition` over the script definitions (`Shared.traits`/`professions`, one Lua value per definition), their getType, getUIName, getLabel, getLeftLabel, getRightLabel, getCost, getDescription, setDescription, getXpBoosts (a `java.util.HashMap` of Perk to `java.lang.Integer`), getGrantedTraits, and the trait's isFree, getMutuallyExclusiveTraits, isMutuallyExclusive; `transformIntoKahluaTable`; `Integer.intValue`; `isMultiplayer` (false); `SurvivorDesc.setProfessionSkills`/`setCharacterProfession`. Exposure spliced from the Linux measurement: `java.lang.Integer` (class 124, already listed). UNKNOWN: `getXpBoosts` returns a new map object per call in the port (the original's is the definition's own map: same contents, other identity); `getMutuallyExclusiveTraits` returns a copy (the original's live list). The previous cut (branch feat/textbox):  `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace `getTraits` in the global class table `CharacterTraitDefinition` with a `LuaGameProbe$Cut` (a named class on both sides: a lambda's class name carries an address the dump prints) that throws `RuntimeException("slice cut: zombie.characters.traits.CharacterTraitDefinition.getTraits")`, reached from `CharacterCreationProfession:create`'s trait lists (`MainScreen:instantiate` line 714, `charCreationProfession:create`; a cut at `getProfessions` instead showed the original's 49-item trait list against the port's empty one); the same cut fails OnGameBoot's `BaseGameCharacterDetails.DoTraits` on both sides. `sh tools/oracle.sh luagame` → `OK   luagame: 232576 lines identical` (2026-11-25, Linux; 231754 with the intermediate cut at `SurvivorDesc.getHumanVisual`), `menudraw` → `OK   menudraw: 326 lines identical`. All of `CharacterCreationMain:create` now runs and is compared. Ported for the move: `UITextBox2` (`zombie::ui::ui_text_box2`: the constructor without a frame, `SetText`, `update` without the blink timer, `Paginate` with wrapping, the setters/getters ISTextEntryBox calls, `unfocus`/`clearInput` with their Lua callbacks; a frame (UINineGrid), `render` (an error for a visible box) and input are not ported; in a UI frame its `update` replaces UIElement's), `getAllVoiceStyles` and `VoiceStyle` (`VoiceStyles.init` in initShared), `SurvivorDesc.getCommonHairColor`, the `ImmutableColor` getters, `ColorInfo.set` (both overloads) and `toColor`, `getAllHairStyles`, `getAllBeardStyles`, `getHairStylesInstance`/`getBeardStylesInstance` with `FindFemaleStyle`/`FindMaleStyle`/`FindStyle` and the HairStyle/BeardStyle getters (`zombie::lua::exposed_creation`), `SurvivorDesc.getHumanVisual` with HumanVisual's skin index, body hair, body visuals by item type, hair/beard colours and models (lazy getters, as `copyFrom` runs them), `SandboxOptions.getAllClothesUnlocked`; exposure spliced from the Linux measurement: UITextBox2 (153), VoiceStyle (154), ImmutableColor (155), HairStyles/HairStyle/BeardStyles/BeardStyle (156-159), HumanVisual (160). Known gap, not shown by the dump: in the original's client state `CharacterTraitDefinition.getTraits()`/`CharacterProfessionDefinition.getProfessions()` return the script definitions, and OnGameBoot's DoTraits rewrites each trait's description in Java; the port's lists are empty (the next slice). UNKNOWN: identity of the ImmutableColor objects getHairColor returns (the original's are the HairCommonColors elements).
- The cut before (2026-11-25, see the next entry; it was `UI3DModel.setState`, 228482 lines, then `IsoSurvivor.new`, 228732 lines, then `UI3DModel.setSurvivorDesc`, 228733 lines): now `LuaGameProbe.cut` and pz-dump's `luagame_cut` replace `new` in the global class table `UITextBox2` with a function that throws `RuntimeException("slice cut: zombie.ui.UITextBox2.new")`, reached from `ISTextEntryBox:instantiate` (line 41) for the forename entry (`CharacterCreationMain:createNameAndGender`, line 599, from `create` line 215). `sh tools/oracle.sh luagame` → `OK   luagame: 228931 lines identical` (2026-11-25, Linux), `menudraw` → `OK   menudraw: 326 lines identical`. The dump gained a `VISUAL` line (both sides): `MainScreen.instance.desc`'s HumanVisual fields read as fields (hair and beard models, the four hair/beard colours as raw float bits, skin texture index and name) and `OutfitRNG.getSeed()`. Ported for the move: `UI3DModel.setSurvivorDesc` → `AnimatedModel.setSurvivorDesc` (`zombie::ui::ui_3d_model`) up to `HumanVisual.copyFrom`, whose lazy getters (`zombie::core::skinnedmodel::visual::human_visual::LiveHumanVisual`: getHairColor through `HairOutfitDefinitions.getRandomHaircutColor`, getNaturalHairColor, getNaturalBeardColor, getHairModel through `HairStyles` and `getRandomFemaleHaircut`/`getRandomMaleHaircut`, getBeardModel through `BeardStyles.getRandomStyle`, getSkinTexture) fill the descriptor's visual; `HairStyles.init`/`BeardStyles.init` (`media/hairStyles/*.xml` by JAXB rules, in initShared after ClothingDecals; mods not ported); `HairOutfitDefinitions` for a null outfit only (`zombie::characters::hair_outfit_definitions`; an outfit name is not ported); `Item.InstanceItem`'s OutfitRNG save/seed/restore in `create_item` (the restore `setSeed(getSeed())` re-seeds OutfitRNG from its own state, so after the first item it is no longer all zero); `SandboxOptions.getAllClothesUnlocked`; `SurvivorDesc` get/set of forename, surname, torso, voice prefix/type/pitch, `getFullname`, `isFemale`/`setFemale`, `getID`; the `UITextBox2` exposure spliced into `exposed_table.rs` (java class 153). Measured on the original (ad hoc probes, not kept): without the cut it runs `OnMainMenuEnter` to the end headless (`MainScreen.lua:1686 true`, 340481 lines); `setSurvivorDesc` called from Java throws `IndexOutOfBoundsException: Index 0 out of bounds for length 0` in `HumanVisual.getSkinTexture` (PopTemplateManager's skin lists are filled by `ModelManager.create`, which the headless probe cannot run), and called from Lua it returns normally because `MethodCaller.call` logs and swallows the exception; replacing it with a no-op instead makes the original fail later (`disableBtn`: `skinColors[getSkinTextureIndex() + 1]` is nil with index -1), which is how the descriptor's visual was found to be what the Lua reads back. So the skin index after the first call is `OutfitRNG.Next(0)` = 0, and each later call flips it (index == size 0 steps back to -1, -1 draws 0 again). UNKNOWN: the real game's run, where the skins exist and setModelData goes on (model instance, AdvancedAnimator: not ported, `Err`); the identity of the hair colour object (the port keeps the value, the original the list's ImmutableColor).
- The previous cut (2026-11-25): `LuaGameProbe.cut` and pz-dump's `luagame_cut` replaced `setSurvivorDesc` in the method table (`__index`) of UI3DModel's class metatable (`KahluaUtil.getClassMetatables`, keyed by the class) with a function that throws `RuntimeException("slice cut: zombie.ui.UI3DModel.setSurvivorDesc")`, reached from `self.avatarPanel.avatarPanel:setSurvivorDesc(MainScreen.instance.desc)` (`CharacterCreationMain:setAvatarFromUI`, line 2116, from `createAvatar` line 2112, `create` line 186; `ISUI3DModel:setSurvivorDesc`, line 101, `self.javaObject:setSurvivorDesc`). `sh tools/oracle.sh luagame` → `OK   luagame: 228733 lines identical` (2026-11-25, Linux; the line gained is `CharacterCreationMain.instance.parent.avatar = userdata zombie.characters.IsoSurvivor`); `menudraw` stays `OK   menudraw: 326 lines identical`. Ported for the move (`zombie::characters::iso_survivor`): `IsoSurvivor(SurvivorDesc, IsoCell, int, int, int)` with a null cell at 0,0,0 and the part of IsoLivingCharacter/IsoGameCharacter/IsoMovingObject/IsoObject construction that draws, creates an item or sets a field the Lua reaches, in the original's order: `IsoMovingObject.idCount` and `IsoGameCharacter.instanceId`, `patience = Rand.Next(20, 150)`, the position, `inventory.setExplored(true)`, `bareHands = InventoryItemFactory.CreateItem("Base.BareHands")`, InitSpriteParts (legs sprite name = the torso, `useParts`), `speakColour` (three `Rand.Next(200) + 55`, `Color(int, int, int, int)`), `finder.maxSearchDistance = 120`, `neightbourUpdate = Rand.Next(20)`, Dressup (nothing: `wornItems` is still null), the OnCreateSurvivor and OnCreateLivingCharacter events (their callbacks protected), then `initWornItems("Human")` / `initAttachedItems("Human")`; `IsoGameCharacter.getDescriptor`/`getInventory`; `ItemContainer.AddItem(String)` and `InventoryItemFactory.CreateItem(String)` for Normal and Weapon scripts without components or OnCreate (InstanceItem's OutfitRNG seed draw, then the id draw; other classes are refused as not ported); the global `ZombRand` (both overloads, on RandLua); the `ItemContainer` exposure spliced into `exposed_table.rs` from the Linux measurement (java class 152). The draws were measured in the original with an ad hoc probe (a tracing CellularAutomatonRNG with the same seeds around `IsoSurvivor.new`): Rand draws patience, BareHands (2), speakColour (3), neightbourUpdate, then BaseballBat (2) inside the OnCreateSurvivor handler (`BaseGameCharacterDetails.CreateCharacterInstance`: `ZombRand(0, 6)` on RandLua, `s:getInventory():AddItem("Base.BaseballBat")`), and the inventory holds the bat; no other draw. The port makes the same draws by its code; the generators' state after them is not part of the dump (UNKNOWN by oracle). Not modelled (no draw, nothing the Lua reads here): the sprite, state machine, chat element, path finder, file watcher, ECS components, variable callbacks, `desc.setInstance` (the descriptor's back reference). Everything before the cut is compared: the UI tree, the Lua globals and the Java statics.
- The JVM locale: only the original's JVM gets `-Duser.language=en -Duser.country=US` (tools/oracle.sh); the port gets no locale input, its Translator hard-codes `en` (PLACEHOLDER). On a fresh cache InitDisplay sets the language option from `user.language`, so a pt_BR machine otherwise gives a Portuguese menu in the original only.

Ported on the way (2026-11-23):
- `JoypadButton.getButtons` and `JoypadAxis1d/2d.getAxes`
- `typeof`
- the `LogSeverity` exposure
- `DebugType.printStackTrace` (log only)
- the controller bindings' `findBindings`, thresholds and `getNameTranslationKey`s
- `Input`'s controller slots (all null headless; argued from the code, not measured) with `getControllerCount`, `isControllerConnected` and `Core.setOptionActiveController`
- `Core.getMpTextColor` (three `Rand` draws)
- `triggerEvent(String)`
- `SurvivorFactory.CreateSurvivor`
- `UI3DModel.new`
- `UIManager.toTop` kept in the published static list (`bringToTop`)

The `LogSeverity` and `UI3DModel` entries of `exposed_table.rs` come from a Linux measurement spliced into the macOS one: a full regeneration on Linux reorders 854 method tables.

Past the cut, not ported. These are the Java functions the original's Lua calls during `OnMainMenuEnter` and the port lacks, measured by wrapping every exposed JavaFunction (about 100), by group:
- Professions and traits: ported 2026-11-25 (branch feat/traits, see the cut above). `LastStandPlayerSelect` and the sandbox presets screen: ported 2026-11-25 (branch feat/laststand). `NewGameScreen` with `getVideo`: ported 2026-11-25. Next (the cut): the credits, `CreditsRoleGroup.getAll`/`getTitle`/`getLogo`/`getRoles`, `CreditsRole` (`LOCALIZATION`, `getTranslatorCredits`), `CreditsName.getName`, `getTextOrNull`; then the screens `MainScreen:instantiate` creates after it (load, online coop, multiplayer, connect popups, world select).
- Animated character: AnimatedModel.setModelData past `HumanVisual.copyFrom` (model instance, AdvancedAnimator; not reached headless). (`UI3DModel` setState, setDirection, setIsometric, setDoRandomExtAnimations, setZoom, setYOffset, setSurvivorDesc up to copyFrom: ported 2026-11-25; `IsoSurvivor.new`, getDescriptor, getInventory, `ItemContainer.AddItem`, `ZombRand`: ported 2026-11-25.)
- Character creation: `SurvivorDesc` getters and setters (getHumanVisual and the rest; forename, surname, torso, voice, isFemale, setFemale, getFullname, getID ported 2026-11-25; getCommonHairColor, setProfessionSkills, setCharacterProfession); `HumanVisual` (skin texture, hair and beard models, hair colour, body visuals); `HairStyles`/`HairStyle` (FindFemaleStyle, isNoChoose, getAllHairStyles); `VoiceStyle` (getAllVoiceStyles, getName, getBodyTypeDefault); `ImmutableColor`/`ColorInfo` conversions; `CharacterTraitDefinition`/`CharacterProfessionDefinition` UI getters; `PerkFactory.getPerkName`; `transformIntoKahluaTable`; `getLastStandPlayerFileNames`; `getSoundManager`.
- Text boxes: `UITextBox2` ported 2026-11-25 without a frame (UINineGrid) or render.
- Sandbox and server screens: `SandboxOptions.loadGameFile`, `getSandboxPresets`, the option objects' getName/getType/getValue/getValueAsString, `PZMath.clamp`/`clamp_01`, `getServerSettingsManager`/`getSettingsFolder`, `ServerOptions.new`, `getServerList`, `isPublicServerListAllowed`, `getServerAddressFromArgs`, `getModDirectoryTable`, `deleteAllGameModeSaves`.
- Credits, map and misc: `CreditsRoleGroup`/`CreditsRole`/`CreditsName`, `getTextOrNull`, `getVideo`, `Texture.getWhite`, `UIWorldMap` and `UIWorldMapV3.setBoolean`, `SimpleDateFormat`/`PZCalendar`, `Colors.GetColorByName`, `isDesktopOpenSupported`, `isSteamRunningOnSteamDeck`, `Core.getInstance`/`getOptionDoVideoEffects`/`getOptionStreamerMode`/`isPopulateServerListOnStart`.

Compared: the `luaboot` lines (order of the 1101 files loaded, every global and key added to an init table, every event handler, the Java state the scripts filled, the closures' upvalues, every `BOOT` line with the callback results), `STATIC <class>.<field>` lines for the static collections changed since the init snapshot, and the UI section. Ported for it: the client's startup (`zombie/game_window.rs`: `ClientStartup`, `Shared`; `PerkFactory.init`; `CharacterTraitDefinition`/`CharacterProfessionDefinition`; `ScriptManager` buckets, `Item.tags`; `CellularAutomatonRNG`), `UIElement` (full state and every method the Lua calls, `UIManager.AddUI/RemoveElement/clearArrays`, `UITransition`, `GameWindow.doRenderEvent`), `Core` (the 158 `newOption`/`newFakeOption` fields as ported `ConfigOption`s in `zombie/core/core_options.rs`, generated by `tools/gen_core_options.py` with the 241 one-line accessors; the colour options, key maps `addKeyBinding`/`getKey`/`reinitKeyMaps`, `getScreenModes`, `saveOptions` through `ConfigFile.write` into `<cache>/options.ini`, `getVersion`/`getGitSha`/`getBulletVersion`), `PerformanceSettings`, `SystemDisabler`, `MapGroups` (full: `createGroups`, `checkMapConflicts`, `addMissingVanillaDirectories`), `Keyboard.getKeyName`, `SandboxOptions.new`, `Translator.getAvailableLanguage`/`getLanguage` and `Language`, `zombie.core.Color`, the `VoiceManager` Lua table, `LuaManager`'s `cacheFileExists`/`getFileReader`/`getFileWriter` with `BufferedReader` and `LuaFileWriter`, `getLatestSave`/`getFullSaveDirectoryTable`, `DebugType.trace`. The exposure table gained `java.io.BufferedReader` and `LuaFileWriter` (`tools/gen_lua_expose.py`, same measurement). The files the port writes into the scratch cache dir equal the original's: `Lua/keysB42.ini`, `Lua/screenresolution.ini` (empty in the original's run, measured), `options.ini` (byte-identical, `cmp`), the `Saves` folder; the original also writes `Crafting/AllRecipes.txt`, `messaging/DebugOptions_list.xml` and `mods/*.txt`, which the port does not write (the Java steps that make them, the recipe, debug-option and mod-list code, are not part of the port's startup; the probe's comparison does not read them).

UNKNOWN:
- Whether the original's `getScreenModes` throws or only finds no mode without a display (either way the table is empty and the file empty).
- `LuaFileWriter` buffering: the port writes the text when the writer is closed; the original's encoder flushes earlier when its buffer fills, and loses a last buffer that is never closed. `BufferedReader` decodes the whole file at once (malformed UTF-8 becomes U+FFFD as in Rust, not checked against the JDK's ranges).
- `os.name` is taken from the build host (`macos` removes no option; others drop the two macOS-only options when writing `options.ini`): measured on macOS only.
- The methods the options screen would reach after the `getKeyName` stop (`setResolutionAndFullScreen`, `setOptionVSync`, the sound and voice setters, `setFramerate`, `zoomLevelsChanged`, ...) are not ported: their Java needs a window or a sound system.
- `HashSet` order of `JoypadManager.activeControllerGuids` (empty here).

## The game's boot events on the ported Lua VM (2026-11-16)
`sh tools/oracle.sh luaboot` → `OK   luaboot: 155934 lines identical`. What the original runs after loading its Lua on the way to the main menu, read from the decompiled `GameWindow` and game states: `GameWindow.init` ends with `LuaManager.LoadDirBase()` (shared, client), `ZomboidGlobals.Load()` and `triggerEvent("OnLoadSoundBanks")`; `GameWindow.enter` loads the texture packs and models, then `triggerEvent("OnGameBoot")`; then the state machine `initShared` filled enters `TISLogoState` (fires nothing), `TermsOfServiceState` (`triggerEvent("OnGameStateEnter", this)`, then `exit = true` unless Lua made its window) and `MainScreenState` (`triggerEvent("OnMainMenuEnter")`). The new probe `LuaBootProbe` (reusing `LuaLoadEnvProbe`'s load and report; `game_case` now compiles a probe with `-sourcepath tests/original_probe`) runs the original standalone: the client load (`shared client`), then those steps in that order; each event runs as `Event.trigger` does, every callback through `LuaManager.caller` on `LuaManager.thread`, by `pcall` so that each callback's result is printed (`BOOT <event> <n>`, then each callback `true`, or `false` with the error message). Measured ad hoc: the real `LuaEventManager.triggerEvent` / `TermsOfServiceState.enter()` path leaves a byte-identical report (all lines but the `BOOT` ones). `pz-dump luaboot` does the same on the port with its port of `Event.trigger` and `LuaEventManager.checkEvent`/`triggerEvent`. Compared after the events: everything `luaclient` compares (globals, added keys, event callbacks, Java state), then `ZomboidGlobals`' 41 static numbers (raw bits), `ObservationFactory.observationMap` (8 observations with their mutually exclusive lists), `SurvivorDesc`'s 11 trouser and 20 hair colours (raw float bits: `Color(r, g, b, a)` clamps to [0, 1], `ImmutableColor(r, g, b, a)` takes `Math.min(x, 1)`), `ScriptManager`'s `tagToItemMap` (the 10 tags `getItemsTag` was asked for, each list empty), the `TermsOfServiceState` flags, and a new upvalue section: the upvalues of every closure printed (1109 have any), then of the closures found in them, which is where the boot handlers keep their state (`ISMoveableDefinitions`' `instance` with its tool, material, scrap and repair definitions; `ISRadioInteractions`' instance; `DebugDemoTime`'s screen size 1280x720). The original's results standalone: `OnLoadSoundBanks` (1 callback, `SoundBanks.lua:368`) fails with `attempted index: addVoice of non-table: null` (`getFMODSoundBank()` is `BaseSoundBank.instance`, made by `GameWindow.mainThreadInit`, not run here); the 13 `OnGameBoot` callbacks all succeed (moveable definitions, traits, professions, observations, 3799 surnames, 1320 female and 993 male forenames as `SurvivorSurname_X`/`SurvivorName_X` because no translation is loaded, trouser and hair colours, radio interactions, the erosion debug screen size, the search-mode key bindings); `OnGameStateEnter` (1 callback, `ISTermsOfServiceUI.lua:174`) marks the state created (`fromLua0("created")`), finds terms version -1 (no `options.ini`) below 1, builds the window (`ISPanelJoypad` → `UIElement.new` and its setters) and fails in `createChildren` with `__add not defined for operands` (the large font height is nil, no font before `TextManager.Init`), so the state stays (`created` true, `exit` false); `OnMainMenuEnter` has no callback here (`MainScreen.lua` stops at line 12 while loading, `FONT_HGT_SMALL + 6` on a nil height, before it adds `LoadMainScreenPanel`). Ported for it (`zombie/lua/exposed_boot.rs` and their classes): `Event.trigger`, `LuaEventManager.checkEvent`/`triggerEvent`, `zombie.ZomboidGlobals.Load`, `zombie.gameStates.TermsOfServiceState` (`fromLua0`, the end of `enter`), `zombie.characters.traits.ObservationFactory` (`addObservation`, `setMutualExclusive`), `SurvivorFactory.addSurname`/`addFemaleForename`/`addMaleForename` (`Translator.getText` of the prefixed name), `SurvivorDesc.addTrouserColor`/`addHairColor`, `ColorInfo.toColor`/`toImmutableColor`, `Color(float, float, float, float)`, `ImmutableColor(float, float, float, float)`, `PerkFactory.getPerkName` (a perk's name is its id until `PerkFactory.init`), `ScriptManager.getItemsTag` (the per-tag cache), `CharacterTraitDefinition.getTraits` and `CharacterProfessionDefinition.getProfessions` (new empty lists: the definitions come from `ScriptManager.Load`), `zombie.ui.UIElement` (constructors, `setX`/`setY`/`setWidth`/`setHeight`, the four anchors, `setWantKeyEvents`, `setWantExtraMouseEvents`, `setForceCursorVisible`, `setConsumeMouseEvents`), `Core.getScreenWidth`/`getScreenHeight` (`Core.width`/`height`, 1280x720) and `getTermsOfServiceVersion` (-1), the globals `getFMODSoundBank` (nil), `getScriptManager`, `instanceof` and `getISUIStackTrace` (nil without `Core.debug`). The exposure grows to 99 classes (3360 method names): the above plus `TermsOfServiceState` and `UIElement`. `luaload` (104755), `luaserver` (271055) and `luaclient` (146715) stay identical. Not reproduced (this state, the original's as well): `GameWindow.initShared` before `LoadDirBase` (`PerkFactory.init`, `ScriptManager.Load`, the trait and profession scripts, `Translator.loadFiles`), so in the real game the perk names, trait/profession descriptions, item lists and names differ from this standalone state; the sound bank (`mainThreadInit`), textures and models (`enter`); the events of every frame from the first one (`OnRenderTick` in `JoyPadSetup.lua`, `OnPostUIDraw` in `TutorialSetup.lua`, `MainScreenState.update`'s `OnFETick`): the frame loop is not ported; the terms window past `createChildren` and the main menu (`LoadMainScreenPanel`), which need fonts after `TextManager.Init` and `UIManager`. UNKNOWN: `instanceof` with a superclass or interface name (the port's classes carry no hierarchy; it answers false); `UIElement.toString` (`tostring` of its table) and `HashMap.toString` of `observationMap`; the real game's boot with an `options.ini` that accepted the terms (version 1: the window is skipped and `exit` is set).

## XUI scripts (UI skins, styles, layouts) by direct port (2026-11-16)
`sh tools/oracle.sh xui` → `OK   xui: 98089 lines identical`. The booted original server (`XuiProbe` in `ServerHarness`) against the port (`pz-dump xui`). Compared, every instance field by reflection in declaration order (hash maps by sorted key, floats/doubles with `Float`/`Double.toString`, colours as rgba): the six XUI script lists of `ScriptManager` sorted by full type (`getAllXuiConfigScripts`: 1, `project_zomboid` with its 8 var-type key lists; `getAllXuiLayouts`, `getAllXuiStyles`, `getAllXuiDefaultStyles`, `getAllXuiColors`: 0, vanilla has no `xuiLayout`, `xuiStyle`, `xuiDefaultStyle` or `xuiGlobalColors` block, only comments mention them; `getAllXuiSkinScripts`: 4) with module, enabled/debugOnly, `scriptVersion` (`PZHash.murmur_64`) and body count; per skin script its imports, default and 238 aliased entity UI scripts (`displayName` through `Translator.getRecipeName` with the spaces removed, components by `ComponentType.valueOf`, `listOrderZ`/`enabled` with their set flags), the style blocks of 50 Lua classes (unnamed and named blocks, surrounding quotes trimmed, empty/`nil`/`null` stored as null) and its `colors` block (`r:g:b:a` and `rgb:` forms). Then the static state `XuiManager.ParseScripts` leaves: `XuiLuaStyle.ALLOWED_VAR_TYPES` and the var registry (229 keys from the config, each an `XuiVar` subclass with its default: Boolean false, Double 0.0, FontType `UIFont.Small`, the others null), every static field of `XuiManager` (`parseOnce`/`hasParsedOnce` false after `loadScripts`' `setParseOnce(false)`, the layout/style maps and lists empty), and the 4 `XuiSkin`s (`default`, `electric_common`, `fluid_separator`, `skin_furnace_processor`; the last three import `default`): imports, 36 colours, the default and 238 entity UI styles (a new one starts as a copy of the default; icons stay null, `Texture.trygetTexture` returns null on a server), and per Lua class the default style and named styles (77 in `default`) with every var in list order: `vars` follows the `HashMap` order of each block's keys (`java::hash_map_order`), a named style starts with a copy of the default style's vars, colours resolve through the skin's map, then `Colors.GetColorByName` (`Lime`, `Crimson`), then the `r : g : b : a` form; font names drop a `UIFont.` prefix. Last, the 144 names of `zombie.core.Colors` in order (2 game, 142 standard; no name repeats, in any case) with `GetColorByName` (lower-cased lookup) and `GetColorInfo`'s set, and the 25 colour-blind ones with their values.

Ported: `zombie.scripting.objects.XuiConfigScript`, `XuiColorsScript`, `XuiLayoutScript` (`Load` keeps the text), `XuiSkinScript` (with `EntityUiScript`, `ComponentUiScript`, `StyleInfoScript`), a shared `BaseScriptObject` (`InitLoadPP`, `LoadCommonBlock`, `calculateScriptVersion`), `zombie.scripting.ui.XuiManager` (`ParseScripts`, `GetSkin`, `GetDefaultSkin`, `GetLayoutScript`, `GetStyleScript`, `GetDefaultStyleScript`, `setParseOnce`, `reset`), `XuiSkin` (`Load` with imports, `LoadColors`, the default/named style and entity loaders, `color`, `get`, `getDefault`, `getEntityUiStyle`, `getComponentUiStyle`, `EntityUiStyle`/`ComponentUiStyle`/`StyleInfo`), `XuiLuaStyle` (`ReadConfigs`, `loadVar`, `copyVarsFrom`, `addVar`, every `XuiVar` subclass's `fromString`/`copy`/`getValueString`), `XuiVarType`, `XuiAutoApply`, `XuiScriptType`, `zombie.core.Colors` (the static tables, `AddGameColor`, the lookups) and `zombie.entity.ComponentType` (names and ids). In `ScriptManager.load` the six XUI buckets load after the timed actions (`ScriptBucket.LoadScripts`: ResetExisting for all but xuiSkin, whose 251 bodies of `default` amend one script), then `ParseScripts` runs once in PostLoadScripts. Re-run after the change: `items` (5092 lines), `recipes` (33693), `vehicles` (354986), `scriptparser` (196) all OK, goldens unchanged.

Lua-facing API the client scripts call (for the Lua wiring): `XuiManager.GetDefaultSkin` (ISXuiSkin, ISEntityUI, ISEntityBuildMenu), `XuiManager.GetSkin`, `XuiManager.GetLayout` (ISXuiBuilder), `XuiManager.GetLayoutScript`, `GetStyleScript`, `GetCombinedScripts` (XuiDebugWindow); on a skin `get(luaClass, style)`, `getDefault(luaClass)`, `color(name)`, `getEntityUiStyle`, `getEntityDisplayName`, `getComponentUiStyle` and `instanceof(skin, "XuiSkin")`; on a style `getVars`, `getVar`, `getXuiLuaClass`; on a var `getLuaTableKey`, `getType`, `isValueSet`, `value`, `getValueString`, `getAutoApplyMode`, `getR`/`getG`/`getB`/`getA`, `getTexture`; on entity/component UI styles `getDisplayName`, `getIcon`, `getLuaPanelClass`, `getListOrderZ`, `getXuiStyle`, `getLuaWindowClass`, `getBuildDescription`, `getDescription`, `getLuaOpenWindow`, `getLuaCanOpenWindow`, `isEnabled`; the enums `XuiAutoApply` (No, IfSet, IfSetAndKeyExists, Forbidden) and `XuiVarType` (Color, Function, StringList, Texture, Vector). None of it is exposed to the ported Lua VM yet.

UNKNOWN / not ported: `XuiScript`, `XuiTableScript`, `XuiReference`, `VectorPosAlign`, `TextAlign` (the layout side: `XuiLayoutScript.preParse` reports "not ported" and nothing is registered; no vanilla data to measure it with). Not exercised by vanilla, so unmeasured: `XuiStringList.fromString` (no skin sets a StringList key), a var key the registry lacks (the exception that ends `ParseScripts`; the original's `loadScripts` then skips the remaining PostLoadScripts and every OnScriptsLoaded, which the port does not model), an unknown import, a colour or number that does not parse, an unknown `ComponentType`, `xuiGlobalColors` (`Colors.AddGameColor`), reload (`ResetOnceOnReload`, `parseOnce`). The order of the enum-keyed maps (`varConfigs`, `componentUi*Map`; identity hash in the original) is not reproduced and is not observable in what is compared. `Translator.getText` of the `TranslateString` vars and display names (the Lua getters), textures on a client, and `XuiSkin.debugPrint` are not ported.

## Vehicle scripts by direct port (2026-11-16)
`sh tools/oracle.sh vehicles` → `OK   vehicles: 354986 lines identical`. The booted original server (`VehiclesProbe` in `ServerHarness`) against the port (`pz-dump vehicles`): all 241 `vehicle` scripts of `media/scripts` (`ScriptManager.getAllVehicleScripts`; all in module Base, none dropped) sorted by full name, then all 69 `template vehicle` blocks (`getAllVehicleTemplates`) sorted by full type, with name, body length and `String.hashCode`, and, for the 44 templates whose `getScript()` a vehicle or another template asked for, the VehicleScript it built (the other 25 are only used through `template!`, which reads the body and never builds the script). Every instance field of VehicleScript and of its nested objects is printed by reflection in declaration order (floats with `Float.toString`, hash maps and sets sorted, Lua tables by key with `n:`/`s:` key types): module, enabled/debugOnly, `scriptVersion` (`PZHash.murmur_64` of the full type, mod ids and bodies), loaded body count, `fileName` (the file of the last body), name, models, attachments (475, `ModelAttachment` with its owner), mass and the other physics floats, extents/shadow/centre of mass, physics shapes (box/sphere/mesh validation), wheels and crawl-through wheels (`getWheelById` only looks in `wheels`), passengers (380: anims, switch seats with their seat index, positions), the engine/health ints, forced colour, siren colours (`ImmutableColor` clamped, 27 vehicles), RPM type, `crawlOffsets` (all 241: `initCrawlOffsets` with its 0.15 thinning in float order), zombie types, the special key ring (62 vehicles, each entry through `ScriptManager.resolveItemType`), gear ratios, textures and skins (326; the Texture objects stay null on a server), areas, parts (7992: item types suffixed with the mechanic type when `specificItem`, containers (2106) with their seat index and sound map, Lua tables built by `LoadTable`/`checkIntegerKey` and deep-copied by `LuaManager.copyTable`, Lua functions, models, door, window, anims), the lightbar and the sounds (`specified`, the horn copied into the alarm when there is no alarm). `Loaded` runs as on a dedicated server: every size and offset times the first model's scale, `toBullet` skipped (`GameServer.server`). Templates: `template = Name` copies areas, parts, passengers, the specified sounds (not alarm or horn), wheels and physics (cleared first, with `useChassisPhysicsCollision`) from the template's lazily built script; `template = Name/part/Id` (and area, passenger, wheel, physics) copies one; `template! = Name` loads the template's body into the vehicle itself; `part Door* { ... }` and `passenger * { ... }` amend every existing part/passenger the glob matches. Ported for it: `zombie/scripting/objects/vehicle_script.rs` (`VehicleScript.Load`, `LoadTemplate`, `copyAreasFrom`/`copyPartsFrom`/`copyPassengersFrom`/`copySoundFrom`/`copyWheelsFrom`/`copyPhysicsFrom`, every `Load*` of a child block, `LoadTable`, `checkIntegerKey`, `globMatch`, `Loaded`, `initCrawlOffsets`, `isOverlappingWheel`, the nested classes with their `makeCopy` quirks: `Position.makeCopy` drops `area`, `PhysicsShape.makeCopy` drops `physicsShapeScript`), `vehicle_template.rs` (`VehicleTemplate.getScript`), `model_attachment.rs`, `org/joml/vector2f.rs`, `ImmutableColor(float, float, float)`, `KahluaTable` rawset-nil/rawget, and in `script_manager.rs` the VehicleTemplate bucket (`ScriptBucket.Template.CreateFromTokenPP`: a later template of the same name replaces the earlier), the vehicle buckets (`InitLoadPP` per body, every body loaded into the same script since the Vehicle type has no ResetExisting flag, RemoveLoadError, `onScriptLoad` → `Loaded` before `scriptMap.put`, the HashMap order of `getAllScripts`), `getVehicleTemplate` and `resolveItemType`. Not reproduced: a template reached again through another template while it is still being built gets the original's partly loaded script (UNKNOWN here; nothing is copied, logged; no game template does it); `globMatch` patterns with regex metacharacters other than `*` and `.` (UNKNOWN; none in the game); a `template!` loop ends after 64 levels with an error where the original overflows the stack; the order of `getAllVehicleTemplates` (the probe sorts). The exception paths (a value without `=`, a bad number, a null area/anim/position/physics id, a null attachment id, a value without `=` in a `lua` block, a null wheel id in `Loaded`) are ported literally but not exercised by the game's scripts.

ScriptParser fix found on the way (reported by the fonts work, measured here): in the original `ScriptParser.readBlock` the for-loop's `i++` still runs after a child block returns, so the character right after a child's `}` is never examined (a `,`, `{` or `}` there stays in the text of the next value or header), and a block header is split with `trim().split("\\s+")`, Java's whitespace only (a no-break space or em space is part of the type or id). The port examined that character and split on Unicode whitespace. `tests/script_parser_cases.txt` with `ScriptParserProbe` (the original `ScriptParser.stripComments`, `parseTokens` and `parse` over crafted text): `sh tools/oracle.sh scriptparser` → `OK   scriptparser: 196 lines identical` after the fix (before: `a { x = 1, }, b = 2,` gave the original the value `", b = 2"` where the port had an empty value and `" b = 2"`; `}}`, `}{` and no-break-space headers differed too). No game script has a `}` followed directly by `,`, `{` or `}`, or a header with non-ASCII whitespace, so no game output changes; the cases that go through ScriptParser (ScriptManager.load, `IsoWorld.init`, `fonts_file`) were re-run after the fix, all identical: `items` 5092, `recipes` 33693, `vehicles` 354986, `fonts` 1023561, `entitysprites` 879, `collide` 1315, `specialcollide` 5112, `doortoggle` (5112), `stairs` 73, `los` 64, `losdoors` (both runs, hashes unchanged), `chunksave` 90883 lines. `mover`/`movercollide` (the zomboid-scene examples, which also boot `IsoWorld.init`) were not re-run here.

## The game's own `media/lua/client` on the ported Lua VM (2026-11-16)
`sh tools/oracle.sh luaclient` → `OK   luaclient: 146715 lines identical`. The original `LuaManager.init`, then `LoadDirBase("shared")` and `LoadDirBase("client")`, standalone (`LuaLoadEnvProbe` with `shared client`), against the port (`pz-dump luaclient`). Compared as for `luaserver` (below): the order of the 1101 files loaded (374 shared, 727 client), every global and every key added to an init table with its whole value (140017 global lines and 5205 added-key lines: the ISUI class tables, `Joypad`/`JoypadState` with their tables keyed by `JoypadButton`/`JoypadAxis*` constants, the `gamepadBinding` presets, PZAPI's atom UI classes that keep `AtomUI*` statics tables, ...), the callbacks of the 80 events that have any, all 268 event names (the client adds 6 with `LuaEventManager.AddEvent`), and the Java state. The Java state section now also prints the client's registries, on all three cases: `MusicIntensityConfig` (the 24 events of `Music/MusicIntensityConfig.lua` with intensity bits, duration and `multiple`, then the id map in key order) and `MusicThreatConfig` (the 7 statuses with intensity and override), both `nil` until `getInstance()`; the binding of every `CharacterJoypadButtonBinding` and `CharacterJoypadAxis2dBinding` constant (`gamepadBinding.lua` applies the "Original" preset while loading: `CharacterInputBindingSet.resetAllToDefault`, then `Run`, `Sprint` and `PrecisionAim` rebound through three different `setBinding` overloads); `CharacterInputBindingSet.loadedBindingSets` (`[]`: no preset file in the fresh cache dir; `nil` in the other two cases). `luaload` (104755 lines) and `luaserver` (271055 lines) stay identical with these 33 new lines. The original itself has 218 Lua errors while loading the client (mostly `FONT_HGT_* + n` on a nil font height: `TextManager.getFontHeight` throws a NullPointerException before the renderer's `TextManager.Init`, which `MethodCaller` swallows, 442 times); the port raises the same 218 messages and logs the same 442 swallowed exceptions (compared from the two logs, outside the oracle). Measured with `LuaLoadCallsProbe` (`shared client`): 78 distinct Java functions are called while loading. Ported for it: `zombie.audio.MusicIntensityConfig` (`getInstance`, `initEvents`) and `MusicThreatConfig` (`initStatuses`, the status getters and override), `zombie.characters.CharacterJoypadButtonBinding` (the 28 constants' default bindings, `setBinding` with MultiLuaJavaInvoker's overload choice, `setDefault`, `setAllToDefault`, the getters), `CharacterJoypadAxis2dBinding`, `CharacterInputBindingSet` (`getLoadedBindingSets`, `reloadAll` over `<cachedir>/InputBindings`, `resetAllToDefault`), `zombie.input.ControllerButtonStyle`, `Core.getOptionFontSizeReal` (option 6 from `Core.height` 720: 1), `getOptionControllerButtonStyleString` ("XBOX") and `getOptionGamepadBindingPreset` ("Original"), `TextManager.getCurrentCodeFont` (`UIFont.CodeSmall`) and `getFontFromEnum` (nil: no font before Init), `org.joml.Vector3f` (`new()` and `toString`, read from the jar's bytecode with `javap` as JOML is not decompiled; checked against 10 strings the original printed, with signed zeros, rounding ties, subnormals, NaN and infinities), `KahluaTableImpl.rawgetFloat`, `StringUtils.discardNullOrWhitespace`, the globals `getSteamModeActive`, `isDemo`, `getCellSizeInSquares`, `getChunkSizeInSquares`, `getMaxActivePlayers`, `getButtonCount` and `isJoypadConnected` (the 16 controller slots of `GameWindow.GameInput` are empty before GLFW is polled), `CGlobalObjects.getSystemCount`/`getSystemByIndex`/`getSystemByName`, `CloseWindowState`/`OpenWindowState.instance`, `DebugType:debugln`/`warn` (into the port's log). The exposure grows to 90 classes (3019 method names; `tools/gen_lua_expose.py`): the above plus `JoypadButton`, `JoypadAxis1d`, `JoypadAxis2d` and the four `AtomUI` classes. Measured on the way: `LuaJavaInvoker.prepareCall` accepts one argument for a static method without parameters (a `Class:method()` call such as `CharacterInputBindingSet:getLoadedBindingSets()`), and otherwise wants the exact count; the port's client functions check the same. Not reproduced: reading a binding preset file (`PZXmlUtil.parse`, JAXB: a preset in `<cachedir>/InputBindings` is a "not ported" error), the other 11 `Vector3f` constructors and its methods, `setBinding` with arguments no overload takes, `rawgetFloat` of a boxed `java.lang.Float`, `Texture.nullTextures` (still left out). UNKNOWN: the order MultiLuaJavaInvoker tries overloads with the same parameter count (the `getMethods()` order, not stable between runs), which decides ambiguous calls such as `setBinding(nil, x)`; a connected controller; mods; the debug log text (the original's `DebugLog` prints nothing in this state; the port keeps its own log); the `MapSymbolDefinitions` registry the shared scripts fill (not in the Java state print).

## Fonts (.fnt) by direct port (2026-11-16)
`sh tools/oracle.sh fonts` → `OK   fonts: 1023561 lines identical`. The original `zombie.core.fonts.AngelCodeFont` and `zombie.ui.TextManager` run standalone (`FontsProbe`, a `game_case`: no renderer, so every texture lookup fails, as it does headless) against the port (`pz-dump fonts`). Compared: all 198 `.fnt` files (185 under `media/fonts`, 13 in `media/`; none fails) loaded the way `TextManager` loads one (`new AngelCodeFont("media/...fnt", null)`): the resolved file, every defined character (895,981) in id order with all its fields, the sorted kerning arrays of the 14,554 characters that have kerning (334,956 kerning lines, 4,373 of them repeated pairs: the first pair's amount wins), the derived line height, the length of `chars`, the 1,988 page texture names `parseFnt` asks `Texture.getSharedTexture` for (recorded through the shared `Bucket`'s map, the last table that lookup asks; `Texture.nullTextures` and the shared table are cleared before each font), and `getWidth` (with and without `xadvance`, and on a sub-range), `getHeight` (lines, actual height, offset) and `getYOffset` on 19 sample strings: ASCII, multi-line, empty, a lone newline, CRLF and lone CR, tab and NUL, Latin-1, Polish, Cyrillic, Chinese, Japanese, Korean, Thai, characters no font has (U+0001, U+007F, U+FFFD, U+FFFF, an emoji surrogate pair), rich-text markup (plain characters to this class) and a long sentence. Then `Core.getOptionFontSizeReal` for options 1..6 and 29 screen heights; the 29 languages (`Languages.init`); the 9 `fonts*.txt` files through `FontsFile.read` (every entry); `TextManager.getFontFilePath` (private, by reflection) for every language, size folder and named file (10,585 lookups); and `TextManager.Init` on a fresh instance for every language × font size option 1..5 × dyslexic flag (290 runs): the font of every `UIFont` (which ones share one object), `normal[]`, the 19 font fields, `isUsingNonEnglishFonts`, `getFontHeight`/`MeasureFont`/`isSdf` for every `UIFont` and null, `MeasureStringX/Y/YReal/YOffset` and `CentreStringYOffset` on 6 samples, and `WrapText` on 17 cases for 5 fonts (words cut into hyphenated pieces when too wide for an empty line, Chinese text in the CJK fonts, `maxLines` with a suffix appended or replacing the line's end, `\r?\n` splitting with trailing empty lines dropped, an empty word at a negative width throwing StringIndexOutOfBoundsException), `getAllFonts`, `UIFont.FromString`. Measured on the way: the `info` and `common` lines are read and dropped, so the file's `lineHeight`, `base`, `padding`, `spacing` and `scaleW/H` are never used; the line height is the tallest `height + yoffset` of all characters but the space, which differs from the file's `common lineHeight` in 33 of the 198 files, both ways (all 15 `code*.fnt`, e.g. EN 1x `codeLarge` 30 instead of 33; the 10 SDF fonts, e.g. `sdfRegular` 48 instead of 45 and `sdfRobertoSans` 76 instead of 69; three TH fonts; `mainfont`, `mainfont2`, `zombiefont3a/4/5`). `fonts.txt` lines are joined without separators before `ScriptParser` parses them. Font size option 1 uses `media/fonts/<file>`, options 2..5 the `1x`..`4x` folders; option 6 ("auto") maps screen heights below 1080 to 1, 1080-1211 to 2, 1212-1475 to 3, 1476-1871 to 4, from 1872 to 5. A language without its own folder (FR, DE, ... 21 of 29) gets EN's table and files; `mainfont`, `mainfont2`, `zombiefont5` and the credits fonts resolve to `media/` itself (TH has its own credits fonts); MediumNew and the AutoNorm fonts are null and measure with Small; DebugConsole shares Small; in the dyslexic table the Sdf fonts have no `type = sdf`, so `isSdf` is false; `getYOffset` throws ArrayIndexOutOfBoundsException for a character past a font's last id, where `getWidth`/`getHeight` skip it. Ported: `zombie/core/fonts/angel_code_font.rs` (`AngelCodeFont` constructor from a file name, `parseFnt`, `parseChar`, `CharDef.getKerning`, `getWidth` ×4, `getHeight` ×2, `getLineHeight`, `getYOffset`, `isSdf`/`setSdf`, `destroy`), `zombie/ui/{ui_font, fonts_file, fonts_file_font, text_manager}.rs` (`UIFont`, `FontsFile.read`/`fromString`, `TextManager.Init`, `getFontFilePath`, `getFontFromEnum`, `getFontHeight`, `isSdf`, `getAllFonts`, `getNormalFromFontSize`, `isUsingNonEnglishFonts`, `MeasureStringX/Y/YReal/YOffset`, `CentreStringYOffset`, `MeasureFont`, `WrapText` ×2, `getCurrentCodeFont`), `zombie/core/core.rs` (`Core.getOptionFontSizeReal`), `zombie/zomboid_file_system.rs` (`init`'s file map over `media`, `getRelativeFile`, `getString`), `ScriptParser.Block.getValue`, and in `java.rs` `Short.parseShort`, `BufferedReader.readLine`'s line splitting, `StringTokenizer`, `compareToIgnoreCase`, `File` path normalization and `getParent`. Not reproduced (renderer): texture loading (`fontImage`, the page textures: the port keeps the names asked for; `pages` stays empty in both), `CharDef.init`/`draw`/`image`, `CharDefTexture`, `drawString`/`render`, the display-list caches (`displayListCaching` is never set in the original either), `onStateChanged`, `isLoading`/`isAnyFontLoading`, the SDF shader `Init` creates last, the `DrawString*`/`TextDrawObject`/BBcode methods, the constructor `AngelCodeFont(String, Texture)`. UNKNOWN: mods' fonts and `fonts.txt`; malformed UTF-8 in a `.fnt` (the port decodes with the JDK's `String` rules, the original reads through `InputStreamReader`; the game's files are ASCII); a read error after the file opened (the original logs it and keeps `chars` null; the port returns an error); exception messages (only the class names are compared); which bad kerning entry fails first (the original walks a Trove hash map); `"."`/`".."` segments and percent-encoding in `getRelativeFile`; a `language.json` the original rejects (the port takes every language folder that has one); option 6 under a real screen height; the fonts on a real renderer.

## Translations by direct port (2026-11-16)
`sh tools/oracle.sh translator` → `OK   translator: 119451 lines identical`. `TranslatorProbe` runs the original `zombie.core.Translator` standalone (`game_case`: the pinned jar from the game root, no window, no server; `ZomboidFileSystem.init` on a fresh cache dir, then `Languages.init`; its stderr reads `ORACLE Core.IS_DEV=false Core.debug=false Translator.debug=false mods=[] perks=0`, so `initTranslations` has no perk to name). `pz-dump translator` runs the port (`zombie/core/translator.rs`, `languages.rs`, `language.rs`, `language_file.rs`, `org/json/`, `java_formatter.rs`) on the same command file, `tests/translator_cases.txt` (433 lines). The same probe run by hand on the game's own JRE (Zulu 25.0.5, `--release 25`) printed the same bytes as on the JDK 27 that `oracle.sh` uses (sha256 `d0635984…`, the golden).

Compared:
- `Languages`: the 29 languages of `media/lua/shared/Translate` (name, display text, base, azerty; printed sorted by name, see UNKNOWN) and the default, EN.
- 35 loads (`Core.setOptionLanguageName`, then `Translator.loadFiles`): each of the 29 languages once (EN, RU, then the others by name), then `es_mx` (other letter case), the unknown `xx` and the `_` and blank options, which fall back to `user.language` (set by the probe to `en`, `pl` or the unknown `zz`, which falls back to EN), and EN again. For each load: the language `getLanguage()` resolved, its fallback stack, each of the 30 tables (`Tooltip` … `Credits`) and `Recorded_Media` in EN, in full for EN and RU and as an FNV-1a-64 digest of the sorted entries for the others; the `missing` set and the `<br>` cache. `loadFiles` keeps the `entity` table, `Recorded_Media` in EN and the `<br>` cache from earlier loads (the original's own quirk), and the port does the same.
- After every load, 148 lookups: 90 `getText` keys (every prefix branch, too few and too many arguments, `<br>`, `%%`, empty values, missing keys), `getTextOrNull`, `getDisplayItemName`, `getItemNameFromFullType`, `setDefaultItemEvolvedRecipeName`/`getItemEvolvedRecipeName`, `getMoveableDisplayName`/`getMoveableDisplayNameOrNull`, `getRecipeName`, `getRecipeGroupName`, `getTextMediaEN`, `getAttributeText`/`getAttributeTextOrNull`, `getFluidText`, `getEntityText` and `getMapLabelText`.
- 163 format templates put in the UI table and read through `getText` and `getTextOrNull` with string, null, boolean, double and plain-object arguments: `java.util.Formatter` through `String.formatted`, then the original's fallback for malformed templates (`MissingFormatArgumentException` gives the unformatted text; another `IllegalFormatException` retries after the two regex rewrites, then gives the text). They include the 19 templates of the 2026-11-10 `TranslatorProbe` (below), whose file this probe replaces.
- 76 JSON texts read through the private `tryFillMapFromFile` (org.json 20250517, not strict), each into the same table in order: 33 give a table, 43 an exception (28 `JSONException` with its message and position, 11 `ClassCastException` for values that are not strings, 2 `MalformedInputException` for invalid UTF-8, 2 `NullPointerException` for `null` values). These texts cover unquoted keys and values, number and literal keys (`1E+2`, `1E-7`, `-0.0`, `1.50`, `1.5f` as `1.5`, `null`, `true`), keys that collide only after that conversion (`-0`/`-0.0` and `true`/`TRUE` are duplicate-key errors), escapes, a BOM, NUL, trailing text, nested arrays and objects, and an empty value that does not replace an earlier one.

Ported: `Translator` (`loadFiles`, `tryFillMapFromFile`, `formatFixer`, `getText`/`getTextOrNull` with `getTextInternal`, `fixupArgs` and `reportMissingArgumentsFromPastAbuse`, `setLanguage`, `getLanguage`, `getAvailableLanguage`, `getDefaultLanguage`, `getAzertyMap`, `getUI` and the lookups above); `Languages` (`init`, `loadTranslateDirectory`, `getByName`, `getIndexByName`, `getByIndex`), `Language`, `LanguageFile`; org.json `JSONTokener`, `JSONObject` (parsing, `opt*`, `stringToValue`, `stringToNumber`, `BigDecimal`/`Double` text) and `JSONArray` parsing; `java.util.Formatter` (parser, specifier checks, argument indexing, the general conversions `b B h H s S`, `%%`, `%n`, and every conversion of a null or wrong-class argument). `ScriptManager` now takes item display names from `Translator::start(root, "EN")`; the `items`, `chunksave` and `tiledefs` golden hashes still match.

Not reproduced: Lua does not see this translator yet (`zombie/lua/exposed_methods.rs` still treats every key as missing; `zomboid-lua::text` below is unchanged); mods (`Languages` and `Translator` read the game's folder only), `getMoveableDisplayName(IsoObject)`, and the `Core.IS_DEV`/`Core.debug`/`Translator.debug` branches (all false in the probe). `java.util.Formatter` numeric, character and date conversions of an argument of their own class (an Integer to `%d`, a Double to `%f`, `%c`, `%t`) give `NotPorted` (PLACEHOLDER). Lua passes numbers as Doubles, so `%d` of a Lua number takes the ported `IllegalFormatConversionException` path. The game's files hold only `%N$s` after `formatFixer` and one `%02d` (CS `IGUI_CraftUI_TimeRequiredFormat`). `user.language` (the JVM's, from the OS locale) is `en` in the port (PLACEHOLDER); the probe sets it. (`readModTranslation` was ported with the mods, `readMapTranslation` on 2026-12-07 with `ChooseGameInfo.getMapDetails`.)

UNKNOWN:
- The order of the `Languages` list: the directory stream's, as in Java, and compared sorted.
- Which exception the original reports when one JSON text has two bad values: it walks `toMap()`'s `HashMap` order, the port the file's.
- A lone surrogate from a `\u` escape: Java keeps it; the port reads U+FFFD.
- Non-ASCII digits in `\u` escapes and numbers: Java accepts them.
- Hexadecimal floats as unquoted values or keys (`0x1.8p1`): `Double.valueOf` reads them; the port keeps a string.
- Formatter behaviour beyond the cases.

None of these occurs in the game's 29 languages: no BOM, duplicate key, value that is not a string, or `\u` escape.

## Crafting recipes (craftRecipe scripts) by direct port (2026-11-16)
`sh tools/oracle.sh recipes` → `OK   recipes: 33693 lines identical`. The booted original server (`RecipesProbe` in `ServerHarness`) against the port (`pz-dump recipes`): all 969 `craftRecipe` scripts of `media/scripts` (`ScriptManager.getAllCraftRecipes`; all in module Base, none dropped), sorted by full type, with the fields `CraftRecipe.Load`, `InitLoadPP`, `OnScriptsLoaded` and `OnPostWorldDictionaryInit` set, read by reflection: name, translation name (`Translator.getRecipeName`, EN `Recipes.json`), enabled/debugOnly, mod id, `scriptVersion` (`PZHash.murmur_64` of the full type, mod ids and bodies), icon name (with its `Item_` prefix), recipe group, needToBeLearn, SkillRequired/AutoLearnAny/AutoLearnAll/xpAward, MetaRecipe, time, the timed action (its name and the TimedActionScript `getTimedActionScript` finds, 889 recipes), the five Lua calls, OnAddToMenu, category, tags, Animation, Tooltip, AllowBatchCraft, CanWalk, `researchSkillLevel` (342 recipes end with a value other than -1, two of them from a `ResearchSkillLevel` key; the rest are written during OnPostWorldDictionaryInit: `OutputMapper.getItem` calls `canBeResearched()`, whose `getResearchSkillLevel` computes and normalises it), ResearchAll/Any; the 4398 io lines in `ioLines` order (3410 inputs including 55 `-` lines, 988 outputs) with type, original line, amount/maxamount, amounts/maxamounts (the "mixed amounts" rule that forces 1), loaded items/fluids/energies, item tags (`ItemTag.get`; printed sorted, as the original's `HashSet` iterates by identity hash), fluid categories, accepts-any flags, item apply mode (with the Keep a `-` line forces in OnPostWorldDictionaryInit), fluid match mode, applyOnTick, shapedIndex, flags (EnumSet order), the `+`/`-`/parent links, chance; every output mapper (225 named ones from `itemMapper` blocks and `mappers[...]`, plus the own mapper of each plain item output) with its default and entrees, the items they resolve to (`resultItems`: a shared mapper adds its items once per output that resolves it), `entreeMap` and registered inputs; prop1/prop2, tool left/right, usesTools, hasOnTick; the overlay mapper (37 recipes) with default styles, item styles and input. Ported for it: `zombie/scripting/entity/components/crafting/{craft_recipe, input_script, output_script}.rs` (`CraftRecipe.Load`/`LoadIO`/`LoadOutputMapper`/`LoadOverlayMapper`/`InitLoadPP`/`OnScriptsLoaded`/`OnPostWorldDictionaryInit`, `canBeResearched`, `canAlwaysBeResearched`, `getResearchSkillLevel`, `getHighestSkillRequirement` with its AutoLearnAll-gated-by-AutoLearnAny quirk; `InputScript.Load` and the `-`/`+` part of its OnPostWorldDictionaryInit; `OutputScript.Load`/`OnPostWorldDictionaryInit`), `zombie/entity/components/crafting/recipe/{output_mapper, overlay_mapper}.rs`, the enums `InputFlag`, `OutputFlag`, `ItemApplyMode`, `FluidMatchMode`, `ResourceType`, `zombie/scripting/objects/timed_action_script.rs` (`TimedActionScript.Load`, for the lookup), `item_tag.rs` (`ItemTag.get` over the 459 ids `tools/gen_item_tags.py` reads from `ItemTag`), `zombie/util/hash/pz_hash.rs` (`PZHash.murmur_64`), and in `ScriptManager` the craftRecipe and timedAction buckets (`CreateFromTokenPP`, `LoadScripts` with ResetExisting/RemoveLoadError, `getAllScripts` in HashMap order) and the lookups `getModule`, `ScriptBucketCollection.getScript` (fullTypeToScriptMap) and `ScriptBucket.get` (dotInName, imports) for items, craft recipes and timed actions; in `java.rs` `split("\\s+")`, `Math.round(float)`, `indexOf`/`substring` by UTF-16 index. Measured on the way: CraftRecipe and TimedActionScript keep BaseScriptObject's empty `reset`, so a later body of the same name amends the script (inputs appended); a dedicated server runs with Core.debug false, so unknown keys and blocks are only logged. Not reproduced (not compared): `iconTexture` (no textures on a server), `categoryBits` (TaggedObjectManager bits assigned in `CraftRecipeManager.Init`), the inputs' resolved `items`/`itemScriptCache` (needs the items' tags and the `getAllItems` order; for an input with several tags the original's order follows identity hashes), `fluidFilter`/`filteredFluidCache`, `energies`, the outputs' `fluid`/`energy` (`Fluid.Get`, `Energy.Get`: their not-found exceptions are not ported either), the side effects on items (`getUsedInRecipes`, `isUsedInBuildRecipes`, `setIsCraftRecipeProduct`, `addResearchableRecipe`), the `component CraftRecipe` of entity scripts (CraftRecipeComponentScript, a separate list in 183 entity files; also `getCraftRecipe`'s fallback to it), mods (`ChooseGameInfo.getModDetails`), reloading. UNKNOWN: the error paths no vanilla recipe takes (unknown types and params, bad numbers, duplicate tools or props, missing mappers, items or timed actions) are ported from the Java text but not exercised: no vanilla recipe throws (the original's log shows none). The list order of `getAllCraftRecipes` is ported but not compared (the dump is sorted); it only decides which recipes an exception would leave unprocessed.

## Animation sets and action groups by direct port (2026-11-16)
`sh tools/oracle.sh animsets` → `OK   animsets: 91705 lines identical`. The original runs standalone (`AnimSetsProbe`, a game case: `ZomboidFileSystem.init` over the game folder, then `ActionContext`'s class initialiser registers the condition factories). It loads every folder of `media/AnimSets` with `AnimationSet.GetAnimationSet(name, false)` and every folder of `media/actiongroups` with `ActionGroup.getActionGroup`, both in name order. Its output is compared with the port's (`pz-dump animsets`). The Java output was the same in two runs.

What is compared:
- **Animation sets.** All 28 sets and their 487 states (key, name, default index).
- **Nodes.** The 2859 selectable nodes in their selection order (`AnimState.addNode` with `compareSelectionConditions`) and the 74 abstract nodes. For each node: every field after JAXB binding and `x_extends` inheritance (1898 of the 2933 files extend another, up to `../../../GrappledDefault.xml`), the speed scale as parsed, and the blend curve (the one `LerpSequence` in the data, with its raw entries and the order its sort leaves). Also its 1243 2D blends, its conditions with parsed values and variable references, and its 4252 events (plain, `SetVariable`, `FlagWhileAlive`). Blend triangles are compared as node indices (IDREFs) and the hull of the 232 blend pickers as a sorted index list. Then the 8534 transitions with their conditions, the sub-state bone weights and the `transitionOut` node.
- **Assets.** The AnimNode asset table: 2933 files, none failed.
- **Action groups.** All 28 groups, each with its initial state and its 479 states in folder order. For each state: the grappler flag, tags (32 files) and child tags (45 files), the 8 read-only state variables (all `deferred`, Bool), and the 2710 transitions after `sortTransitions`. That covers the 4578 conditions (`CharacterVariableCondition` operators and parsed values, 314 event conditions) and both state lookups.

Ported:
- `PZXmlUtil.parseXml` with `x_include` / `x_extends` and `resolve`. The deerdead transitions include `../defaultTransitions.xml`.
- `ZomboidFileSystem` as far as these loaders use it: the file map, `resolveFileOrGUID`, `getRelativeFile`, `resolveRelativePath`, `resolveAllDirectories` / `resolveAllFiles` and `getMediaFile`.
- The JAXB binding of `AnimNode` and its parts: `Anim2DBlend`, `Anim2DBlendTriangle` (IDREF), `AnimCondition`, `AnimEvent` and its two subclasses, `AnimTransition`, `AnimBoneWeight`, `BoneAxis`, `GrappleOffsetBehaviour`, the `zombie.core.math.interpolators` classes and `InterpolatorSlot`.
- `AnimNode.Parse`, `Anim2DBlendPicker.SetPickTriangles`, `AnimState.Parse` / `addNode`, `AnimationSet.Load` and `AnimNodeAssetManager`.
- The action loaders: `ActionGroup` (`load`, `loadGroupData`, `getOrCreate`), `ActionState` (`load`, `parse`, `parseActionState`, `parseStateVariables`, `parseTags`, `sortTransitions`), `ActionTransition`, `CharacterVariableCondition` (`parseValue` as written: the int part of `-5` stays positive, a backslash in a quoted value is kept), `EventOccurred`, `EventNotOccurred` and `LuaCall`.
- `AnimationVariableSource` with the handle pool and the Bool, String and Float slots.
- `java::list_sort` (the TimSort path for fewer than 32 elements) and `java_collator::compare_english`.

The English collator was measured with `CollatorProbe`. On printable ASCII it has one element per character and no contractions, it compares at TERTIARY strength, and the results were identical on JDK 27 and the game's JRE 25. It decides the order in which an action state reads its files, so "corpseDraggedLegs-onback.xml" comes before "corpseDragged-onback.xml".

Not reproduced: the animation runtime (`AdvancedAnimator`, `AnimLayer`, `LiveAnimNode`, playback, skinning, `AnimationClip` assets and models), the `ActionContext` runtime and condition evaluation, mods, file watchers and reload, the log text (warnings for self transitions and unknown elements).

UNKNOWN:
- JAXB details:
  - how JAXB handles whitespace around enum values (the port assumes an exact match);
  - a primitive value JAXB cannot convert (the port keeps the field);
  - a node file whose root is not `animNode` (none in the data).
- The pick order of the blend-picker hull. The original keeps the hull in an identity `HashSet`, so the comparison sorts it.
- Handle-pool spellings in the running game, where other code may create a handle first with a different spelling.
- `replaceAll` with names containing `$` or `\` (an error in the port).
- `List.sort` with 32 or more elements (an error in the port).
- File names outside printable ASCII in the collator (an error in the port).
- `Enum` state variables (`AnimationVariableEnumParser`; no game file uses them).

## The game's own `media/lua/shared` + `media/lua/server` on the ported Lua VM, with the Java state they fill (2026-11-16)
`sh tools/oracle.sh luaserver` → `OK   luaserver: 271022 lines identical`. The original `LuaManager.init`, then `LoadDirBase("shared")` and `LoadDirBase("server")`, standalone (`LuaLoadEnvProbe` with `shared server`), against the port (`pz-dump luaserver`). Compared as for `luaload` (below): the order of the 668 files loaded (including the 72 `WorldGen/features` and `biomes` files `Features.lua`/`Biomes.lua` require through `WorldGenUtils.INSTANCE:getFiles`, in `Files.walk` order: depth first, each directory in the file system's listing order), every global and added key, the event callbacks; and now also the Java state the scripts fill while loading, read from the original by reflection: all 264 event names (`LuaEventManager.AddEvent` from `Vehicles.lua` adds two), every collection of a public static field the scripts changed (the six `ItemPickerJava.KeyNamer` lists, `IsoGridSquare.ignoreBlockingSprites`), the 3308 `MapObjects.OnNewWithSprite`/`OnLoadWithSprite` callbacks with their priorities, `TileOverlays` (506 tiles with room, chance, parsed usage, tiles; the overlay-to-tile map), `ContainerOverlays` (208 sprites, version 1 format), `BentFences` (100 entries with stages, collapsed and debris sprites; the sprite-to-entries map), `BrokenFences` (42 tiles, broken-left/right/all maps), the 49 `RandomizedWorldBase` clutter lists `StoryClutter_Initialization.lua` fills through `getWorld():getRandomizedWorldBase()`, `WorldGenUtils`' last file list and `SGlobalObjects`' system count (0). Hash containers are printed in key order, as their own order is not observable through the classes. Ported for it: `zombie/iso/{tile_overlays, container_overlays, bent_fences, broken_fences}.rs`, `zombie/lua/map_objects.rs`, `zombie/iso/worldgen/world_gen_utils.rs`, the exposure of 23 more classes (74 in all, 2404 method names; Perks with their ids, UIFont, the climb states, `IsoWorld`, `TextManager`, ...) and the glue in `zombie/lua/exposed_world.rs`. Measured on the way: `se.krka.kahlua.integration.expose.caller.MethodCaller.call` catches every exception of an exposed Java method, logs it and returns nothing to Lua, so a failing call is a nil result, not a Lua error (argument-count and argument-type failures still are errors); `getTextManager():getFontHeight(UIFont.Medium)` is such a case (`TextManager.font` is null before the renderer's `TextManager.Init`). The port now does the same (`exposer::Fail`). Not reproduced: `Texture.nullTextures`, the cache of failed texture lookups the scripts' `getTexture` calls fill in this renderer-less state (left out of the comparison: the port loads no textures), the sprites `BrokenFences.addBrokenTiles` adds to `IsoSpriteManager` while checking `ThumpSound`, `SGlobalObjects.registerSystem` (only called from `OnSGlobalObjectSystemInit`). UNKNOWN: the debug log text (`client`: done since, see above; the port keeps its own log of the same events: the 42 "Missing ThumpSound" lines, the `getFontHeight` NullPointerException, five "recursive require()" warnings for `WorldGen/WorldGen.lua` and one for `attachments/Priorities.lua`, which the original's `DebugType.Lua` does not print in this state).

## The game's own `media/lua/shared` on the ported Lua VM (2026-11-15)
`sh tools/oracle.sh luaload` → `OK   luaload: 104667 lines identical` (104722 since 2026-11-16, when the probe also prints the Java state, see above). The original `LuaManager.init` and `LuaManager.LoadDirBase("shared")` run standalone (`LuaLoadEnvProbe`: no world, no UI, no mods; the state the Lua sees is the one a bare `LuaManager.init` leaves) and so does the port (`zombie/lua/lua_manager.rs` over the ported Kahlua VM and compiler). Compared: the order in which the 374 files are loaded (`LoadDirBase`'s case-insensitive order, `require` through the search paths, `RunLua`'s loaded and loading sets; `defines.lua` and `Sandbox/Apocalypse.lua` first, because reading `SandboxOptions.instance` while exposing the API runs the SandboxOptions constructor), every global the scripts add or replace with its whole value (tables walked in their own order, numbers as raw bits, closures by file and first line, Java objects by class, enum constants by name), every key they add to a table that existed after init (`AnimalDefinitions.animals`, `math.clamp`, ...), and the callbacks of all 262 events in registration order. The values include `SandboxVars` after `SandboxOptions:initSandboxVars` (every option's `fromTable`/`toTable` with group tables, integers and enums as doubles), key bindings from `KeybindId:getId`, profession names (lower-cased resource paths), body location and trait registry objects as table keys, `Core` highlight colours (one `ColorInfo` object each), `Vector2.new()`, `copyTable` copies, and the 2 runtime errors the original itself has (`ScriptManager.instance:FindItem` is nil with no item scripts loaded). The exposed API (`zombie/lua/exposer.rs`) is generated from a measurement of the original (`sh tools/oracle.sh luaexpose` → `tools/gen_lua_expose.py` → `exposed_table.rs`): 51 classes (the 26 the shared scripts read, their nested classes and the classes of the objects they call) with their statics tables in the original's key order (static methods, enum constants, 5930 registry constants with their registration ids, Keyboard/Mouse key numbers, `new`), the names of their 1765 methods, and all 728 global functions. 15 global functions and 72 methods are written (SandboxOptions, BodyLocations/BodyLocationGroup/BodyLocation, AttachedLocations, MapSymbolDefinitions, Core, ColorInfo, Vector2, ArrayList, registry and enum constants, `getText`, `getTexture`, `copyTable`, `log`, `isClient`/`isServer`/`isSystem*`, `getDebug`); every other exposed method exists and throws "not ported" when called (PLACEHOLDER), and the other ~990 classes are absent. (Corrected 2026-11-16: an exception inside a written method was raised into Lua; the original logs it and returns nothing, see above.) The state is the standalone one: no translations loaded (`getText` returns the key), no renderer (`getTexture` is nil, map symbols are 18×18), no item scripts. Measured twice: the original's own order of the globals and of the method tables of some classes (SandboxOptions, IsoZombie, ErosionSeason, ...) changes between runs (`HashSet` and `getMethods()` order); the generated table keeps one sample, and the luaload oracle is identical with either. Not reproduced: the super-metatable chain of method tables, superclasses and interfaces of exposed classes (each has its own metatable, so lookups stop there), `Calendar`/`PZCalendar`, `Translator.getText` of a key with `%`. UNKNOWN (`shared`+`server` and `client`: above): mods, the debug log text, the `require` warnings' wording.

## Lua math, os, random and array libraries by direct port (2026-11-15)
`sh tools/oracle.sh fdlibm` → `OK   fdlibm: 64016 lines identical`; `sh tools/oracle.sh luaos` → `OK   luaos: 3610 lines identical`. `java.lang.FdLibm` of the game's JRE 25 (fdlibm 5.3 in Java; `StrictMath` and, on that aarch64 JRE, `Math`) is ported in `java_fdlibm.rs`: tan, asin, acos, atan, atan2, exp, expm1, log, log10, pow, sinh, cosh, tanh, sin and cos with `__ieee754_rem_pio2`/`__kernel_rem_pio2`, and `Math.scalb`. `FdLibmProbe` compares raw bits over 204000 inputs per function (special values, random bit patterns, uniform values from 1 to 1e6 and every binary scale, pow and atan2 on a grid): identical, on the JIT and with `-Xint`. Kahlua's `math.*`, the VM's `^` (`J2SEPlatform.pow`) and `IsoDirections.fromAngle` now use it. `Math.sin`/`Math.cos` are HotSpot intrinsics on that JRE and differ from `StrictMath` on about 5% of inputs (measured: 20426 and 18417 of 400000); `math.sin`/`math.cos` keep Rust's, UNKNOWN. `OsLib` (`os.date`, `os.time`, `os.difftime`) with `java.util.GregorianCalendar` in UTC (`java_calendar.rs`: Julian dates before 1582-10-15, the lenient overflow of every field, the cutover-year choice between the two calendars), `RandomLib` (`newrandom`, `r:random`, `r:seed` over `java.util.Random`, seeds from `hashCode`) and `UserdataArray` (`array.new`, `push`, `#v`, `v[i]` over a `java.util.Vector`) run `tests/lua_os_cases.txt`: 32 instants times 13 formats (`%c` included, with the default zone pinned to UTC), 3000 generated instants from 1463 to 2638, `*t` tables, `os.time` of normal, overflowing, missing and cutover dates, the errors. Kept from the original: `%I` gives 00 at noon, `%e` pads with a space and a zero, `yday` is 0 at midnight on Jan 1, `%U` counts from day 8 when Jan 1 is a Sunday, an unknown conversion prints `null`. The wall clock is the host's (`J2SEPlatform::current_time_millis`, 0 until set: PLACEHOLDER). UNKNOWN: `%c` on a machine outside UTC (it is `Date.toString` in the JVM's zone), `newrandom`'s seed (the JDK mixes in `System.nanoTime`; the port uses the seed uniquifier sequence alone), seeds from tables and functions (identity hashes), a second `ClassCastException` or `NullPointerException` from `KahluaUtil.fromDouble` in one JVM (after the first, HotSpot may throw a preallocated one with a null message, depending on the JIT). `table.newarray` (`KahluaArray`, a second table type) is still PLACEHOLDER; the game's own scripts call none of `newrandom`, `array`, `table.newarray`, and `os.date` once (the admin user list).

## Lua string library by direct port (2026-11-15)
`sh tools/oracle.sh luastring` → `OK   luastring: 5159 lines identical`; `sh tools/oracle.sh javachars` → `OK   javachars: 3186 lines identical`. The original `se.krka.kahlua.stdlib.StringLib` (on the game's JRE 25, through the same `LuaVmProbe` as the VM) and the port run `tests/lua_string_cases.txt`: `string.format` (Kahlua's own printf: `%d %i %u %x %X %o %c %e %E %f %g %G %s %q %%`, every flag, width and precision, negative numbers through `%x`, NaN and infinities, the `%q` quirk that leaves a backslash single, the errors), `find`/`match`/`gmatch`/`gsub` with Lua patterns (classes, sets, ranges, `%b`, `%f`, anchors, the four repetitions, position captures, captures in replacements, table and function replacements; a function result of `false` or a table is written as `null`, as the original does; pattern errors wrapped the way `findAux` and `gsub` wrap them), `split` with the literal separators the game uses (`;`, `=`, `<LINE>`, `\\.`, `\\n`, …), non-ASCII text (Cyrillic, Arabic digits, title case, `ʕ`, modifier letters), and 2500 generated patterns plus 2500 generated formats from a fixed sequence. Pattern classes `%a %l %u %d %w` use `Character.isLowerCase`/`isUpperCase`/`isDigit`, which differ from Rust's for some units (U+0295, every non-ASCII digit); the port carries the JRE's own tables, compared over all 65536 UTF-16 units by `javachars`. Found by the oracle: Kahlua's back reference check is inverted (`%1` to a closed capture is "invalid capture index", `%0` reads index -1), `loadstring` keeps only the low byte of each unit of its source, a lone surrogate is printed as `?`. UNKNOWN: a back reference to a capture slot the call never opened (the original reads the pooled `MatchState` an earlier call left; the port's slots start empty), `%f`/`%e` of numbers above about 1e300 (the original loops forever), `split` with a real regular expression (PLACEHOLDER, throws "not ported"; the game's own scripts use none).

## Lua virtual machine by direct port (2026-11-15)
`sh tools/oracle.sh luavm` → `OK   luavm: 1317 lines identical`. The original Kahlua VM (`J2SEPlatform.newEnvironment`, which also runs the game's `stdlib.lua`; `LuaCompiler.loadstring`; `KahluaThread.pcall`, on the game's own JRE 25) and the port run the same 49 Lua cases from `tests/lua_vm_cases.txt`, each in a fresh environment, and print everything the case prints plus what it returns (numbers as raw bits). Identical on: number to string (JDK `Double.toString`), arithmetic, `%`, `^`, string to number coercion (`"0x10"` is not a number), -0.0 turned into +0.0 by the original's boxing, comparisons, concatenation and its metamethod rules, every metamethod (`__index` chains, `__newindex`, `__call`, `__eq`, `__lt`, `__le`, `__len`, `__concat`, `__unm`), protected metatables, varargs and `select`, closures and upvalues, numeric and generic `for`, `pairs` order (insertion order), `#t` on tables with holes, -0.0 and NaN keys, `error` with any value, `pcall` results and stack trace text, the error messages of the VM and libraries, a `NullPointerException("Method name is null")` the original throws while logging an error inside an unnamed function, coroutines (create, resume, yield, status, running, wrap, dead and outside-coroutine errors), tail calls, the 1000-frame stack overflow, `loadstring` and its syntax errors, `table.*`, `math.*` without the functions below, `string.sub`/`char`/`byte`/`lower`/`upper`/`reverse`/`trim`/`len`/`rep`, `tostring`/`tonumber`/`type`/`rawget`/`rawset`/`rawequal`/`unpack`/`setmetatable`/`getmetatable`/`collectgarbage` options. Not ported (calling it throws "not ported"): `table.newarray`. The string, math, os, random and array libraries are in the sections above. UNKNOWN: `collectgarbage("count")` (zeros in the port), the error logs and `Core.debug`. The game's own `media/lua/shared` runs on this VM since E39 (first section); the window client still uses `zomboid-lua`.

## Lua compiler by direct port (2026-11-15)
`sh tools/oracle.sh luacompile` → `OK   luacompile: 103506 lines identical`. The original Kahlua compiler (`org.luaj.kahluafork.compiler.LexState.compile`, run on the game's own bundled JRE 25 because UTF-8 decoding and `Double.parseDouble` are JDK behaviour) and the port compile the same sources and print every prototype: name, file statics, parameters, vararg flag, max stack, upvalue count, every instruction word, line table, constants (doubles as raw bits), local names, nested prototypes; or the exception message. Identical on: all 1395 `media/lua/**/*.lua` files of the game (20407 prototypes, 1.45 million instructions; none fails), read the way `LuaManager.RunLuaInternal` reads them (UTF-8 reader, chunk name = file name), and 49 hand-written cases in `tests/lua_compile_cases.txt`: numbers (hex, exponents, `f`/`d` suffixes Kahlua accepts, malformed), long strings and comments, escapes, non-ASCII text (the lexer keeps only the low byte of each UTF-16 unit and re-decodes as UTF-8), a byte order mark (the original throws ArrayIndexOutOfBoundsException while building the error message, and so does the port), every syntax error message, `continue` not being a keyword, constant folding, `and`/`or` jump lists, table constructors past 50 array items, the 200-locals, 60-upvalues, 200-syntax-levels and jump-length limits. Not ported yet: the Kahlua VM that runs these prototypes, the standard library, `Core.debug` local-variable line ranges.

## Outfit randomization by direct port (2026-11-15)
`sh tools/oracle.sh outfitrandom` → `OK   outfitrandom: 23310 lines identical`. Inside the booted original server, its own `LocationRNG`, `Color.HSBtoRGB`, `OutfitRNG.randomImmutableColor`, `ClothingDecals.getRandomDecal` and `ClothingItemReference.randomize` are run with fixed seeds and compared with the port's. Results match on: the generator's state and its floats and bounded ints for 7 seeds and 9 bounds (0, negative and Integer.MAX_VALUE included), the per-square seed; HSB to RGB for 192 inputs, out-of-range ones included; 80 random clothing colours with and without the NoBlackClothes sandbox option; the 21 decal groups of `clothingDecals.xml` (case-insensitive lookup, 6 seeded picks each, unknown and blank names); and every item of a clone of every outfit of `clothing.xml` (170 female and 239 male, in name order; the original shuffles them) randomized under its own seed, with and without NoBlackClothes: worn or not, hue, tint to the bit, base texture, picked sub item, texture choice and T-shirt decal, plus the next draw afterwards. UNKNOWN: a random hue (no outfit item in the data allows it), mods' decal groups, the hair, beard, top and pants part of `Outfit.Randomize`, and the decal files' contents. Zombies are not dressed from this yet.

## Clothing items by direct port (2026-11-15)
`sh tools/oracle.sh clothingitems` → `OK   clothingitems: 3591 lines identical`. The booted original server's file guid table (`media/fileGuidTable.xml`, 1795 entries) and `OutfitManager.getClothingItem` for each of its guids are compared with the port's. The probe waits for the original's asynchronous asset loads. Results match on every table entry and on lookups both ways in other letter case. All 1795 clothing items match on guid, name, load state (none failed), models, static flag, base textures, attach bone, masks, mask folders, texture choices, hue and tint flags, decal group, shader, hat category, spawn-with list, and `isHat`/`isMask`/`hasModel`. UNKNOWN: mods' tables and clothing, malformed values, and the clothing assets that script items attach.

## Outfits by direct port (2026-11-15)
`sh tools/oracle.sh outfits` → `OK   outfits: 12331 lines identical`. The booted original server's `OutfitManager` (from `media/clothing/clothing.xml`) and `PersistentOutfits` (after its `load()` of the save's `z_outfits.bin`) are compared with the port's reading of the same files. Results match on all 170 female and 239 male outfits, compared in name order because the original shuffles its lists at random. Each outfit matches on its flags, mod id `game`, immutability, textures, every item reference with sub items (11113 in all, guids prefixed `game-`, probabilities to the bit), and the case-insensitive lookup by name. They also match on the 500 seeds, the persistent outfit data of all 265 clothing.xml names (index, name, seed use, name list), the female and male lists, and `getOutfit` for 37 ids. UNKNOWN: the random list order after `Collections.shuffle`, mod clothing, custom outfits that the Lua `ZombiesZoneDefinition` registers, outfit randomization, and the clothing item files. Zombies are not dressed from this yet.

## Global mod data and instance counters of saves by direct port (2026-11-15)
`sh tools/oracle.sh moddata` → `OK   moddata: 1338 lines identical`. The save's `global_mod_data.bin` and `iTrack.bin` are copied over the booted original server's own. Its `GlobalModData.load` and `InstanceTracker.load` read them, and the port reads the same bytes. Results match on: the two global tables (`forageData`, `UniqueVehiclesSpawned`, empty) in `collectTableNames` order, which is the Java HashMap order and is reproduced; the two instance groups in their HashMap order; and `exportGroup` as text and CSV with keys sorted (`Container Rolls`: 80 counters, `Item Spawns`: 583 counters). UNKNOWN: non-empty global tables from this file, blank keys, repeated groups, the unsorted and count-sorted exports (Trove hash order not reproduced), and Windows line endings.

## Game time and climate of saves by direct port (2026-11-15)
`sh tools/oracle.sh gametime` → `OK   gametime: 10 lines identical`. Inside the booted original server, `GameTime.load` reads the save's `map_t.bin` (world version 249, 566 bytes, read to the end) as a single-player game does (`GameServer.server` false during the call), starting with no mod data tables. The port reads the same bytes. Results match on: the clock and calendar (11:25, day 8, month 6, 1993, 0 nights, target 750, multiplier 1), `getHour`, `getMinutes`, `getWorldAgeHours`, the minute stamp (265), the game time's mod data (`dynamicRadio`: one channel table, compared as sorted keys), the poisonous berry and mushroom, the helicopter (day 7, 15 to 18), and the climate's simplex offsets, snow, fog and air front. Also matched: the weather period's running flag (not running), the three thunder clouds' flags (none running), and the climate mod table (absent). The save has no running weather period or thunder cloud. So stage and cloud loading, admin overrides (server saves), client loading, a file without the "GMTM" header, and loading into a table that already has entries are ported but UNKNOWN. The state of the two mod data tables in a real single-player start before the load is also UNKNOWN. Day/night lighting from this time is not wired yet.

## Animal zones and meta cells of saves by direct port (2026-11-15)
`sh tools/oracle.sh animalzones` → `OK   animalzones: 125 lines identical`. Inside the booted original server, `IsoMetaCell.load` reads the save's `metagrid/metacell_32_45.bin` and `IsoMetaGrid.loadAnimalZones` reads its `map_animals.bin` (world version 249, read to the last byte). The port does the same into a meta grid built from the same lot headers. Results match on everything compared: the cell's "animal zones generated" flag (set) and all 121 animal zones (ids, type, name, box, level, geometry, width, points, original name, action, animal type, both spawn flags, junction lists). The zones are compared in id order. All 121 are polylines: 45 Eat, 39 Follow, 34 Sleep, 3 with an empty action. The save stores every one of these zones with the box (2147483647, 2147483647) 2×2, which is how the game wrote them. The original therefore puts none of them into a cell, and neither does the port. The file has no junctions. So the cell registration of animal zones and junction loading (`distanceFromStart`) are ported but unmeasured: UNKNOWN. Animal zones made at a new world's start from `objects.lua`, their junctions, and the animal population are not ported yet.

## Zone areas and triangles by direct port (2026-11-15)
`sh tools/oracle.sh zonetriangles` → `OK   zonetriangles: 14556 lines identical`. On every one of the save's 5,497 zones the original server calls `Zone.getTotalArea`. For the 38 polygons and the 664 wide polylines this triangulates the zone through the native `libPZClipper`: the `Clipper` union, then mapbox earcut. The port does the same with its own Clipper2 and earcut. All 702 triangulations are bit-identical: the triangle corners, each triangle's area and the total area, 3,202 triangles in all. No zone raised an exception. The other 4,795 zones return width times height, also identical. The save's rings have at most 40 points and no holes. So earcut's z-order path (rings over 80 points) and hole bridging are ported but unmeasured: UNKNOWN. So are the native `clipAABB` and `getPolygon` (zone splitting), clip paths and offsets. `pickRandomLocation`, which draws from these triangles with the game's `Rand`, is not ported yet.

## Zones of saves by direct port (2026-11-15)
`sh tools/oracle.sh mapzone` → `OK   mapzone: 6991 lines identical`. Inside the booted original server, `IsoMetaGrid.loadZone` reads the isolated save's `map_zone.bin` (world version 249, read to the last byte). The port reads it into a meta grid built from the same lot headers. Both register the same 5,497 zones in the same order: 4,794 rectangles, 38 polygons, 664 polylines with a width and 1 without. That covers 2,703 Nav roads, 1,552 ZombiesType, 353 Ranch, 332 SpawnPoint, 171 ZoneStory, 168 Region and others. Fields, points, ids and the preferred-type flag (2,744) all match, and no zone is rejected or skipped. The 957,848 zone registrations in 817,146 meta chunks of 1,489 cells are identical. They are compared per cell as a hash over chunk index, zone count and zone indices. They exercise `Zone.intersects` on every geometry, including the outlines of the 664 wide polylines that the game's native Clipper library makes. The outline points themselves (`sh tools/oracle.sh zoneoutlines` → `OK   zoneoutlines: 7655 lines identical`, in the default run since 2026-11-15): all 664 are byte-identical to the native ones, point for point in the native order, first vertex included. They are made by the ported Clipper2 1.5.4 `ClipperOffset` offset and the `Clipper64` Vatti union (`crate::native::clipper2`). That case exercises only the closed-subject union with the positive rule into a `PolyTree64`. The engine's open paths, clip paths, the other clip types and fill rules, and the flat-path output are ported but are checked only by hand-made unit cases, not against the native library: UNKNOWN. Intersection nodes at the same point are sorted stably; libc++'s `std::sort` is not stable, so a different processing order there is possible and unmeasured. The save has no spawned-zombie zones, no construction marks and no pre-215 ids, so those paths are ported but unchecked. Zone triangulation (random points in a zone), zone stories and the client's use of zones are not ported yet.

## Rooms and buildings of saves by direct port (2026-11-14)
`sh tools/oracle.sh mapmeta` → `OK   mapmeta: 4926 lines identical`. The original server boots with the isolated save's `map_basements.bin` in its own save folder and loads its 785 basement placements, and so does the port: the same 9,978 buildings with the same ids and meta ids. Then the original `IsoMetaGrid.load` and the port read the save's `map_meta.bin` (world version 249, cells −250..250, read to the last byte) and leave the same state in all 4,065 loaded cells. That is 91,646 rooms (34 explored, 22,664 with lights on) and 9,978 buildings (662 alarmed with their alarm decay, 27 seen, 1 visited, key ids and loot respawn hours), plus 125 possible stashes. The 4 room meta ids of cell 25,33 that the original reports as invalid are logged identically by the port. The comparison runs after both sides reset rooms and buildings to their Java field defaults. What `IsoMetaGrid.Create` draws from the global `Rand` at boot (initial lights, alarms, key ids) still differs for rooms the save does not cover: UNKNOWN parity, not reproducible. The save has no safehouses, non-PvP zones, factions, designation zones or unique stories, so those readers are ported but unchecked. The client does not use this state yet (lights, alarms, explored rooms on the map).

## The local player of saves by direct port (2026-11-14)
`sh tools/oracle.sh chunksave` → `OK   chunksave: 90883 lines identical`: besides the chunks and vehicles, the original server's `IsoPlayer.load` and the port's give the same state for the one local player of the isolated save's `players.db` (row 1, world version 249, 4,363 bytes, all of them consumed on both sides). This covers position and facing, modData (hotbar, fitness timers), the survivor descriptor, human visual, the inventory (8 items, the key ring's container, 6 worn items by body location), the 24 stats, the 17 body parts with their wound fields, overall health, the thermoregulator and its 17 nodes, XP with 2 perks, nutrition, the hours survived, display name, tag and the saved-vehicle seat. The save's character is uninjured and has no traits, cheats, read books, recipes or craft history. Those paths are ported but this save does not exercise them, so their parity is UNKNOWN. Not compared: the random speech colour, `LogLevelPerk` events, `BodyLocationGroup` checks. Wounds that the original re-rolls with `Rand` while loading stop the port with `not ported:`. The client does not draw the player from the save yet.

## Vehicles of saves by direct port (2026-11-14)
`sh tools/oracle.sh chunksave` → `OK   chunksave: 90822 lines identical`: besides the 380 chunks, the original server's `BaseVehicle.load` and the port's give the same state for all 5 vehicles of the isolated save's `vehicles.db` (Base.VanAmbulance, Base.CarStationWagon2, Base.CarSmallSmashedFront, Base.SmallCarBurnt, Base.VanSeatsBurnt): position, facing, physics height, rotation, durabilities, engine, key, lights, lightbar, colour and rust, alarm, blood, towing, and all 116 parts with their 106 installed items, 18 part containers (163 items in all), 16 windows, 14 doors, 12 lights, 3 engines and 3 radios. Exclusions are listed under E23 in `docs/PORT.md`; the window client does not draw vehicles.

## Window client on the player's save (2026-11-14)
`zomboid-client .. 32_45 --save profile/Saves/Sandbox/2026-11-07_22-34-13 …` reads all 380 chunk files of cell 32,45 from the isolated save (checked by the ignored test `the_players_save_supplies_its_chunks_and_their_overlay_sprites`) and creates the other 644 chunks from the map. Image comparison against the real game frame `screenshots/game_clean2.png`, crop 650,300 1280×600, camera -216704 639720, zoom 1.0, 1920×1050, player 8303.5 11689.5, `--level 2 --lit-room`: mean |luma diff| 12.54 for the map-only scene (`port_map_rosewood_2026-11-14.png`), 12.42 with chunks from the save, 12.44 with the save's overlay sprites (`port_save_rosewood_2026-11-14.png`; the books on the shelves now appear, their colours differ from the game frame). The save loads, but the frame is not yet the game's: lighting, the overlay tint, characters, zombies and vehicles are not drawn as the game draws them. UNKNOWN: whether the game frame was taken before or after the save's last write (the books' colours may come from a later loot state).

## Item contents of saves by direct port (2026-11-14)
`sh tools/oracle.sh chunksave` → `OK   chunksave: 90497 lines identical`: in the same 380 chunks the original server's `InventoryItem.load` and the port's give the same state for all 2,337 items (ComboItem 853, Literature 482, Clothing 286, HandWeapon 261, DrainableComboItem 203, Food 158, InventoryContainer 50 with their contents, AlarmClock 17, Key 10, Radio 8, AlarmClockClothing 4, Moveable 2, MapItem 2, WeaponPart 1): uses, condition (42 below max), colours, capacity, modData and custom names (310 renamed items), keys, ammo, attachment, 47 recorded-media items resolved through the save's `recorded_media.bin`, rotations, and the subclass fields of food, books, clothing, weapons, bags, alarms, radios, maps and furniture. Fields that come from the item script or `synchWithVisual` rather than the save (visuals, clothing blood/dirt, some weapon fields, furniture names) are listed under E21 in `docs/PORT.md`. Animal items, key rings, fertilized eggs and animal tracks are not ported; this save has none.

## Saves by direct port (2026-11-14)
`sh tools/oracle.sh chunksave` → `OK   chunksave: 86830 lines identical`: all 380 chunks of the isolated profile's save (`profile/Saves/Sandbox/2026-11-07_22-34-13`, world version 249) read by the original server's own `IsoChunk.LoadFromDiskOrBuffer` and by the port give the same chunk state, 28,642 squares (room ids, erosion, flags, modData), 43,263 objects (class, sprites, names, flags, attached sprites, wall blood splats, overlay, components, modData and the class fields of doors, windows, curtains, frames, trees, light switches, barbecues, fireplaces, stoves, washers/dryers, radios/TVs, mannequins, floor items), 651 containers with their item registry types and ids, and the one corpse (descriptor, visual, container). `sh tools/oracle.sh worlddictionary` → `OK   worlddictionary: 5584 lines identical` for that save's `WorldDictionary.bin`. Item contents are compared since E21 (section above); component contents and the other exclusions are listed under E20 in `docs/PORT.md`; the port does not write saves; the window client loads them since E22 (section above).

## Procedural basements by direct port (2026-11-13)
`sh tools/oracle.sh basements` → `OK   basements: 5098 lines identical`: with the same seed the port chooses the same 785 basement layouts and ends with the same rooms, buildings, ids and room lookups as the live server world in the 25 cells checked. Room ids of the port now match a real new world for that seed. (Corrected 2026-12-26: this said the squares are not generated.)

`Basements.onNewChunkLoaded` → `NewMapBinaryFile.SpawnBasementInChunk` builds them into a brand-new chunk (`iso/new_map_binary_file.rs`): `sh tools/oracle.sh basementchunk` → `OK   basementchunk: 86733 lines identical`. Covered: the chunks of the first placement of every layout the world of seed DeadOxideOracle chose (395 chunks: tiles, rooms, doors, windows, tints and the next draw of `Rand`). Left out: chunk (1038, 1445), where the difference is a water dispenser of the ordinary map: the original draws its fluid amount (`FluidContainerScript.getInitialAmount`, two draws) when the tile loads, the port does not. Not covered: `SpawnBasement` into loaded chunks (a debug command), the room lights. Chunks a save already holds keep what they have, as in the original.

## Square collision matrices and entity sprite marks by direct port (2026-11-13)
`ItemsProbe` runs inside the booted original (`ServerHarness`) and prints every item script (`ScriptManager.getAllItems`, sorted by full name) with 340 fields read by reflection (floats as bits); `pz-dump items .. <field list>` prints the same from the port. `sh tools/oracle.sh items` → `OK   items: 5092 lines identical` (display names from EN `ItemName.json`, resolved model names included). `aimingMod` is not compared (rewritten at run time by item instancing from Lua); what else is out is listed under E19 in `docs/PORT.md`.

`sh tools/oracle.sh collide` → `OK   collide: 1315 lines identical`: for every square of the 16 spawn chunks the original's property set and collide/path/vision matrices equal the port's. `sh tools/oracle.sh entitysprites` → `OK   entitysprites: 879 lines identical`: entity script order and sprite marking. The client's movement still uses its older flag grid (`sim::Collision`), not these matrices.

## Chunk objects by direct port (2026-11-13)
`ChunkObjectsProbe` runs `CellLoader.LoadCellBinaryChunk` inside the booted original with a seeded `java.util.Random` as `Rand`; `pz-dump chunkobjects` does the same through the port. `sh tools/oracle.sh chunkobjects` → `OK   chunkobjects: 1347 lines identical` (16 chunks around the Rosewood spawn house). Whole cell 32_45: 2 of 84,711 lines differ, traced with `-Doracle.trace=1` to two draws in `FluidContainerScript.getInitialAmount` in one chunk. What is and is not compared is listed under E5 in `docs/PORT.md`. The window client still builds its scene with the older `zomboid-content` readers.

## Meta grid by direct port (2026-11-12)
`MetaGridProbe` runs inside the booted original (`ServerHarness`), builds a fresh grid with the original `IsoMetaGrid.Create()` and prints the building list hash, adjacent-cell flags, per-chunk room ids and a per-cell hash of room lookups; `pz-dump metagrid .. "Muldraugh, KY" 30 43 34 47` does the same through the port. `sh tools/oracle.sh metagrid` → `OK   metagrid: 1548 lines identical`. The building list order (Java `HashMap` iteration over 4,065 header names) is reproduced. The live world's grid additionally contains basements, which are not ported: room ids of houses with basements therefore still differ from a real save.

## Chunk tile data by direct port (2026-11-12)
`LotPackProbe` calls the original `IsoLot.get` for every chunk of a cell range; `pz-dump lotpack` does the same through the port. `sh tools/oracle.sh lotpack-all` → `OK   lotpack: 8130 lines identical` for all 4,065 cells (4,162,560 chunks); the 25-cell Rosewood range runs in `tools/engine_check.sh`. This is the data `IsoCell.PlaceLot` consumes; object creation from it is the next slice.

## Cell headers by direct port (2026-11-12)
`LotHeadersProbe "Muldraugh, KY"` drives the original `IsoMetaGrid.MetaGridLoaderThread.loadCell` over all 4,065 `.lotheader` files (single thread, empty zombie-voronoi list) and prints headers, rooms and buildings; `pz-dump lotheaders .. "Muldraugh, KY"` prints the same from `zomboid-engine`. `sh tools/oracle.sh lotheaders` → `OK   lotheaders: 1037796 lines identical` (45.7 MB). Limits are listed under E2 in `docs/PORT.md`. `zomboid-content::lot` (the older reader the client uses) is not replaced yet.

## Tile definitions by direct port (2026-11-12)
`TileDefsProbe` calls the original `IsoWorld` loading sequence for the seven vanilla `.tiles` files (reflection on the private methods, `GameServer.server = true`, no mods, no scripts) and prints one line per sprite of `IsoSpriteManager.namedMap`. `pz-dump tiledefs ..` prints the same from `zomboid-engine`. `sh tools/oracle.sh tiledefs` → `OK   tiledefs: 61228 lines identical` (10.7 MB, sha256 in `tests/golden/engine/tiledefs.<os>.sha256`). Fields compared are listed in `docs/PORT.md` (E1). Deviations chosen on purpose and invisible in that dump: property ids are assigned in key order instead of Java `HashMap` order; `initSurface` is computed per call instead of cached. UNKNOWN/unverified: `loadedTileDefinitions` (textures are absent headless), mod tile files, `EntityScriptName` values (scripts not loaded in the probe). The window client does not use this loader yet.

## Progress measurement (2026-11-10)
- Lua compile coverage: 1395/1395 installed files (100%), `cargo run -q --release -p zomboid-lua -- .. compile`. Compile and execution share a narrow numeric-suffix retry; it preserves strings and comments. This measures syntax coverage, not game compatibility; full Kahlua lexing remains UNKNOWN.
- Lua warning oracle: 22/22 recorded normalized lines (100%) as a sorted multiset, compared with `tests/golden/lua_real/client_lua_warnings.txt` using the equivalent PowerShell filter and sort. This covers only the logged warning categories in that fixture, not their order or all Lua behavior.
- Texture names resolved: 25981/26063 (99.69%) in `zomboid-ctl resolve ..`; 82 remain unresolved and their rendering behavior is UNKNOWN.
  CORRECTED 2026-12-08: that measure compared the names with pack textures, which is not how the game looks them up. IsoCell.PlaceLot looks a name up in `IsoSpriteManager.namedMap`; measured with the oracle case `tilenames` (original vs port, 26,064 lines identical): 25,927/26,063 names are sprites the original game can place, the other 136 are missing in the original too (it logs `Missing tile definition` and places nothing). 76 of the 82 pack-less names are sprites the game does place; only 6 are in neither. See "Format families measured (2026-12-08)" at the end.
- Overall game parity percentage: UNKNOWN. Scope and weighting have not been measured; these percentages cannot be averaged into a 1:1 completion figure.
- Full Windows check passed on 2026-11-11: `pwsh -NoProfile -File tools/check.ps1` ran fmt, workspace Clippy, 38 workspace tests and the Lua warning diff: `require + map-objects + Mannequin warnings IDENTICAL (22 lines)` / `ALL CHECKS PASSED`. One real-content scene test was ignored in this run and passed when explicitly run separately. The PowerShell equivalent uses a local fxc wrapper because this host's Git Bash cannot initialize MSYS and fxc cannot resolve GPUI's include in the Cargo cache. The original `sh tools/check.sh` itself remains unavailable on this host.
- Current headless port screenshot: `screenshots/port_adjacent_2026-11-11.png`, Rosewood x=8303.5, y=11689.5, z=0, zoom 1, 1920x1050, experimental `--lit-room`. `cargo run -q --release -p zomboid-ctl -- imgdiff .. screenshots/game_clean2.png screenshots/port_adjacent_2026-11-11.png 650 300 1280 600` reports mean luma difference 12.55/255 at shift (0,0), on the specified crop and existing paused-night oracle. This is not whole-frame parity; player rendering, lighting and visibility remain incomplete, and the still does not test movement or windows.
- `node tools/gen_progress.mjs` refreshed the local site on 2026-11-11: 36 tests in four core crates, 22/22 selected warning lines. Its overall 20.5% and per-area percentages are explicitly subjective weighted estimates, not measured compatibility; overall actual parity remains UNKNOWN. Launcher tests are excluded from that site count.

## Kahlua numeric literals (2026-11-10)
The installed jar's Kahlua compiler and VM were invoked headlessly with `tests/original_probe/FloatProbe.java`, using the bundled JRE; the tested expressions and observed outputs are recorded in `docs/PORT.md`. The Rust tests check those ten values and three malformed cases. On those samples the results agree; this is not a complete lexer comparison. The fallback also preserves quoted and long strings and comments in a separate Rust regression test. It remains a partial adapter invoked after a malformed-number error; untested Kahlua forms and full script behavior remain UNKNOWN.

## Translator formatting (2026-11-10)
(On 2026-11-16 `tests/original_probe/TranslatorProbe.java` was replaced by the command-file probe of "Translations by direct port"; its 19 templates are among that probe's `fmt` cases.) `TranslatorProbe` invoked the installed jar's `zombie.core.Translator.getText` with controlled entries in its UI map. The Rust test covers 18 cases observed from that oracle: string and positional substitutions, legacy `%1` forms, escaping, insufficient arguments, malformed conversions and two templates from the installed EN files. All 18 produce the recorded original output. The actual `Challenge_Challenge2_WaveStart` entry was also exercised through the Lua harness with arguments 4 and 9; it returned `Wave 4 in : 9 (press Enter to skip)`, matching the original probe on the same template and arguments. Other Java Formatter conversions, object stringification, warnings, language fallback and translation loading semantics remain UNKNOWN or incomplete; 18/18 is coverage of these selected cases only, not a percentage for the translator.

## Russian translation loading (2026-11-11)
`TranslationLoadProbe` initializes the installed game's filesystem with `/tmp/pz-translation-probe` as cache, initializes `Languages`, selects RU in `Core`, and invokes the original `Translator.loadFiles` without opening a window. Two runs produced the same selected lines in `tests/golden/translator_load_ru.txt`: the stack is EN then RU, `Challenge_YouHaveOneDay_name` returns the Russian value, absent RU key `UI_servers_last_wipe` falls back to English, and a missing key returns its key / null via `getText` / `getTextOrNull`. The Rust test loads the actual installed RU and EN JSON and compares those three cases through the Lua functions. `ZOMBOID_LANG=RU CARGO_HOME=/tmp/pz-cargo cargo run -q --release -p zomboid-lua -- .. run 'return getText("Challenge_YouHaveOneDay_name")'` printed `У вас один день`. The runtime now accepts `ZOMBOID_LANG` and defaults to EN; non-EN languages currently use the same EN → selected-language assumption. Only RU was checked for the complete loading and lookup cases; ES_MX's stack was observed as EN → ES_MX, but its fallback lookup was not checked. Other languages, mods, duplicate keys, exact error handling and runtime language switching remain unverified. This is the Lua harness, not an in-game language selection UI.

## Recipe name translation (2026-11-11)
`RecipeNamesProbe` initializes the original translation loader in RU and captures `Translator.getRecipeName` and `getTextOrNull` for seven keys twice, with identical output in `tests/golden/recipe_names_ru.txt`. The samples cover Russian translations, an English fallback, unknown IDs and case sensitivity. The Rust harness loads `Recipes.json` into a separate map and binds `Translator.getRecipeName`; the test compares all seven original results and passes the first two `Base.SmithingMag1` recipe IDs through the real script-item list into the translator. This removes the previous incorrect exposure of these selected recipe keys via `getTextOrNull`. It does not establish complete category routing, mod overrides, language switching or the rendered literature UI; other Translator methods remain permissive stubs.

## Learned recipe lists (2026-11-11)
`ItemRecipesProbe` loads original scripts until the macOS Bullet native-library failure, then inspects `Item.getLearnedRecipes`. Two runs produced identical `tests/golden/item_recipes_partial.txt`: `Base.Axe` and `Base.BookCarpentry1` return null; `Base.SmithingMag1` and `Base.SmithingMag2` return ordered lists of 17 and 12 recipe IDs, including the `base:kitchentools` entry. The Rust Lua harness now returns nil or a Java-style list with zero-based `get`, and a real-content test compares all entries with the fixture using the loop shape from `ISLiteratureUI:setLists`. Empty/malformed values, mods, list mutation, recipe execution and the UI itself remain unverified. Original loading was partial, not a full game run.

## Script item properties (2026-11-11)
`ItemPropertiesProbe` loads the original scripts until the macOS Bullet native-library failure, then inspects `Base.Axe`, `Base.BookCarpentry1`, and `Base.F_Hair_Stubble`. Two captures match `tests/golden/item_properties_partial.txt`: their actual weights, obsolete and hidden booleans, skill names, recorded-media value and literature/weapon/clothing membership. `ItemTypeProbe` records all 16 built-in type names in `tests/golden/item_type_names.txt`. Rust now exposes these methods and type identifiers; a real-content test compares the selected items and names with the original fixture, and the actual `forageSystem.lua` iterator test exercises its non-obsolete/non-hidden filter. The type identifiers are Lua strings, not Java `ItemType` objects; mod-defined types, non-default obsolete/media cases, malformed properties, item list order, and the remaining getters are unverified. This is script-item data, not inventory instances or a completed UI.

## Script item list API (2026-11-11)
`ScriptItemsProbe` initializes the original filesystem with a scratch cache and calls `ScriptManager.Load()` on the installed build. On this macOS host loading stops at the Windows-only Bullet native call; 5,092 items are available at that point, not a full original load. Two runs produced identical `tests/golden/script_items_partial.txt`: the returned list is nonempty, includes `Base.Axe`, uses zero-based `get`, rejects negative and end indices, and the Lua globals return the same manager and a list of the same size. The Rust Lua harness now exposes `getScriptManager`, `getAllItems`, and `size`, `isEmpty`, `get`, `contains` on its item list. A real-content test executes the actual `iterList` function extracted from the installed `forageSystem.lua` across the loaded Rust items and checks all entries and the axe. Ordering, completeness, live mutations and broader Java collection semantics remain unverified; the partially loaded original count must not be compared as a full inventory count. `ISLiteratureUI:setLists` still requires unimplemented item methods, item types and UI.

## Translation namespaces (2026-11-11)
The real RU files repeat `Base.CannedCarrotsOpen` in `ItemName.json` and `EvolvedRecipeName.json`; map-description files also repeat `title`. Flattening all files into one `getText` map made these unrelated values visible under the wrong API. `TranslationCategoriesProbe` initializes the original loader and invokes both `Translator.getText/getTextOrNull` and `LuaManager.GlobalObject.getItemNameFromFullType/getItemEvolvedRecipeName`; two RU runs yielded identical `tests/golden/translator_categories_ru.txt`. The Rust harness now keeps item names separately and exposes `getItemNameFromFullType`, while excluding map descriptions and evolved-recipe names from `getText`. Three item keys, including an unknown key, and `title` are checked through the real Lua functions against the original output. Other `getText` namespace routing, evolved-recipe lookup, mods, script-defined names, and error semantics remain incomplete; this does not implement the game inventory UI.

## Translator value conversions (2026-11-11)
`TranslatorValuesProbe` calls the installed jar's `Translator.getText` with typed Java arguments; two runs produced the same `tests/golden/translator_values.txt`. Rust now supports `%S`, `%b`, `%B` and reuse of the previous argument via `%<s` (also for the supported conversions). Thirteen selected cases covering strings, booleans, null, simple numbers, legacy substitutions and mixed explicit/ordinary indices are compared to this fixture. Null is normalized to an empty string by the original in these cases, so `%b` produces `true`. This is a subset: width/precision, numeric conversions, Java object conversions, locale-sensitive casing and Java floating-point string formatting are not fully implemented or verified. The probe shows e.g. `1e20` and `0.0001` use Java scientific notation; Rust's conversion currently differs.

## Static adjacent-square collision (2026-11-10)
`tests/original_probe/CollisionProbe.java` invokes the installed jar's `IsoGridSquare.CalculateCollide` on synthetic z=0 square pairs with a supplied lookup, all four boolean options false and no objects. Thirteen property combinations were checked in both east/west and south/north directions (26 pairs, 52 directed results). On these cases, `solid`/`solidtrans` block entry when tested alone, `collideW`/`collideN` block crossing their respective edges in both directions, and `WallW`/`WallN` alone do not block. Door/window flags by themselves also do not change these static checks; actual door/window objects were not tested. The Rust test `static_square_flags_match_original_adjacent_samples` agrees with all 26 pairs through the scene's flag mapping and `Collision::can_step`.

Corrected the previous assumption that `WallN`/`WallW` themselves block movement. The client now derives static edge flags from `collideN`/`collideW`; its experimental LOS also uses this collision grid, so LOS can change and is not independently verified. Real walk traces, continuous diagonal response, stairs, door/window states, collision near character edges and other CalculateCollide options remain UNKNOWN.

## Static diagonal-square collision (2026-11-10)
`tests/original_probe/DiagonalProbe.java` calls the installed jar's `IsoGridSquare.CalculateCollide` for four diagonal directions, with all four squares present, z=0, no objects and all four options false. It enumerates the eight combinations of `solid`, `collideN` and `collideW` independently on each of the four squares: 4 × 8⁴ = 16,384 cases. `tests/golden/collision_diagonal.txt` records the original's results; a repeated original run produced the same file, and `sim::tests::diagonal_static_flags_match_original_oracle` compares all 16,384 to Rust. For these inputs, the original blocks when the destination is solid or any of the four edges around the diagonal is blocked; it does not block solely because a side square is solid.

The player's axis-separated movement now checks that static diagonal rule when both axes cross a square boundary in one step. Its choice to slide along one axis remains PLACEHOLDER: the oracle above checks square collision, not the original moving character's continuous response. Sliding order, character radius, missing squares, doors, window objects, stairs, other z levels and options remain UNKNOWN. The experimental LOS algorithm is separate and is not validated by this movement oracle.

## Transparent squares and window flags (2026-11-11)
`TransparentDiagonalProbe` repeats the 16,384 diagonal static configurations above using `solidtrans` instead of `solid`; its original output is byte-identical to the prior fixture, and Rust independently tests those cases. `WindowSolidProbe` enumerates 512 combinations of `solidtrans`, four window flags, two collision edges and two transparency flags on the destination in eight directions, with otherwise empty present squares, z=0, no objects and all four options false. The original's 4096 results are recorded in `tests/golden/collision_window_solid.txt`, repeated identically, and compared through the actual Rust tile-property mapping. On these samples `solidtrans` does not by itself block entry when a destination window flag is present; relevant `collideN`/`collideW` still block. This corrects the earlier unconditional treatment of `solidtrans`. Actual window objects, mixed `solid` and `solidtrans`, doors, other options and continuous movement remain UNKNOWN. LOS also shares the collision grid and has not been separately revalidated.

## Adjacent windows and hoppable flags (2026-11-11)
`AdjacentWindowProbe` tests 1,152 combinations: a `solidtrans` destination, seven flags varied on one of the nine surrounding squares, movement from west to east, z=0, all squares present, no objects and all options false. The installed jar's `CalculateCollide` output is recorded in `tests/golden/collision_adjacent_window.txt`; a second run was byte-identical. The Rust scene mapping and collision grid agree on all cases. An appropriate north-window flag on the square south of the destination, a west-window flag on the square east of it, or either hoppable flag on either square can exempt destination `solidtrans` from blocking, as can window/hoppable flags on the destination. The previous port overlooked these neighboring cases; it now retains directional window flags and hoppable properties. This is a limited synthetic square-level comparison, not a walk, window-object or jumping test. Other directions, combined flags on multiple surrounding squares, missing squares, object interaction and full movement response remain unverified.

## Adjacent window flags in eight directions (2026-11-11, macOS)
`AdjacentWindowDirectionsProbe` runs the installed 42.21.0 jar on the local Java 27 runtime. It varies seven flags on each of nine cells around a `solidtrans` destination for all eight adjacent source directions: 9,216 object-free z=0 cases with all options false. Two independent runs produced byte-identical `tests/golden/collision_adjacent_window_directions.txt`; the Rust scene mapping and `Collision::can_step` agree with all cases. This expands the earlier west-to-east test, without establishing behavior for flags on multiple cells, unloaded squares, dynamic window objects, or continuous movement.

## Mixed solid and window flags (2026-11-11)
`MixedSolidWindowProbe` varies ten destination flags, including `solid` and `solidtrans`, over all eight adjacent directions, with object-free present squares, z=0 and all options false. Two original runs produced identical `tests/golden/collision_mixed_solid_window.txt`; the Rust tile mapping and collision check agree in all 8,192 cases. This does not cover actual window objects or continuous player movement.

## Water and static collision (2026-11-10)
`tests/original_probe/WaterProbe.java` calls the installed `IsoGridSquare.CalculateCollide` on present, object-free z=0 square pairs in four cardinal directions, with all four options false. It enumerates `water`, `solidtrans` and `solidfloor` on both squares (4 × 8² = 256 cases). The original blocks movement when the destination has `solidtrans`, and also when the source has both `water` and `solidtrans`; `water` or `solidfloor` alone do not change the result in these cases. Rust aggregates flags from all tiles on a square and agrees with the stored original output in all 256 cases. This is not evidence of real swimming, object state, or how every real square's final flags are built. This rule also affects the experimental LOS because it uses the movement grid.

`WaterWindowProbe` additionally recorded 256 combinations of water, solidtrans and windowN in four directions (`tests/golden/collision_water_window.txt`). All 256 now compare equal through the Rust scene mapping. Destination solidtrans+windowN is passable in these samples, but adding water makes it blocked; the destination-water check was corrected. The previously suspected northward discrepancy was wrong: the existing adjacent-window rule accounts for the source square's windowN. Window objects, other flags and real movement are not covered.

Real-content bridge: `cargo run -q --release -p zomboid-ctl -- tiledefs ..` reports 33,568 definitions and four definitions with both `water` and `solidtrans`. The original text file explicitly gives `blends_natural_02_0` the properties `water`, `solidtrans`, `solidfloor`; `real_water_tile_uses_original_measured_collision_flags` loads the installed definitions and verifies blocked entry and exit against the corresponding `WaterProbe` square cases. This does not establish that the original character follows the same movement response. Individual definition counts do not describe properties merged across a square.

Real-scene follow-up: `cargo test -q --release -p zomboid-client real_water_square_is_wired_into_loaded_scene -- --ignored --nocapture` passed on the installed build, locating `blends_natural_02_0` at `(1,4803,0)` in cell `0_18` and loading that cell through `scene::load_region`; the resulting collision grid blocks exit in all four cardinal directions. `screenshots/port_real_water_2026-11-11.png` shows the port at this location (zoom 1, z=0, 1920x1050, placeholder player, edge of loaded cell). No original screenshot exists for comparison. This is a Rust wiring check with real data, not an original movement trace or proof that other square properties have been fully reconstructed. The integration test is ignored in ordinary runs because it loads a real cell and atlas; its explicit invocation is required.

For absent squares, `MissingSquareProbe` observes that `CalculateCollide` with these options returns false for a null destination, while a diagonal with a destination and both side squares missing returns true. This alone does not establish how the game's moving-object path treats unloaded chunks, so the client's loading-boundary behavior was not changed; it remains UNKNOWN.

| Behavior | Original evidence | Rust location | Impl | Wired | Real-content verified | Differential | Next |
|---|---|---|---|---|---|---|---|
| Content inventory / lotheader-lotpack pairing | file walk of media/maps | zomboid-content::inventory | yes | zomboid-ctl check | yes (Muldraugh 4065/4065, challengemaps 47/47) | n/a | S1 decode headers |
| LOTP index / LOTH tile names | hexdump of 0_18.lotheader, world_0_18.lotpack | zomboid-content::lot | yes | zomboid-ctl lots | yes, 8130/8130 files parse (structure only) | none | decode LOTH tail + chunk payload |
| LOTP chunk payload (z,x,y squares, skip runs) | IsoLot.load control flow (javap hint) + bytes | zomboid-content::lot::parse_chunk | yes | zomboid-ctl lots | yes: 4162560/4162560 chunks consume exactly to next offset | none (no oracle dump yet) | S2 tile defs; oracle dump of a chunk from real game |
| Chunk tile ids = index into lotheader tile_names | min/max tile id vs name count on cells 0_18/0_20/30_20 | zomboid-ctl hist | observed | n/a | 3 cells only | none | check all cells |
| PZPK texture packs v0/v1 | TexturePackDevice.initMetaData/readPage control flow (javap hint) + bytes | zomboid-content::pack; since 2026-12-08 the direct port `zombie/file_system/texture_pack_device.rs` | yes | zomboid-ctl packs; oracle `texturepacks`, `texturepacks-all` | yes: 24/24 packs, every page's metadata and every page's PNG decoded (ImageData + PNGDecoder mask) byte-identical to the original (68,062 lines) | oracle | atlas lookup |
| Tile name → sprite (IsoSpriteManager.namedMap, as IsoCell.PlaceLot) | every Muldraugh header's tilesUsed vs the vanilla sprites | pz-dump tilenames | yes | oracle `tilenames` | 26,063 distinct: 25,927 found, 136 missing in the original too; port identical (2026-12-08). The old row ("82 unresolved" vs pack textures) measured the wrong lookup | oracle | – |
| Isometric tile placement (128x64 2x tiles, orig/off rect) | visual check only | zomboid-ctl::render | yes | zomboid-ctl render | by eye: cell 41_39 window, 1982 sprites, 3 unresolved | none (no game screenshot diff) | screenshot comparison against real game
| wgpu sprite renderer, offscreen shot path | – | zomboid-client | yes | zomboid-client [--shot] | cell 41_39 by eye only | none | stream neighbouring cells; diff vs real game
| Multi-cell region + layered atlas | – | zomboid-client::scene::load_region | yes | zomboid-client | 3x3 cells by eye (tests/out/region.png) | none | verify missing sprites vs real game; streaming
| Tile properties (tiles.txt) | newtiledefinitions.tiles.txt etc. (text) | zomboid-content::tiledefs | yes (1 unit test) | zomboid-ctl tiledefs, client collision | 33,568 defs parsed on real files | none | check against binary .tiles; property semantics |
| Static collision from solid/solidtrans/water/collide* | original CalculateCollide on synthetic adjacent squares | zomboid-client::scene + sim | partial | window WASD | real tile properties loaded; no real movement trace | 26 cardinal pairs, 16,384 diagonal and 256 water cases, z=0, no objects | unloaded cells, doors, windows, continuous movement, stairs, original player walk trace |
| Lua compile of media/lua | game's Lua files, stock Lua 5.1 with limited numeric-suffix fallback | zomboid-lua compile | partial | cargo run -p zomboid-lua -- .. compile | 1395/1395 | numeric samples below | implement and verify remaining Kahlua lexical semantics |
| Lua execution with stubbed Java API | – | zomboid-lua run | harness only | – | 1349/1395 run w/o error under stubs (not meaningful) | none | real Events/ScriptManager/etc.
| Script file grammar (media/scripts) | file inspection + grep counts | zomboid-content::script | yes (2 tests) | zomboid-ctl scripts | 1004/1004 parse; counts match grep for craftRecipe/vehicle | none | property typing, item/recipe interpretation |
| ScriptManager items + Events registry (Lua) | media/scripts content only; Events semantics assumed (Add/Remove/Trigger) | zomboid-lua::scripts | yes | zomboid-lua run | spot check: Axe weight, event dispatch, 5105 items | none | method surface (FindItem...), recipes, B42 item fields; capture real Lua log
| getText / getTextOrNull (EN) | Translate/EN/*.json; Translator.getText oracle on 18 templates | zomboid-lua::text | partial | zomboid-lua run | EN lookup and Challenge template | 18 selected formatting cases | full Java Formatter, object conversion, language selection/fallback and warnings |
| WorldGenUtils file listing for Lua | usage in WorldGen/Biomes.lua + Features.lua only; recursion/order assumed | zomboid-lua::scripts | yes | zomboid-lua run | server WorldGen chain loads: 294/294 files execute | none | confirm against real game
| Fixed-step world, RNG, placeholder zombies | none (values invented) | zomboid-client::sim::World | yes (4 tests) | window | determinism only | none | measure real speeds/vision/spawn; oracle trace
| Cell/tile/level decoding end-to-end vs real game | real game screenshot + players.db position (Rosewood spawn 8303,11689) | zomboid-client::scene + content::lot/pack | yes | zomboid-client --shot | qualitative content+placement match of one room (tests/golden/spawn_rosewood) | no pixel diff | numeric diff with equal zoom; more locations

## Lua `require` oracle diff (zomboid-lua run vs tests/golden/lua_real/client_lua_warnings.txt)
Measured: harness executes shared 373/374, client 716/727, server 294/294 files.
- MATCH: 5x `recursive require(): server/WorldGen/WorldGen.lua`; all 10 `require("...") failed` lines of the real client (ISLootWindowControlHandler x2, pzapi/ui/ui, ISInventoryTransferAction, ISPlayerData, ISVehicleMenu, ISInventoryPaneContextMenu, ISContextMenu, CCampfireSystem, ISAnimalPickMateCursor).
- MISSING in harness: `recursive require(): server/WorldGen/attachments/Priorities.lua` (load order differs).
- EXTRA in harness (not in real log): 2x `require("DebugUIS/...") failed` (debug UI is not loaded by the real client), 1x recursive `server/WorldGen/Biomes.lua`.
- Not reproduced: namedColorToTable ProgressYellow, "can't find map objects file" x10, Mannequin zone error (need map-objects loader / color table).
- 11 client + 1 shared files still error from stubbed Java API (numeric `for`/`math.max` on stub values, Java `.contains`, `0.0f` literal is a Kahlua-only syntax).
This is a partial match, not full parity; load order is not yet confirmed identical.

## Screenshot numeric diff (zomboid-ctl imgdiff, tests/golden/spawn_rosewood)
`zomboid-ctl imgdiff .. game_ingame.png port_z0.png` (4x box downsample, luma): mean |diff| = 80.4/255 at zero shift;
the best shift found (76.8) sits on the search bound (dy=-120 px), i.e. the search is inconclusive and the images are NOT close.
Causes not yet separated: game HUD/lighting/zombies/day-night, 82 unresolved tile names, the known ~29 px vertical offset, scale.
Consequence: the earlier "qualitative match" only supports the cell/level/coordinate mapping, not visual fidelity.
Widened search (±320 px x, ±240 px y): best 68.2 at (-240,-320) px, still far from 0 and far from the claimed ~29 px offset,
so a plain luma diff does not align these frames. Needs masked comparison (exclude HUD, compare structure/edges) before it is a usable oracle.

## Unresolved tile names (82) breakdown (zomboid-ctl resolve)
camping_04 x35, vegetation_groundcover_01 x23, vegetation_trees_01 x11, lighting_outdoor_01_off x4, rooftop_furniture x2,
furniture_seating_indoor_03FIX x2, camping_03 x2, street_decoration_01 x1, jumbo_tree_01 x1, carpentry_02 x1.
The sheets themselves are present in the packs (camping_04_ strings occur in Tiles2x.pack); only these specific indices are absent from
every pack's index, so they are likely sparse/blank slots, but that is NOT verified against the real renderer (UNKNOWN: whether the game draws anything for them).

## Camera/offset result (measured, one sample)
Region-restricted imgdiff (room area x650..1280,y300..600) found best shift dx=0, dy=-88 px; re-rendering with cy 639808 -> 639720 gives
best shift (0,0) and mean|luma diff| 50.5 -> 35.6 (remaining diff = game lighting/fog-of-war/HUD/characters, not geometry).
Derivation: tile-centre feet iso y = (8303.5+11689.5)*32 = 639776; the real camera centre is 56 px above the feet (639720); horizontal exact.
Fixed in the port: follow camera now = feet - 56 px (CAM_OVER_FEET), and the player marker bottom is at iso() (it was 32 px too low).
Caveat: single sample at zoom 1, z=0; other zoom levels / floors / movement not verified. Golden: screenshots/port_z0_aligned.png.
The older "~29 px" figure was an eyeball estimate and was wrong.

## UPDATE: require-warning parity (supersedes the 16/18 note above) — tests/lua_require_parity.sh
All 11 `require` / `recursive require()` warning lines now match the real client log EXACTLY (diff empty). Two real rules found by the diff:
1. load order is case-insensitive path order (lowercase `attachments/` before `Biomes.lua`), which produces `recursive require(): .../attachments/Priorities.lua`;
2. module lookup is case-insensitive (`DebugUIS/...` resolves to `DebugUIs/...`).
Still not reproduced (non-require lines): ProgressYellow color, 10x "can't find map objects file", Mannequin zone error. Client Lua errors: 2/727 files.

## Non-load-time warnings (cannot be reproduced by executing Lua files alone)
- `namedColorToTable color not found: ProgressYellow` comes from CoopOptionsScreen.lua:225 inside a function, i.e. when that screen is opened. The harness now has `namedColorToTable` with the same warning text (values for known colours are a SUBSET/approximate); needs a scenario that opens the screen to reproduce.
- `can't find map objects file: media/maps/<map>/objects.lua` (10x) and the Mannequin zone error are written by Java map loading / metazoneHandler, not by Lua load. Needs the map loader port.

## UPDATE: map-objects warnings reproduced (tests/lua_require_parity.sh now covers 21 kinds, IDENTICAL as a SET of lines with counts; emission order is NOT compared: the harness prints sorted, and the golden file order may itself be an artefact of how it was produced)
Rule found: for every maps/ subfolder with map.info (a lot directory), in reverse alphabetical order, a missing objects.lua logs
`can't find map objects file: media/maps/<dir>/objects.lua`. Exactly the 10 maps without objects.lua (all but Muldraugh) match the 10 real log lines.
Implemented Rust-side in zomboid-lua main.rs as a stand-in for the Java loader (it is NOT the real loader; it only reproduces the log).
Remaining non-reproduced: Mannequin zone error (needs real objects.lua zone parsing for Muldraugh), ProgressYellow (needs screen scenario).

## UPDATE 2: map-objects + Mannequin warnings now come from the REAL Lua (tests/lua_require_parity.sh: 22 kinds IDENTICAL as a set)
The Rust-side shim described above was WRONG about the source and has been removed: `can't find map objects file` is emitted by the game's own
server/metazones/metazoneHandler.lua `doMapZones()`. The harness now runs that real function, supplying only the Java file-access functions
(getLotDirectories, fileExists, reloadLuaFile, DebugType.Lua:error) — no hand-written knowledge of which maps lack objects.lua.
The Mannequin error (`ERROR: Mannequin zone missing properties in media/maps/Muldraugh, KY/objects.lua coords: 13583, 1299, 0`) is produced by
real Lua parsing the real 40,831-line Muldraugh objects.lua. Needed Kahlua extensions: table.wipe / isempty / newarray (added to prelude.lua).
Remaining unreproduced client-log line: ProgressYellow (screen scenario needed). Order of emission still not compared.

## Zones (objects.lua) in Rust — zomboid-content::zones, `zomboid-ctl zones <root> [map]`
Constructor-only Lua table reader (no expression evaluation). Verified against the real Lua oracle: Muldraugh has 37,389 zones both in the harness
(`#objects` after running the real file) and in the Rust parser; the one Mannequin zone without `properties` has the same coords (13583,1299,0) as the real log.
Bug found by the real file, not by the synthetic test: numbers like `.5` (no leading zero).
NOT done: the simulation does not use zones yet; zone-type semantics (TownZone, Forest, ZombiesType, Vegitation, Nav, ...) are not ported.

## Zone overlay (zomboid-client --zones <Type>, screenshots/port_zones_*.png)
Debug overlay draws zone outlines (rect/polygon edges, red 5 px dots every tile) from objects.lua at the zone's z. It RUNS (TownZone 201 dots, Vegitation 823, Nav 137, Forest 0 near the Rosewood spawn)
but the screenshots at zoom 0.35 show only sparse tiny dots; whether zone shapes line up with the real map features is NOT verified (no oracle for zone placement yet).
Side result: with the aligned camera the player marker's feet land at y~580 vs ~585 in the real game screenshot (visual check, one sample).

## Lighting oracle (first measurements; real game 42.21.0, night, paused, same spawn) — screenshots/game_clean2.png vs port_z0_aligned.png
Mean luma (0..255) by region, game vs port: room interior 56.9 vs 71.6 (ratio 0.79); room left wall 55.2 vs 88.2; lit road (light cone) 131.9 vs 133.2 (ratio ~1.0);
unlit outdoors 0.0 vs 89-116. So: (a) squares not in the player's room and not reached by a light are fully black; (b) lit ground matches the unlit-port brightness;
(c) the room interior is ~0.8 of the port. The light cone on the road comes from the building light spilling through the door — real light propagation (Java LightingJNI) is NOT ported.
One sample only (one time of day, one position). Zone-debug oracle not captured (the game was run without -debug).
Correction: `namedColorToTable ... ProgressYellow` is logged while the MAIN MENU is built (observed at menu load in stdout.txt), not when CoopOptionsScreen is opened as written above.

## Visibility mask (`--lit-room`, Scene::retain_room) — NOT working yet
Implemented as "keep only the player's room + touching room-less squares". On the Rosewood spawn it does nothing: `Square.room_id` read from the lotpack
is >= 0 for 1,121 squares in the 3x3 region but for NONE within 12 tiles of the player on any floor (z -2..3), so the player's square has no room.
Hypothesis (unverified): rooms are defined by rectangles in the .lotheader, and the per-square id in the pack is something else. Needs a lotheader room parse + an oracle.

## Agents/skills adapted from Horizon (github.com/horizon-rust/horizon)
Horizon ships `.claude/skills/vanilla-parity` (ledger-first fixes), `CLAUDE.md`/`AGENTS.md` (map, rules) and an in-game agent-control API.
Adapted here: `.claude/skills/zomboid-parity`, `.claude/skills/zomboid-oracle`, `CLAUDE.md`, `AGENTS.md`, `tools/pzdrive.ps1`.
NOT adapted: Horizon's `tools/port_ledger.py` (a method-level ledger needs the decompiled jar; ours is docs/COMPATIBILITY.md) and the control API (PZ has none; input is Win32).

## UPDATE: rooms parsed from the .lotheader; visibility mask WORKS on the spawn sample
Header layout after the 4 dimension ints (bytes of real 32_45.lotheader, parsed to byte 120,687 of 123,391; the remaining ~2.7 KB is NOT decoded):
(CORRECTED 2026-12-08: that byte count was `zomboid-ctl rooms`, the old zomboid-content reader, which stops after the rooms. The direct port of `IsoMetaGrid.MetaGridLoaderThread.loadCell` reads the buildings and the 1,024 zombie-intensity bytes too: `pz-dump lotbytes .. "Muldraugh, KY"` → all 4,065 headers read to the last byte, 31,749,022/31,749,022 bytes; the decoded values equal the original's in oracle case `lotheaders`, 1,037,796 lines.)
`u32 room_count`, then per room: `name\n`, `i32 level (= floor z, observed -2..2)`, `u32 rect_count`, rect_count x (x,y,w,h as i32, cell-local),
`u32 object_count`, object_count x (type,x,y as i32; type meaning UNKNOWN). (My first reading called the level a "tag" and the object count a "trailer" — wrong, corrected here.)
Per-square `room_id` in the lotpack is NOT the room (earlier hypothesis confirmed wrong for the purpose of visibility).
Check against the real game: cell-local (111,169) z=0 is inside `livingroom` — where the real character spawned. Tests: lot::room_tests (synthetic + real).
Visibility mask (`zomboid-client --lit-room`, Scene::retain_room): keep the player's room + touching room-less squares; the rest is black. Measured vs the real night screenshot
(screenshots/game_clean2.png, 1 sample, paused, player indoors): whole-frame mean|luma diff| 79.7 -> 18.1 /255 and the best shift is now exactly (0,0) (independent confirmation of the camera alignment).
Still different: the lit road cone (game 131.9 vs port 0), room brightness (56.9 vs 67.8), a strip of outer wall/bench and grass patches the game hides, the room's left neighbour. Day-time, other rooms, upper floors: not measured.

## Header tail after the rooms (32_45.lotheader, 2,704 bytes from byte 120,687) — DECODED (corrected 2026-12-08)
CORRECTION: the tail is the building table (`i32 count`, per building `i32 room count` and that many room indices) and then 1,024 bytes of zombie intensity (column-major 32x32), as `IsoMetaGrid.MetaGridLoaderThread.loadCell` reads it. Ported in `iso/iso_meta_grid.rs` and proven by oracle `lotheaders` (B and Z lines). The "first look" below is kept as the history of the guess.
It starts `57, 9, 1, 0, 2, 3, 6, 9, 5, 7, 8, 1, 4, 11, 10, 11, 14, 252, 253, 254, 255, 12, 257, 256, ...` as i32: a count (57?) followed by id-like numbers, some 252..257.
No strings seen in the first 200 bytes. Not building data as far as can be told; meaning UNKNOWN. Do not build on it.

## Horizon's Claude files, translated for Zomboid (complete list of what Horizon ships for Claude)
Horizon has exactly three: `CLAUDE.md`, `AGENTS.md` (identical text) and `.claude/skills/vanilla-parity/SKILL.md`.
Here: `CLAUDE.md` + `AGENTS.md` (rules, crate map, "write tests with signal", "build and test fast", attribution) and `.claude/skills/zomboid-parity` (the vanilla-parity workflow with the compatibility ledger instead of port_ledger.py);
plus `.claude/skills/zomboid-oracle` (driving the real game). Their `tools/pr_ready.py` became `tools/check.sh` (fmt, clippy -D warnings, tests, Lua parity vs the real client log): ALL CHECKS PASSED on this tree.
Not translated because they do not apply: issue claiming, release labels/batches, launcher-home env isolation (our isolation = `-cachedir=profile`).

## Client launcher
`play.cmd` (PowerShell: `.\play.cmd`): builds release and opens the window over the player's own install; `.\play.cmd 41_39` another cell, `.\play.cmd shot a.png` headless screenshot into screenshots\.
Verified: the window opens and responds, the 3x3... cell 32_45 loads in ~2.1 s, 40 PLACEHOLDER zombies at 30 Hz, no wgpu validation errors on stderr (12 s run, killed by PID).
Not a game launcher yet: it does not start or manage the real Project Zomboid, and there is no menu, save or settings UI in the Rust client.
Second oracle run (2026-11-08): the real game process exited by itself during the time-of-day capture attempt (GameThread exited in profile/stdout2.txt) — cause not investigated; no daytime sample was captured.
Oracle reproducibility: two separate real-game sessions of the same save give identical frames (mean|luma diff| 0.22/255, game_clean.png vs game_s2_a.png).

## World clock event signals (2026-11-11)
`SaveNightsProbe` changed the i32 at offset 12 of a copied version-249 `map_t.bin`; the original `GameTime.load` returned nights-survived values 0, 1, 3 and 100, recorded twice identically in `tests/golden/save_nights.txt`. The Rust time-prefix reader now includes this field.

`ClockEventProbe` initializes the original Lua event manager and an isolated `ErosionMain`, registers Lua callbacks and calls completed `GameTime.update(false)` steps with prior minute/ten-minute markers explicitly synchronized. Two runs matched `tests/golden/clock_events.txt`. Ten selected cases cover no boundary, minute, ten minutes, hour, midnight and 07:00, with zero and three nights; they capture event order and nights. Rust's `World::step` produces the same selected per-tick signals (`EveryDays`, `EveryHours`, `EveryTenMinutes`, `EveryOneMinute`), using the saved nights and the original's f32 world-age arithmetic. The 07:00 cases also increment nights. `ClockSavedEventsProbe` loads the isolated save's copied time and sandbox files, forces normal 30 Hz parameters and synchronized markers, and produced the same 150-step trace twice: `EveryOneMinute` at tick 61 and final `bits=413724ea nights=0`. Both an automated World test and `zomboid-client .. --save /tmp/pz-save-time-copy --headless-ticks 150 --trace-clock-events` match this trace.

The client now dispatches these signals to explicitly loaded Lua handlers on each World step; erosion, weather and radio are not connected. Startup markers were synchronized in the reference probes, so initialization behavior is not established. Fast-forward, large time jumps, actual live frame timing, multiplayer, complete saved state and full event payload/side effects remain unverified.

## Saved clock in World (2026-11-11)
For saves where both the supported `map_t.bin` time and `map_sand.bin` day length are readable, the ordinary client now initializes a `GameClock` in `World`; each 30 Hz world step advances time and updates the zero-based calendar at midnight. `ClockFixed30Probe` runs the original with normal multiplier 1, explicitly forced `fpsMultiplier=2`, 30 FPS setting and initialized event markers; three 100-step traces match `tests/golden/clock_fixed30.txt`, and the Rust test exercises the actual `World::step` path at steps 1, 30 and 100. `ClockBoundaryProbe` checks seven original midnight cases, including leap and century years; `ClockPauseProbe` checks one paused empty-server case. Two runs of each probe produced identical fixtures. The pause test covers the clock helper only: no client pause control is wired.

`ClockSavedTraceProbe` loads copies of the isolated save's time and sandbox files in the original, forces normal speed and `fpsMultiplier=2`, initializes event markers and executes 100 updates away from a ten-minute/date boundary. Two original runs produced `tests/golden/clock_saved_trace.txt`. The ordinary port entrypoint `zomboid-client .. --save /tmp/pz-save-time-copy --headless-ticks 100` loaded the real map and reported exactly `bits=413706a4 year=1993 month_index=6 day_index=8`, matching the original for that controlled case. The CLI trace uses the real World path; the 40 zombies and movement remain placeholders. Forcing `fpsMultiplier=2` assumes a normal fixed 30 Hz step and has not been validated against a live original player's frame timing. Sleep, pause/fast-forward UI, game Lua APIs, automatic script loading, weather/radio handling of time events, lighting, save writes and multiplayer are not implemented, so this is partial clock-state progression, not full time-system parity. Missing or invalid save fields leave the clock unavailable; new-game clock initialization remains unimplemented.

## Sandbox day length and numeric clock step (2026-11-11)
`SandboxDayLengthProbe` runs the installed original `SandboxOptions.load` on a copy of the isolated `map_sand.bin` (SHA-256 `bb4d3171a74b2a7e1d7407c2fd802aa4b98e6889fec40e42c8bba7fc33fa6213`) and captures all 27 option-to-minute mappings plus nine single-value patches; two runs produced `tests/golden/sandbox_day_length.txt` identically. The real save loads as world version 249, sandbox version 6, option 4 = 90 minutes. The Rust parser reads the named option from this version's key/value prefix and checks the mappings against the original; an explicitly run ignored real-content test also found option 4 / 90 minutes. Remaining options and trailing bytes are skipped, not interpreted. Unsupported versions or values are rejected rather than claimed compatible. Both the client `--save` and `zomboid-ctl save-time` report this setting; the client also uses it for the restricted World clock described above.

`ClockStepProbe` initializes the original Java/Lua environment with a scratch cache, sets the original's previous-minute and ten-minute markers to the current value to avoid firing unrelated uninitialized systems, and executes 100 completed `GameTime.update(false)` calls in each of 12 normal-mode scenarios (three day lengths, four multipliers, 30 FPS setting, no ten-minute or date boundary). Two captures were identical in `tests/golden/clock_step.txt`; Rust's isolated `measured_clock_step` agrees bit-for-bit at steps 1, 30 and 100 using the effective multiplier reported by the original. This primitive does not calculate the effective multiplier or process pause, calendar rollover, events, weather or lighting and on its own does not model those systems; the restricted World integration and its limitations are described above. These traces are not a comparison of the full game loop.

## SQLite WAL save reads (2026-11-11)
The client previously copied only `players.db` before opening it. That omitted committed transactions still stored in `players.db-wal`, so a live save could load stale player coordinates. `saved_player_includes_committed_wal_without_changing_database` creates a synthetic database, checkpoints the initial position, commits a new position to WAL with the writer kept open, and exercises the actual client loader: the old main-file-only copy reads `(1,2,0)`, while the read-only SQLite connection reads the committed `(42.5,67.25,1)`. The main database bytes and writer-visible row were unchanged by the read. The position query uses a read-only SQLite connection. The desktop reads the appearance and session inventory separately, so concurrent writes can lead to different snapshots. SQLite can use or create transient `-shm` and `-wal` sidecars, and opening/locking can fail for a live or inaccessible save; no claim is made about a consistent snapshot across `players.db`, `map_t.bin` and world chunks. This is an SQLite integration check, not a comparison against player movement in the original game.

## Saved player appearance (2026-12-12, Windows)

`sh tools/oracle.sh saveplayer` printed `OK   saveplayer: 31 lines identical`.
The byte comparison covers the descriptor, seeded personality rolls, XP boosts, human visual,
resolved skin, worn slot order and item IDs, clothing visuals and recursive inventory summary.
The headless SavePlayerProbe calls the installed 42.21.0 IsoPlayer.load on a private copy of
Sandbox/2026-11-28_18-31-51, localPlayers id 1, WorldVersion 249. Both sides use the save's
WorldDictionary.bin and the installed Human body locations. The probe drains clothing XML tasks
without starting a game window. Eleanor Branson has FemaleBody01, LongBraids02 (954040), six
worn visuals and eight root inventory items, including an empty key ring. The six slots in order
are belt, tanktop, tshirt, socks, shoes and longdress. The dress is Base.Dress_long_Straps (96a7a0).

The Rust window opened a copy at (8036.5215, 11561.7314, 0), save time 09:02. The local capture
`screenshots/player-eleanor.png` shows the saved outfit and hair at 1280x720 after zooming in.
The desktop and `--real-player` shots share the new-game body, clothing and hair renderer.

PLACEHOLDER — the descriptor uses java.util.Random seed 1 for the constructor and load rolls.
UNKNOWN — the original session RNG state, other versions and saves, mod assets, damaged garments,
hat and mask combinations, subsequent outfit changes, full live inventory behavior and pixel parity.
The read-only session inventory still admits supported groups through the existing E67 importer.
Death handling, burning characters and full world restoration remain outside this case.

## Saved-player render wiring (2026-11-11)
The client `--save` now initializes the camera and rendered level from the saved position in both window and `--shot` modes; `--shot` uses the saved player by default. Explicit `--player` still overrides it, with optional `--player-z`. The scene preserves its actual minimum level when rebuilding ranges after `--lit-room` filtering. The installed isolated Rosewood save has `(8306.65625, 11692.8720703125, 0)`; `--save profile/Saves/Sandbox/2026-11-07_22-34-13 --shot screenshots/port_save_auto_2026-11-11.png --lit-room` produced a PNG byte-identical to `32_45 --shot <out> -216717.8125 639928.875 0.5 1280 720 --player 8306.65625 11692.8720703125 --level 2 --lit-room` (SHA-256 `36b67dc7b91f5b5d58ae58c8585d406352dcc9e3fbc103600d6ac414cca056d4`). A scratch copy of the same DB with only the z column set to 1 produced `screenshots/port_save_z1_auto_2026-11-11.png`, byte-identical to explicit `--player-z 1 --level 3` and camera `-216717.8125 639736.875` (SHA-256 `849149ee259aee4a046846bf22001d5f677598c342569dae56f3765af08fbcb6`). These comparisons test port wiring, not an original screenshot or authentic upstairs save; this early capture used a red marker and experimental lighting. See the saved player appearance measurement above for the later desktop path.

## Saves (first slice): the saved character position
`zomboid-content::save::load_player` reads `localPlayers` of a save's `players.db` (SQLite, read-only; rusqlite bundled): id, name, x, y, z, isDead.
`zomboid-client --save <save folder|players.db>` (or `.\play.cmd save`) reads the row through a read-only SQLite connection, picks the map cell from the position and puts the character there
(printed: `save: Тейлор Столлворт at (8303.5, 11689.5) z0`). Test (independent oracle): the saved square lies in a `livingroom` of the cell header at the saved z — matches the real screenshot.
This first position check covered only the first local player on the ground floor. The later measurements cover individual save subsystems separately.

## Save time/date prefix (2026-11-11)
The installed 42.21.0 jar is SHA-256 `e1a69eb743ede60b213a0fe7f8b83d4fcab773036d256cc4543a336f3b058a33` (REA archive identification). `SaveTimeProbe` invokes the original `GameTime.load(DataInputStream)` on a copy of the isolated profile's `map_t.bin` (SHA-256 `d3f557bf76844c1fd304f9718c8471010d7eded05d88809aa00808c81646db1d`) and on individually patched copies; it consumed the whole file and the selected outputs were repeated identically in `tests/golden/save_time_probe.txt`. In version 249, tested changes identify the current f32 time at offset 24 and day/month/year integers at 28/32/36; raw day and month are zero-based as used by the game's Lua. The sampled file yields 11:25, year 1993, month index 6, day index 8. Prior notes treated a different time as an unverified guess; the original loader now establishes these fields for this copied file. It does not establish the time of the older screenshots or explain their lighting.

`zomboid-content::save::parse_game_time_prefix` reads only these fields and rejects other versions, short/invalid headers and times outside [0,24). Its tests compare all 11 original probe cases, including original f32 minute truncation (6.1 becomes 06:05). `zomboid-ctl save-time <save-dir|map_t.bin>` inspects a file; the client reports the value when `--save` points to a folder with `map_t.bin`. On the copied save, the normal client `--save /tmp/pz-save-time-copy --shot <out> --lit-room` reported 11:25 and produced a PNG byte-identical to `screenshots/port_save_auto_2026-11-11.png`; this confirms the value is reported without changing the image, not original visual parity. Time now advances in the limited World clock described above; it is not applied to weather or lighting, and the remaining file fields, other versions, and consistent snapshots of actively written saves are unverified.

## Visibility mask parameter sweep (same single night sample; whole-frame mean|luma diff| vs screenshots/game_clean2.png)
Which room-less squares to keep next to the player's room: 8-neighbours 18.14; 4-neighbours 17.34 (CHOSEN); room + east/south neighbours 16.27; room squares only 16.18.
"Room squares only" scores best but drops the exterior walls that the real game still draws (right side, dark-red wall with window; checked visually, screenshots/exp_room_only.png),
so the luma metric alone is misleading here: it does not see missing walls. 4-neighbours is the compromise. Overfitting risk: one frame, one position, one room.

## Second oracle sample (2026-11-08): the character moved, with a held-out check
Real game, same save, pressed S (1.5 s, unpaused then paused), then Esc > "Выйти" so the game wrote players.db: new position (8305.825, 11691.658) z0 (screenshots/game_s3_moved_S.png).
1. Camera model validated at a second position WITHOUT refitting: with camera centre = feet - 56 px, the room corner and posters land on the same pixels as in the real frame (visual check, screenshots/port_s3.png).
   (The imgdiff best-shift search was misleading on this frame — the room is repetitive; the position was taken from the save, not from the search.)
2. Found the "wall cutaway" rule: the real game does not draw walls on the camera-facing sides (south/east) of the player's room. Rule in Scene::retain_room: keep a room-less square only when the player's room is on its +x or +y side.
   Whole-frame mean|luma diff| (0..255): frame 1 17.34 -> 16.27, frame 2 (held out, not used to choose the rule) 28.12 -> 27.09.
3. What still differs: lighting (the road light cone and the dark vignette), grass strips, the room's far-side outside details. Frame 2 residual 27.1 is dominated by lighting.
Still one scene and one room; the time represented in those older screenshots remains unverified. The time/date fields of a later copied save have since been measured as described above.

## Night ambient (`--lit-room` => x0.8) — measured, partial

Command: `node tools/ratio_map.mjs game.png port.png 80` prints game/port luma per 80 px cell where the port draws. Inside the player's room the ratio is 0.72-0.99 on both oracle frames (median about 0.8); toward the lower-left it drops to 0 (the real game keeps those squares black: a visibility rule not modelled) and outside the door it exceeds 1 (the light patch, not modelled).
Sweep of the flat multiplier (`--ambient k`, whole-frame mean|luma diff| of 255): k=1.0 16.27 / 27.09, k=0.9 15.54 / 26.41, k=0.8 15.16 / 26.09, k=0.7 15.20 / 26.31 (frame 1 / frame 2). `--lit-room` now implies 0.8.
Honest limits: ~1 point of 255 gained; the factor was picked from frame 1's median and the frame 2 sweep agrees, so frame 2 is no longer fully held out for lighting. Still UNKNOWN: how the real game computes per-square light (lamp, door cone, vision cone), time of day, daytime ambient. Reproduce frame 2: camera centre = iso(8305.8252, 11691.6582) - (0, 56), `--player 8305.8252 11691.6582`.

## The 82 unresolved tile names — checked, cause still UNKNOWN
CORRECTED 2026-12-08: the cause was the measure itself (name vs pack textures). The game resolves map tile names in `IsoSpriteManager.namedMap`; 76 of these 82 are sprites there (the game places them), 6 (`furniture_seating_indoor_03FIX_48/68`, `lighting_outdoor_01_off_17/18/34/41`) are missing in the original too. Oracle `tilenames`. What texture the game draws for a sprite with no pack texture is still UNKNOWN (rendering, not file reading).

`zomboid-ctl resolve ..` lists them: `vegetation_trees_01_*` (13), `vegetation_groundcover_01_*` (about 28), `lighting_outdoor_01_off_*`, `rooftop_furniture_56/57`, `street_decoration_01_17`.
Raw check (`grep -a` over every `media/texturepacks/*.pack`): `rooftop_furniture_55` occurs in Tiles2x.pack, `rooftop_furniture_56` and `_57` occur in no pack, so those names are really absent (not a reader bug). `vegetation_trees_01_0` occurs in no pack and only as a comment in `media/newtiledefinitions.tiles.txt`; the jumbo tree packs name their pages `JumboTrees2x<N>`. A name that `resolve` does resolve, `vegetation_groundcover_01_9`, also gives no raw grep hit, so raw grep is not a reliable test for names stored in another form; do not read this as proof for groundcover.
Hypothesis (unverified): trees and some groundcover are drawn by the real game through other sprite names (jumbo trees). Needs an oracle frame with a tree on screen.

## IsoZombie constants (class-file facts) — measured from the jar, behaviour UNKNOWN

`node tools/classdump.mjs ../projectzomboid.jar zombie/characters/IsoZombie [filter]` parses the class's constant pool and lists fields (with ConstantValue) and method names; no decompiler needed and no code copied.
Read: vision radius 10 (min) to 20 (max) tiles with penalties fog 7, rain 2.5, darkness 5; unseen hearing offset 2 / 5 (heavy rain) / 10; lunge time 180; eat body distance 1, time 3600; crawler damage range 1.5; speed types sprinter/fast shambler/shambler/random; hearing types pinpoint/normal/poor.
Now in `sim::iso_zombie_constants` (not used by the simulation). The sim's `chase within 12 tiles, speed 1.2` stays PLACEHOLDER: the real combination of these values and the movement speeds (which live in animation data, not in these constants) are unmeasured. Next measurement would be bytecode of `IsoZombie.updateInternal` or an oracle capture of a zombie crossing known tiles.

### `classdump --code` : what the zombie walk/lunge methods touch (bytecode order, NOT decompiled)

`node tools/classdump.mjs ../projectzomboid.jar zombie/characters/IsoZombie x --code getZombieWalkTowardSpeed` lists constants, field accesses and calls in order; branches and stack are not interpreted.
`getZombieWalkTowardSpeed(float,float,Vector2)` loads 1.3 twice, `getSpeedMod()`, 0.006 then `Vector2.setLength`, reads `SandboxOptions.lore.speed`, `inactive`, `speedType`, loads 0.08, calls `setLength` again, writes `running`, and ends with `getLength()`/`setLength`. `getZombieLungeSpeed()` reads the same sandbox speed and `speedType` and writes `running` (no float constants).
Facts: the numbers 0.006 and 0.08 are the only per-tick vector lengths the method uses. UNKNOWN: which one applies to which speed type, how 1.3 and `getSpeedMod()` enter, and the tick-to-tile scale. The sim keeps its PLACEHOLDER speed until this is read with branch structure or measured on a real zombie.

### `getZombieWalkTowardSpeed` read by hand from the bytecode (`--hex`, `--cp`) — medium confidence

Branch offsets resolved by hand against the JVMS opcode table (109 bytes, pc 0..108). With `a1` = float arg 1, `a2` = float arg 2, `v` = the Vector2 arg:
```
f  = clamp(a2 / 24.0, 1.0, 1.3)
v.setLength((a1 * this.getSpeedMod() + 0.006) * f)
if ((SandboxOptions.lore.speed.getValue() == 1 && !this.inactive) || this.speedType == 1) {   // sprinter
    v.setLength(0.08); this.running = true;
}
if (v.getLength() > a2) v.setLength(a2)
```
Resolved: constants 24, 1.0, 1.3, 0.006, 0.08 and the branch conditions (pc 62 `if_icmpne`, pc 69 `ifeq`, pc 77 `if_icmpne`). UNKNOWN: what `a1` and `a2` are at the call sites, what `getSpeedMod()` returns, the length-per-tick to tiles-per-second scale, and whether `inactive` means what its name suggests. Not applied to the sim: without those the numbers cannot be turned into a speed in tiles/s, so `sim.rs` keeps its PLACEHOLDER.

### CORRECTION: `getZombieWalkTowardSpeed` is probably dead code

`node tools/jargrep.mjs ../projectzomboid.jar getZombieWalkTowardSpeed` finds the name only in `zombie/characters/IsoZombie` itself, and no method of IsoZombie calls it. No class in the jar references it (a Lua call would need a binding, none found by name). So the formula read above is most likely unused in 42.21.0 and must NOT be taken as the zombie movement speed. By contrast `getZombieLungeSpeed` is referenced by `zombie/ai/states/LungeState`. Real walking speed is probably driven by the animation/walk type (`walkType`, `speedType`); that path is not read yet.
Tools: `tools/jargrep.mjs <jar> <string>` lists classes whose constant pool contains the string.

## Zombie walk animation sets (media/AnimSets/zombie/walktoward) — measured file facts

Plain-text per-variant animation name and `m_SpeedScale` (blank = not set in the file). The distance moved per animation cycle (root motion) is stored in the model animation files, NOT read yet, so tiles/second stays UNKNOWN.

| variant | m_AnimName | m_SpeedScale |
|---|---|---|
| defaultWalktoward |  | 0.80 |
| inTrees | Zombie_WalkTrees | 0.80 |
| slow |  | 0.80 |
| sprint1 | Zombie_Sprint |  |
| sprint2 | Zombie_Sprint02 |  |
| sprint3 | Zombie_Sprint03 |  |
| sprint4 | Zombie_Sprint05 |  |
| sprint5 | Zombie_Sprint |  |
| sprintToward |  | 0.80 |
| sprintWalk1 | Zombie_Walk | 0.92 |
| sprintWalk2 | Zombie_Walk2 | 1.04 |
| sprintWalk3 | Zombie_Walk3 |  |
| sprintWalk4 | Zombie_Walk4 | 0.60 |
| sprintWalk5 | Zombie_Walk3 | 0.92 |
| walktoward1 | Zombie_Walk | 0.92 |
| walktoward2 | Zombie_Walk2 | 1.04 |
| walktoward3 | Zombie_Walk3 |  |
| walktoward4 | Zombie_Walk4 | 0.60 |
| walktoward5 | Zombie_Walk3 | 0.92 |
| zombieWalkSlow1 | Zombie_Walk5 |  |
| zombieWalkSlow2 | Zombie_Walk2 | 0.64 |
| zombieWalkSlow3 | Zombie_Walk5 | 0.72 |

## FMOD banks (audio) — first look, nothing decoded

`media/sound/banks/Desktop/`: ZomboidSound.bank (647 MB), ZomboidMusic.bank (667 MB), ZomboidSoundMP.bank (40 MB), radio.bank (9 MB), ZomboidSound.strings.bank (171 KB).
The strings bank is a RIFF container, form type `FEV `, with two chunks: `FMT ` (8 bytes) and one `LIST` (171192 bytes) that holds typed sub-lists (`PROJBNKI`, `IBSSLIST`, `GBSSLIST`, `EVTSLIST`, `VCASLIST`, `PRMSLIST`, ...). Path-like names such as `/Zombie`, `/ZombieClaw`, `/Reverb`, `/Locks` are present. A naive search for `event:/` finds nothing, so the event names are stored per sub-list, not as one string. No event table or audio stream is decoded; the audio area stays 0%.

## Third oracle frame (new game run, 1710x1074 client area, night, paused) — a failure, recorded

Run: real game 42.21.0 in `profile/`, Continue, closed the guide/info/inventory/loot windows (click points at this window size: Continue (260,516), start (855,500), guide Close (1422,851), info X (308,108), inventory X (293,8), loot X (863,8)). Frame: `screenshots/game_run2_clean.png`. The character stands near the south door of the spawn room; a tree and a lit road are visible outside.
Port frame with the same saved position, camera centre iso(8305.8252, 11691.6582) - (0, 56), zoom 1.0, 1710x1074, `--lit-room`: `screenshots/port_run2.png`. Whole-frame mean|luma diff| = 27.69 of 255.
What matches: the room geometry, posters, windows, furniture and the character marker land on the same pixels as in the game (camera model holds at a third frame size).
What does NOT match, measured by eye on the two frames: (1) the port draws the opaque south-west wall with the door and a full floor row there, the game shows that side cut away/black (the `retain_room` rule was fitted on frames 1 and 2 and does not carry over to this position); (2) the port has no outside squares, so the tree, grass and the lit road (visible in the game through the door) are missing; (3) lighting falloff as before.
Consequence: the visibility rule is NOT validated beyond two positions. UNKNOWN: whether the real rule depends on the player's distance to the wall, line of sight, or the room's facing. Next measurement: capture two more positions in the same room to separate those hypotheses.

## Run 3 (new real-game launch): determinism confirmed, second visibility failure

- Determinism: the start frame of run 2 (`game_run2_clean.png`) vs run 3 (`game_run3_p0.png`), same window size: mean|luma diff| 0.57 of 255 (imgdiff). The oracle is reproducible across launches.
- Position 1: from the start, click play, hold S 900 ms, click pause: `game_run3_p1.png`. Position read from players.db after Esc -> exit: (8306.65625, 11692.8720703125), z 0 (start was 8305.8252, 11691.6582). Port frame with `--lit-room` at that position and camera centre iso(pos) - (0, 56): `port_run3_p1.png`, diff 28.01 of 255.
- Camera model holds again (posters, windows, furniture on the same pixels). The visibility rule does not: in the real frame the south-west wall (the one with the door) is cut away and a SECOND room (a fridge, left) is visible beyond it; the port keeps only the player's room and draws the full wall. So "only the player's room is visible" is wrong in general; the real rule also reveals neighbouring squares through cut walls. UNKNOWN: its exact definition (distance, line of sight, room adjacency).
- Tool facts at 1710x1074: after the intro the main menu is interactive about 55 s after launch; clicks sent earlier are ignored. Esc menu: Back (229,516), Settings (251,574), Exit (229,632), Exit to desktop (312,690). The game process may exit on its own while the session is idle (observed).

## The real cutaway code (class-file facts) and a hypothesis that failed

Read with `tools/jargrep.mjs` and `tools/classdump.mjs --code` (names, constants, call order; branches not interpreted):
- `zombie.iso.IsoCell.SetCutawayRoomsForPlayer()` builds `tempPlayerCutawayRoomIds` (sorted list of room ids): the player's room id (or the roof-room id of its building), the `playerWindowPeekingRoomId`, and for the four squares at (x+-1.5, y+-1.5) around the player: if `getCanSee(player)` and the room id is not already in the list and `dot((sq.x+0.5-px, sq.y+0.5-py), player.getForwardDirection()) > 0` (the comparison constant is `fconst_0`, so > 0 or >= 0 is not resolved), the room id is added.
- `IsoCell.IsCutawaySquare`, `FBORenderCutaways.IsCutawaySquare/isCutawayDueToPeeking/checkOccludedRooms/shouldRenderBuildingSquare/CanBuildingSquareOccludePlayer` use that list, `CutawayWall.occludedRoomIds`, N/W/E/S adjacent squares and `BuildingDef` bounds; the real rule is a function of the facing direction and line of sight, not of the player's room alone.
- Rooms at the third/fourth position (from `zomboid-ctl rooms .. 32_45 lx ly`): the spawn `livingroom` has rects (109,168,6,4) and (113,172,2,4) (cell-local); the `kitchen` is (109,172,4,3); a `bedroom` is (109,175,4,4). Position 1 is cell-local (114.66, 172.87).
Test of the simplest reading (`zomboid-client --lit-room --probe-rooms`: add the rooms at the four +-1.5 probe squares, WITHOUT the can-see and facing tests the port lacks): position 0 got worse (27.17 -> 29.49 of 255), position 1 unchanged (28.01) because the probe squares at x 113 / 116 hit only the livingroom, not the kitchen (x 109..112). So this reading does not explain the fridge/kitchen visible in the real frame at position 1; the flag stays off by default. Not understood yet: which mechanism reveals the kitchen (cut wall plus line of sight through the opening, or `occludedRoomIds`). Needs the facing direction (players.db `data` blob, 4363 bytes, undecoded) and a fuller reading of `checkOccludedRooms`.

## players.db `data` blob: position and a probable facing field — partly decoded

First bytes (big-endian): `01 01`, 8 zero bytes, then float x at offset 10, float y at 14 (both match the `x`/`y` columns exactly: 8306.65625 / 11692.8720703125), float z at 18 (0.0), then `00 00 00 05` at 22..25. `05` read as `IsoDirections` is SE (N=0, NW=1, W=2, SW=3, S=4, SE=5, E=6, NE=7), which agrees with the walk that produced this save (+0.83, +1.21 in x/y, i.e. south-east). UNVERIFIED guess: one frame only; a second save with a different facing is needed to confirm that offset 25 is the facing.
Consequence for the visibility rule: the +-1.5 probe squares do not reveal the kitchen at position 1 even with facing SE (they land in the livingroom, see the previous section), so the facing field does not explain the real frame. Remaining hypothesis (NOT tested): the real game draws every square the player has line of sight to (a vision cone, blocked by walls/closed doors, widened by windows and open doors) and cuts away only walls that hide the player; the port's "player's room only" mask is a special case of that. Testing it needs a line-of-sight pass over the wall/door data (`Scene::collision` has wall edges) and 4+ real frames at known positions.

## Line-of-sight experiment (`zomboid-client --lit-room --los <radius>`) — mixed, opt-in only

`Collision::los` walks the segment from the player to a square centre in 1/8-square steps and refuses to cross a blocked square or a wall edge (doors and windows see-through, like `can_step`). `--los R` keeps instances on squares within R tiles that have line of sight, on top of the room mask.
Whole-frame mean|luma diff| of 255 (position 0 and 1 from run 3, 1710x1074; frame 1 from run 1, 1920x1050):

| radius | position 0 | position 1 | frame 1 |
|---|---|---|---|
| off | 27.17 | 28.01 | 15.16 |
| 3 | 26.09 | 27.80 | 15.20 |
| 5 | 24.35 | 29.26 | 14.79 |
| 7 | 22.64 | 30.72 | 14.71 |
| 10 | 18.97 | 31.39 | 12.19 |

It helps two frames (the real game does reveal squares beyond the room) and hurts position 1: at radius 10 the port also draws the bathroom/bedroom to the west, the opaque south exterior wall and a lot of grass, none of which the real frame shows (checked by eye in `tests/out/l1_10.png`). So line of sight alone is not the rule: missing pieces are the cutaway of camera-facing walls, a vision cone/light limit (night: only lit squares are drawn) and probably the facing direction. The flag stays OFF by default; do not quote 12.19 as a result, the three-frame mean (23.45 -> 20.85 at radius 10) hides a regression.

## Native lighting (Lighting64.dll): Ghidra headless works

- MEASURED: a complete Ghidra 12.1.3 exists in `E:\xplane10-web\toolchain\ghidra_12.1.3_PUBLIC`; its `analyzeHeadless` imported and analysed the DLL in 40 s (2158 functions, 53 of them JNI exports).
- MEASURED (export names, the DLL's interface): `addLight addRoomLight addTempLight setLightColor setLightActive removeLight updateTorch getSquareLighting getVertLight getLightInfo getDarkMulti getTargetDarkMulti getCanSee getCouldSee getSeen getVisibleRooms squareSet squareSetLightTransmission squareAddWindow squareAddDoor squareAddCurtain stateBeginUpdate stateEndUpdate stateEndFrame DoLightingUpdateNew playerSet scroll* teleport chunk*`. Largest: `stateEndUpdate` (3737 bytes, 0x180016370) and `getSquareLighting` (1668 bytes, 0x1800140d0).
- Takeaway: the DLL also owns can-see/could-see/seen and the visible-room list, so the visibility rule that fails on position 1 is probably computed here, not only in Java.
- UNKNOWN: falloff, colour and room-light maths. Nothing is decompiled yet; next targets are `stateEndUpdate` and `getSquareLighting`.

Earlier note, kept for history (the REA route):

- MEASURED: `zombie.iso.LightingJNI` loads `System.loadLibrary("Lighting")`; `Lighting64.dll` (x86_64 PE, sha256 1866188d8e253de521ba208f06f1db9b9019f333162ff3c31dd83506fafee773) sits in the game root.
- BLOCKED: REA `open_binary` succeeds, but every analysis call fails with `provider_unavailable`: Ghidra is configured at `E:\tools\ghidra_12.1.4_PUBLIC` and that folder has no `application.properties`/`analyzeHeadless.bat` (the install is missing or incomplete). Hopper, IDA and Kuna are not usable on this host.
- UNKNOWN: the light falloff, colour and room-light model. Nothing was read from the DLL.
- To unblock: install a full Ghidra release and point `GHIDRA_INSTALL_DIR` at it.

### getSquareLighting decompiled (Ghidra headless, read by hand)

- MEASURED: `getSquareLighting(playerIndex<4, x, y, z<64, int[] out)` only marshals precomputed per-square data into an int array of at least 43 entries (else `IllegalArgumentException: output array is too small`). It does no lighting maths. Per square it copies: a 3-bit flag word (bits 0-2 of one byte), 3 colour bytes, two floats scaled by a double constant, nine more 32-bit words, then a light list capped at 5 entries (7 floats each: id, position, colour packed as RGB bytes divided by a float constant 255-style, strength). When more than 5 lights reach a square, the weakest (by strength/radius ratio, via `FUN_180001f90`) is replaced.
- Consequence: the falloff and colour maths live in the update pass (`stateEndUpdate`, 0x180016370, 3737 bytes) and its helpers, not here. The constants `DAT_1800784ac/b0` and `_DAT_180078758` are not read yet. UNKNOWN: everything numeric.
- Local scripts: Ghidra headless scripts live outside the repo (scratchpad); they use the game's DLL and are not committed.

### stateEndUpdate decompiled (read by hand, not the maths)

- MEASURED: `stateEndUpdate` (0x180016370) swaps double-buffered state and drains the add/remove light queues (list/deque helpers `FUN_1800127f0`, `FUN_18000efa0`, `FUN_18000f230`, ...). It contains no falloff or colour formula.
- UNKNOWN: where the per-square light maths runs. Likely a worker thread started from `DoLightingUpdateNew` (0x180012aa0) or a thread entry in the DLL; not located yet. Next: follow `CreateThread`/thread-entry xrefs and read the float constants there.

### Per-light contribution in Lighting64.dll (FUN_180009600, read by hand)

Found by ranking all 2158 functions by float-instruction count and decompiling the ones with `sqrtss`. `DoLightingUpdateNew` (0x180012aa0) calls `FUN_180009c30` once per active player (4 slots), which scrolls the per-player grid and runs the propagation; `FUN_180009600` (0x180009600) turns one light plus one square into an RGB value. Stated as observations; the port will re-implement it, not copy it.

- MEASURED constants (read from the DLL's data section): 0.5 (tile centre offset), 1.0, 255.0, -1.0, 0.8, 1.15, 30.0, 1000.0.
- Light record fields as used (offsets): +0x04/+0x08 x/y, +0x10/+0x14/+0x18 colour r/g/b as floats, +0x1c/+0x20 facing vector, +0x24 radius, +0x28 intensity, +0x2c cone flag (char), +0x30 cone value, +0x34 cone kind (int). A global int (`DAT_18008f008`, initial value 1 in the file) multiplies the radius.
- Rule for a square (x, y) that has propagated path distance `d`: the light applies when `d < radius*G` and the straight-line distance from the square centre (x+0.5, y+0.5) to the light is under `radius*G`, the square is on the light's floor, and (cone lights only) the facing dot product passes the cone test; non-cone lights additionally need `dot < 0.8` or an equal-to-minus-one case (the exact meaning of that test is UNKNOWN).
- Falloff: `t = clamp(d / (radius*G), 0, 1)`; `att = (1 - t*t) * 1.15`; channel = `(int)(att * intensity * colour_c * 255 * coneFactor)` with `coneFactor = 1` for non-cone lights and `min(1, 2*(−dot − cone))` for cone lights. Integer result per channel, not clamped here.
- UNKNOWN: how channels from several lights are combined (the lookup keeps at most 5 lights per square), what feeds the night ambient (`getDarkMulti`), how light passes windows and doors (`squareAddWindow`, `squareSetLightTransmission`), and which lights exist in the oracle frames. No port code and no oracle diff yet, so the falloff above is NOT claimed to match.

### How lights combine on a square (FUN_180007a70, read by hand)

- MEASURED: for each (light, square) it runs the per-light function above; each channel is clamped to 255 (a byte), then stored per channel as the MAX of what the square already holds (red at +0xc, green +0xd, blue +0xe of the square's light-cache record). Lights are NOT summed here. It skips a light when the square was already visited by this light with a path distance not larger than the new one.
- MEASURED: it then pushes the light's id, position, the three clamped channels divided by 255 and the distance into a per-square light list (`FUN_18000c100`), which is the up-to-5-entry list `getSquareLighting` returns; Java sees both the max colour and that list.
- UNKNOWN: how Java turns the max colour and the list into vertex colours (`getVertLight`), the night ambient (`getDarkMulti`), and which lights exist in the oracle frames.

### Getters: getLightInfo, getVertLight, getDarkMulti (read by hand)

- MEASURED: all three only read precomputed per-square arrays after bounds checks (`playerIndex < 4`, else `IllegalArgumentException: invalid playerIndex`; null state gives `IllegalStateException: state is null`; out-of-grid squares return 0).
- `getLightInfo(player, x, y, z, 0|1|2)`: returns the stored max colour byte for red, green or blue divided by 255. This is the MAX-combined colour from the section above.
- `getVertLight(player, x, y, z, vertex 0..7)`: returns one packed 32-bit colour per square per vertex (8 vertices per square, matching the 8 corner lights Java asks for). Computed elsewhere in the update pass; not read yet.
- `getDarkMulti(player, x, y, z)`: returns a stored 32-bit value per square (the array `getSquareLighting` also exposes, scaled by a double). Where it is written is UNKNOWN.
- Consequence: the remaining numeric work is the writer of the vertex-light and dark-multiplier arrays inside `FUN_180009c30` (0x180009c30, 952 instructions) and the helpers it calls (`FUN_180003970`, `FUN_180004800` are the next float-heavy callees).

### Per-square colour from the light list (FUN_180003970, read by hand)

- MEASURED: for one square it walks the square's light list (the up-to-5-entry list above). For each entry it computes `k = 1 - dist / radiusByte` (a second, linear falloff on top of the (1-t^2) one used while propagating) and takes, per channel, the MAX over entries of `channel_byte * k` (integer truncation), starting from the square's existing colour.
- MEASURED: when a flag bit (`square+0x1d & 4`, probably "outdoors/sees sky") is set, the starting colour is raised to at least the global ambient colour held at `state+0x38` (three bytes). So outdoor squares never go below the ambient colour; indoor squares can go to 0.
- MEASURED: it also averages a float field (`dark`) of the square with those of up to four neighbours that are darker and visible (flag byte bits 0-3 pick the four directions), dividing by the number of terms used; negative global colour floats (`DAT_18008fdf8/fc/fe00`) are clamped to 0.
- UNKNOWN: who writes the ambient colour at `state+0x38` each frame (it must come from Java's time-of-day, via `stateBeginUpdate` or `playerSet`), and the vertex (8-corner) interpolation that follows. No port code and no oracle diff for this step.

### Where the DLL's ambient comes from (LightingJNI.update bytecode + stateEndFrame, read by hand)

- MEASURED (bytecode order of `zombie.iso.LightingJNI.update`): per player it calls `stateBeginUpdate(player, xMin, yMin, gridW, gridH)`, `updatePlayer`, then `stateEndFrame(F rmod, F gmod, F bmod, F ambient, F night, F viewDistance, F viewDistMax, Z cachecleared, F lightSourceUpdate, I skyLightLevel)`. The first five floats are `RenderSettings.PlayerRenderSettings.getRmod/getGmod/getBmod/getAmbient/getNight`; the sixth/seventh are `getViewDistance` and `GameTime.getViewDistMax`; the int is `GameTime.getSkyLightLevel()`.
- MEASURED (Lighting64.dll `stateEndFrame`): it stores these twelve values into the pending "frame" command of the state (type 8: fields rmod, gmod, bmod, ambient, night, view distance and so on) and ORs the cache-cleared flag; the update thread later applies them. So the ambient floor for outdoor squares is driven by `RenderSettings` (time of day and weather), not by anything inside the DLL.
- UNKNOWN: the `RenderSettings` values for the oracle frames (game paused at night). Next: read `RenderSettings.getPlayerSettings` / `updateRenderSettings` constants for the night case, or capture `ambient`/`night` from the real game's log at the oracle moment.

### RenderSettings.PlayerRenderSettings.updateRenderSettings (bytecode constants and fields, read by hand)

- MEASURED (class constants): `RenderSettings.AMBIENT_MIN_SHADER = 0.4`, `AMBIENT_MAX_SHADER = 1.0` (and the same for the legacy path).
- MEASURED (field flow): `night = ClimateManager.getNightStrength()`, `darkness = getDayLightStrength()`, `ambient = getAmbient()`, `viewDistance = getViewDistance()`, `desaturation = getDesaturation()`, `fogMod` is derived from `getFogIntensity()` with a 0.5 factor, `isExterior` comes from `getCurrentSquare().isInARoom()` (inverted), and the blend colour is the climate global light's exterior or interior colour (`ClimateColorInfo.getExterior()/getInterior()`); `blendIntensity` is that colour's alpha.
- MEASURED (constants seen in order, meaning not yet attributed to a variable): 0.07, 0.15, 0.25, 0.15, 0.075 (a table indexed by `SandboxOptions.nightDarkness`, with `ClimateMoon.getMoonFloat()` and `night` in the same expression), 0.925, 0.075, 0.25 (a desaturation floor), 0.2 (ambient with night-vision), 0.65 (lastStand ambient), 0.25 (lastStand darkness/night), 0.7 (a `GameTime.Lerp(.., 0.7, darkness)` that sets `rmod`).
- UNKNOWN: the exact formula that turns these into `rmod/gmod/bmod`, and the climate values at the oracle moment (night, game paused). The 0.8 flat factor used by `--lit-room` was fitted on two frames and is NOT derived from this chain.
- Next: read the climate side (`ClimateManager.getAmbient/getNightStrength` at the paused night time) or capture `rmod/gmod/bmod/ambient` from the real game at the oracle moment.

## Lua event dispatch (2026-11-12)

The installed 42.21.0 `zombie.Lua.Event` was decompiled locally with CFR 0.152 (original sources remain outside the repository). Its dynamic callback iteration, removal handling and protected calls informed the partial event dispatcher. `LuaEventApiProbe` executed six mutation/error scenarios in the original; eight recorded outputs in `tests/golden/lua_event_api.txt` match the Rust-hosted Lua dispatcher. The dispatcher is shared with the standalone Lua harness. The client dispatches each World clock signal immediately after each simulation step, including when multiple steps happen before a frame; a midnight integration test compares callback ordering with the original clock fixture.

`FishingEventProbe` executes the installed `FishingUtils.lua` in the original with an explicit FishSchoolManager test double; two original runs gave identical `tests/golden/fishing_event.txt`. The same file and test double match those four observations in the Rust Lua runtime (the latter additionally supplies a Vector2 test double). This verifies event registration and selected calls, not actual fishing or FishSchoolManager behavior. Only one explicitly supplied `--lua-script` is loaded in the client: game APIs and automatic game script loading remain incomplete. Event name registration, callback validation and Kahlua behavior beyond the selected cases remain unverified. Clock initialization, real-time speed, weather and other systems retain the limitations below.

## Fishing trash abundance (2026-11-12)

`zombie.iso.FishSchoolManager` from the pinned 42.21.0 jar was inspected with CFR 0.152 locally. `FishingTrashProbe` sets the original manager's `trashSeed` by reflection and records `getTrashAbundance` as raw f64 bits; two runs produced identical `tests/golden/fishing_trash.txt`. The Rust implementation matches all 75 selected values (five seeds including -1 and i32 maximum, 15 coordinates including negative and large values). It preserves Java's signed wrapping, remainder, intermediate float rounding and scan order. This fixture tests the calculation, not all possible inputs or the complete fishing system.

The client reads the trash seed from a supported `fishingData.bin` when present in `--save`, or from `--fishing-data <path>`, and exposes only `FishSchoolManager.getInstance():getTrashAbundance(x, y)` to explicitly loaded Lua. The file layout was inspected in the original `load` method; the Rust reader and Lua binding were first tested with a synthetic 12-byte zero-chum file and subsequently against the isolated real save as described below. With this file and the copied world save, a headless 150-tick client run called the Lua method at tick 61 and returned `0.09684729874134064`, the fixture's original result for seed 0 and that selected coordinate. Fish seed generation and daily updates, fish abundance, chum effects, multiplayer, saving, and automatic Lua loading remain incomplete; loading the partial API does not implement a playable fishing loop.

### Fishing save and chum records (2026-11-12)

`FishingSaveProbe` copies the isolated profile save `fishingData.bin` (SHA-256 `64227276bbabbab52f03ef2dd6c44d35fb46a01c82aebbf3e637d8cdc1795170`) into a scratch profile, loads it with the original Java manager and saves it again. Two runs agree on `tests/golden/fishing_saved.txt` and the original round trip is byte-identical for this 12-byte, zero-chum file. The Rust reader retrieves its trash seed and its Lua API matches all six recorded original outputs. A headless client run using a copy of this save automatically loaded the fishing file and returned the same result at (8306, 11692) through a Lua event callback. This exercises the real file, not the complete saved world.

`FishingSaveChumProbe` asks the original to save controlled seeds and two synthetic chum records, clears its state and loads them again. Two runs produced `tests/golden/fishing_chum_save.txt`; Rust parses both seeds and both records, including negative keys and times, from those original-produced bytes. Chum records are read into a data structure but are not applied to gameplay; save writing, ordering, duplicate-key behavior, malformed-file parity and other fishing mechanics remain unverified or unimplemented. No original save file is committed.

### Chum contribution (2026-11-12)

`FishingChumProbe` executes the original `addChum`, `getFishAbundance` and `updateFishingData` in a controlled UTC calendar with fish points excluded by a no-fish zone. Two runs produced `tests/golden/fishing_chum_behavior.txt`. The Rust `ChumState` matches the selected 42 time/distance cases, two overlapping/replaced-chum cases, one noise-suppression case, five coordinate hashes and expiration immediately at and after its end minute. Original updates must run to expire a record; merely querying after the end does not expire it. The component can restore parsed chum records and accepts caller-supplied original calendar minutes.

This is the chum contribution only: it does not provide the whole `getFishAbundance` result, which interleaves fish points and chum and depends on zones, saved fishing state and sound. The client now connects chum creation and expiration to the saved World clock, but does not restore all zone state or calculate complete fish abundance. Random fish, noise creation, multiplayer, persistence writes, and general calendar/timezone behavior remain unverified or unimplemented.

### Chum action and game calendar (2026-11-12)

`FishingCalendarProbe` invokes original `GameTime.getCalender` with an explicitly cleared UTC calendar. The client matches 32 recorded minute values, including day zero, month boundaries, leap and century dates. The Java calendar receives the zero-based game day directly, so day zero normalizes into the previous month. The client uses the host local timezone, as the original does; local DST transitions, ambiguous/nonexistent wall times and historical platform timezone differences remain unverified. Nonexistent local times cause the partial fishing clock to be unavailable rather than inventing an instant. Existing normal-speed World-clock limitations still apply.

The client restores saved chum records, installs `FishSchoolManager.addChum` in its explicitly loaded Lua runtime, and supplies a calendar minute and expiry update with each World step. An integration test calls Lua, advances the World clock and checks the original measured contribution at 60, 300 and 301 minutes; the full live original update order has not been checked. `FishingActionProbe` runs the installed `AddChumToWaterAction.lua` with explicit inventory/network/action-base test doubles and the original Java manager. Two original runs match `tests/golden/fishing_action.txt`; the same real Lua file and doubles run against Rust and match the resulting flags and chum timestamps, including a fractional force converted to Java int. This does not implement real inventory removal or network commands. Full fish abundance, noise, zone changes, save writes, automatic script loading and playable fishing remain incomplete.

### Cellular RNG and daily fishing seed (2026-11-12)

`CellularRngProbe` constructs the original `org.uncommons.maths.random.CellularAutomatonRNG` with five explicit four-byte seeds and records 70 successive bounded `nextInt` outputs, including a bound that exercises Java rejection sampling. Two original runs matched `tests/golden/cellular_rng.txt`; the Rust implementation matches all 70 when it reads the rule table from the installed JAR. The table is extracted from the verified straight-line bytecode initializer, validated as a repeated permutation and never committed; unsupported class layouts fail explicitly. Seeding from the original OS seed generator, all other random methods, concurrency and full-game random call order are unverified.

`FishingDailySeedProbe` loads the original `FishingUtils.lua`, installs a controlled original RNG seeded `12345678` after Lua setup and triggers four `EveryDays` callbacks. Two original runs match `tests/golden/fishing_daily_seed.txt`; Rust runs that same Lua file with a Vector2 test double and matches the four fish seeds. The client supports an opt-in `--rng-seed 12345678` for this controlled path and otherwise reports an error if Lua calls `updateSeed` without an RNG; it does not invent a seed. Other consumers of the original global RNG, sound/zone cache clearing, multiplayer transmission and fish abundance are not integrated, so this is not yet the game's full shared random stream or complete daily fishing behavior.

### Fishing abundance and lure selection (2026-11-12)

`FishingNoFishProbe` loads the installed `FishingZones.lua` in the original and queries the manager's private no-fish test. Two runs produced `tests/golden/fishing_no_fish_zones.txt`: with the 14-entry contiguous original table, the Java loop caches the first 13 and skips the final entry; selected inclusive boundaries were also recorded. Rust follows that measured behavior for this table. Other Lua table shapes, mods and cache resets remain unverified.

`FishingAbundanceProbe` uses that original Lua table, two saved-style fish seeds and a UTC clock. For 23 cases with no eligible natural fish point, the original `getFishAbundance` and Rust Lua API return the same value with chum. The remaining five scenarios contain natural points requiring unported saved fishing zone state; the Rust API explicitly errors for them. Sound noise, dynamic fishing-zone state, multiplayer and a complete abundance calculation remain unimplemented. The saved World clock and real scripts must be loaded for an in-client query.

`FishingLureProbe` runs the installed `Fish.lua` and `FishingZones.lua` with controlled bait configuration, deterministic random functions and test doubles for game-speed APIs. At (8306,11692), seed 1485, trash seed 41859, both original and Rust select trash before chum and fish after 60 minutes of chum, matching `tests/golden/fishing_lure.txt`. An additional ordinary headless client run loaded a copy of the real save and these two original Lua files, added chum, advanced 5,000 World steps and printed the same trash-before/fish-after outcomes when the hourly callback fired. The random functions, bait configuration and game-speed APIs were controlled in both probes. This is one controlled selection path, not a complete fishing, inventory, animation or networking implementation.

### WorldGen simplex generator (2026-11-21)

`WorldGenSimplexProbe` constructs the original `zombie.iso.worldgen.WorldGenSimplexGenerator` for six seeds (1, 42, -1, 2147483647, Long.MIN_VALUE, 0x1234567890ABCDEF) and records the six BiomeNoise fields plus the selector over an 8x8 coordinate grid, and the 3D `zombie.iso.weather.SimplexNoise.noise(double, double, double)` directly over a 16x16x16 grid of negative, fractional, boundary and large values. The Rust side ports the generator literally (field seeds seed+100..seed+700, three nextDouble draws per field, scale 128.0 / selector 16.0) and adds the 3D form to the SimplexNoise port; the 2D climate form is untouched. Rechecked on 2026-11-29: `wgsimplex`, 4864 lines identical. Later work ports biome selection, chunk generation, roads, veins and postprocessing; see the audit below.

### WorldGen source audit (2026-11-29)

Reference: pinned 42.21.0 jar and its decompiled Java, Linux/GOG installation. Audited the principal generation algorithms and their scene integration; this is not exhaustive parity for every method or every input. Fixed the following source divergences:

- `IsoMetaGrid.isValidChunk` (Java 1377–1387): valid procedural cells need no authored lotheader. The desktop loader and streaming window now use metagrid bounds, and the save loader receives the actual lotheader-presence flag. `IsoMetaGrid.CreateStep1` uses the bounds restored from `map_worldgen.bin`, not hardcoded defaults for existing saves. `wgchunkbounds` calls the original Java predicate over 1323 coordinate/bounds combinations, including negatives and signed-int extremes; its SHA-256 is a regression gate.
- `WorldGenReader.loadBiomes` (53, 90–93): each merged biome owns a fresh replacements map. The Rust regression had shared the parent's map across siblings. Restore Java `HashMap.putAll` pre-sizing and iteration, and check a parent/child/sibling fixture; JDK 25 `putAll` of the three-key source `[p,a,h]` produces `[p,h,a]`.
- `WorldGenChunk.genMapSquare` and `doPending` (348–425, 454–492): read the floor sprite after pending replacements, recover original ore lookup for pending ore, and resolve original tile descriptors instead of using shifted indices. Deduplicate captured vegetation references during removal. `IsoObject.isBush` (6583–6585) tests the Bush property as well as the bush tileset. `WorldGenTile.setGround` preserves an allocated empty attachment list. `Blending.addTileObject` uses the authored tile name and Java insertion order without registering an invented sprite.
- Java signed integer arithmetic in road coordinates, JOML `Vector2i.lengthSquared`, prefab indexing, and cache bounds; Java trailing-empty split and wildcard dot semantics. The 232 entries expanded from `IsoChunk.Fix2x(String)` match the Rust mapping exactly.
- `WorldStreamer.ChunkComparator` projects movement using the Java `Vector2.normalize`/`setLength` operations. A bounded Rust streaming batch now loads an absent destination before projected/explicit priority hints, an integration requirement of its publication model. The cache retains disk-backed chunks changed by blending/attachment handshakes rather than discarding their unsaved state; existing disk files are still deliberately not overwritten by the incomplete Rust writer.

All 20 WorldGen oracle cases passed, with 32819 identical output lines in total: `wgbiomes` 19269, `wgsimplex` 4864, `wgroads` 1811, `wgfullworld` 1758, `wgchunkbounds` 1323, `wgchunk` 1056, `wgvoronoi` 429, `wgstreamwindow` 373, `wggenerate` 262, `wgmapchunk` 262, `wgutils` 261, `wgprefabs` 261, `wgattachments` 221, `wgblending` 207, `wgtiles` 190, `wgsavereload` 134, `wgveins` 45, `wgspecialzones` 40, `wgconfigs` 35 and `wgbiomemap` 18. Earlier cases were compared again with the final Rust executable after restoring `putAll`. The existing 19 golden hashes were unchanged; `wgchunkbounds` adds one new hash, also verified by the Rust regression test. The engine library's 100 tests, two scene cache tests, and `cargo check --locked` of engine, scene and client (all targets) passed.

Real-content scene regressions: `procedural_chunks_stream_without_lotheaders` loads nine chunks in cell (-4,-4), checks all their ground squares, moves to another window with a one-chunk budget and verifies the destination is loaded first and the full window fills. `streamed_two_chunk_batches_match_single_batch` compares the resident chunk state and instance count of the two Rust schedules. `streamed_incremental_presentation_matches_full_rebuild` checks the incremental presentation against the full Rust rebuild. All three passed on the final engine. These are Rust integration checks, not Java visual/timing oracles.

UNKNOWN / not ported: `ZoneGenerator` (foraging, animal paths, tree counts, integration in `IsoChunk.LoadChunk` and `IsoMetaCell`); identity-based Java `HashSet` iteration before Delaunay and when multiple roads consume RNG at an overlap (the sorted `wgroads` output cannot establish order); exact object identity and `CellLoader` pool reuse when mapped vegetation descriptors are indistinguishable; full Java regular expressions and malformed Lua exception behavior; native world callbacks/networking and render invalidation during blending; exact Java streaming scheduling, tie order and unload/writeback of every modified chunk. Existing partial writer intentionally protects player saves from overwriting unsupported data. Procedural metadata and wasm WorldGen remain incomplete. No frame-rate or exhaustive whole-world parity claim is made.

### Live awake player needs (2026-11-29)

The shared borrowed `body_damage/body_sim.rs::update_awake_needs` operates on the actual live player's Stats, CharacterTraits, Moodles and BodyDamage. The original headless BodySim uses the same formula helpers without altering its existing sleep/stress/awake ordering. Hunger, thirst and fatigue use the installed defines.lua globals, SandboxOptions.getStatsDecreaseMultiplier, GameTime.getMultiplier/getDeltaMinutesPerDay and the current thermoregulator modifiers. The controller updates the existing Hungry/Thirst/Tired thresholds before the base stats calculation, preserving IsRunning's endurance-moodle gating and separate player_moving flag. The new moodles feed the already-integrated carrying-strength and fatigue-dependent endurance paths. The clock is fixed normal speed, 30 Hz; supported saved day length or the original Apocalypse day length is used. Other sandbox settings still come from Apocalypse, not a restored save. Original Java sources are IsoGameCharacter.update:8952/9059, calculateStats:9953, updateStats_Awake:9986, updateThirst:10212, isRunning:13368, Moodle.Update:127/146/255 and SandboxOptions.getDayLengthMinutes:410. The player still has no live eating/drinking/autoDrink or sleeping, full nutrition/temperature/body damage lifecycle, real moodle HUD, stats save/restore or CalculateStats hook. This is not a full Java player tick comparison.

Measured: `tools/oracle.sh playerneeds` passed, 95 lines identical (SHA256 `56751857d5638034cbbe245db363680ca5a14b9fa1d7df4649a97ad13fd49d8d`). The previous playerendurance, playermove, playerinit and playerinventory golden hashes match. BodySim output is unchanged from the pre-needs Rust baseline (738 lines, SHA256 `220ba2487eaed6b212d005a0d5f9a3103a27985741cc175674d5f532e11ce1c5`); its pre-existing divergence from the original golden is not resolved or hidden. Desktop release build and player trace passed at (8303.5,11689.5,0): 180 normal locomotion ticks plus one controlled threshold tick; hunger/thirst/fatigue increased to 0.000875/0.000798/0.000999, all three moodles reached level 3 from explicit threshold fixtures, and capacity decreased by four. Original Lua inventory trace also passed all eight context-menu cases, Grab, leave/reopen/resize/return, movement cancellation and Take All (414 ticks). No interactive HUD verification.
Engine library tests: 134 passed, one ignored; the ignored real-asset locomotion test was run separately and passed. Client unit tests: 22 passed. Release build and both headless traces exited zero. No original game files or user saves modified.

### Ordinary live food consumption (2026-11-29)

`characters/player_consumption.rs` ports the admitted original `IsoGameCharacter.Eat(..., false)` and `BodyDamage.JustAteFood` paths, including base-hunger fraction scaling, tiny remainders, nutrition/stat changes, Food value multiplication and the direct Use removal path. Detached object identity is retained in the arena, including original NaN-valued remaining food fields after full use; detached items are excluded from live ownership and inventory projections. BodySim and the live controller share food timer countdown and FoodEaten thresholds; the standing healthy slice does not claim full health-regeneration integration. The installed menu and ISEatFoodAction constructor/duration/validity run through Kahlua; a bounded native timed driver supports portions, walking continuation and fractional consumption on running cancellation. Context capabilities explicitly disable unsupported actions. Only already-carried ordinary shelf-stable food may be eaten through the current UI. Same-square imported ordinary food and checked transfers share the admission predicate. Food tooltip values are projected from real live fields; nutrition label details requiring unknown reading light are omitted.

Measured: headless Java `PlayerConsumptionProbe` and Rust `pz-dump playerconsumption` outputs match (294 lines, SHA256 `8da9f78f8e21ddf64bb626c589de0e020b05d5bae9399273d530f93ad699bf3c`). Seven real Food scripts, 42 scenarios / 50 calls, 17 exact/next-float FoodEaten timer samples. Finite values compared at raw bits, NaNs normalized by class. Thirst cases inject controlled values into an actual Chocolate object; no qualifying vanilla negative-thirst simple shelf-stable Food was found in installed scripts. Previous playerinit/playermove/playerendurance/playerneeds/playerinventory golden hashes unchanged. Existing BodySim output remains 738 lines at the pre-needs Rust baseline SHA256 `220ba2487eaed6b212d005a0d5f9a3103a27985741cc175674d5f532e11ce1c5` (old Java golden discrepancy remains). Engine unit suite passed 139 with one ignored; client suite passed 22.

Scope limits: actual fluid components and drinking/autoDrink, fresh food and spoilage/thermal simulation, food replacement/cooking/opening, utensil actions, eating animations/audio, full original action lifecycle/queue ordering and timing parity, health/nutrition metabolism, original moodle HUD and saves remain incomplete. Fresh-world food is available through explicit `--food-demo` only, not invented as general loot generation. No Java graphical or timing parity claim.

Final release executable: `--food-trace` passed original menu half/quarter/full, walking continuation, partial running cancellation and satiation. A stale consumed-item row in the initial trace was corrected by invalidating transient Lua row/tooltip caches on removal while preserving object identity. Original `--lua-inventory-trace` and `--player-trace` passed again; Take All remained 414 ticks. No interactive graphical verification or save write.

### Bounded clean-water drinking (2026-11-29)

The live inventory now admits ordinary script-defined WaterBottle, Sportsbottle, Canteen and CanteenMilitaryFull components, including actual initial fluid RNG, cached amount and epsilon behavior, weight, clean Water/CarbonatedWater identity, empty retention and a preserved negative snap residue. The live player updates Stats/Nutrition/BodyDamage via DrinkFluid, and the default autoDrink selection runs after awake thirst. The original Lua drink submenu and action constructor feed a scoped incremental timed driver. Measured: actual Java `PlayerDrinkProbe` and Rust `playerdrink` match 331 lines (SHA256 `ecd2369eb557d2c1c10a1ce6745b09f502a087b4909ad55fdad1e3b88a04c5a6`); release `--drink-trace` passed half consumption, running interruption, empty container name/identity and autoDrink. Other liquid types, mixtures, hazardous/poisoned fluid, refilling/transfer, full action lifecycle, animation/sound, full masks, save/load and option restoration remain outside the milestone.

### Keyboard sneak locomotion (2026-11-29)

`player_runtime.rs` ports the non-muted keyboard press edge and `IsoPlayer.updateSneakKey`; the window samples the original Crouch key C. `IsoGridSquare.getGridSneakModifier` and the grid portion of `IsoGameCharacter.checkIsNearWall` use actual resident adjacent properties, with original ordered early returns (N only solidtrans, then S/E/W, then current square). The live controller exposes `sneaking` and `nearWallCrouching` to the original animation graph, updates the original sneak-related twist and footstep branches, and consumes the actual clip root motion. Existing walk/run/sprint rate formulas remain source-derived; the separate injury-dependent sneak-limp scale is not a universal speed multiplier. Actual Java `PlayerSneakProbe` and Rust `playersneak` match 68 lines (SHA256 `15bfdf331b5beb9491261aaf7cd0da84771277bbb554545f61fcc7b471f94215`), 13 input samples, 24 rates, 13 tile modifier queries and 18 grid cases. Release `--sneak-trace` at the existing Rosewood house passed held key, release, low sneak idle/walk/run clips, standing toggle and 35-bone palette; running in that trace hits the wall. Scope: no vehicle branch, muted input lifecycle, gamepad, zombie detection/XP, aiming or combat, advanced traversal, equipment, full body lifecycle or original graphical/tick parity.

### Mouse aim, strafe and ordinary low-fence traversal (2026-11-29)

`playeraim` matches 48 original Java/Rust lines; `playercontext` matches 119. Original method probes and exact golden hashes are in `tests/original_probe` and `tests/golden/engine`. The live unarmed aim/strafe controller consumes original animation motion, preserves the sneak flag, and uses the mouse reticle projection at chest height with the current desktop camera. The ordinary low-fence controller uses the original start/end animation events, source-derived alignment and a bounded two-square collision exception; real-asset four-direction tests and the release map trace passed. Context timing/ordering is verified independently of the restricted native world-object dispatch. No full input, Lua timed-action queue, armed combat, tall fence/window/rope/vault/fall, original camera or graphical parity is claimed. See `PLAYER_ROADMAP.md` for commands and measured results.

### Ordinary window actions and directional doors (2026-11-29)

`playerwindow` matches 96 original Java/Rust lines from actual `doContextWindow` classification with controlled standability, not a world geometry oracle. The ordinary window state controller uses the original animation clips/events and state-owned collision span; its real-asset toggle/cancel/climb test passed. The scene has scoped directional selection, actual sprite-state mutation with stable identity and synthetic streaming snapshot/parking coverage. Locked/saved/damaged windows, alarms, ropes, falls, full timed action/Lua event semantics and pixel parity are not claimed. After admitting the source-linked reroute_collide host frame, the installed-map scene fixture test and final release `--window-trace` passed (open/close/open, ordinary collision in both states, held-E climb, end-square and collision-span restoration). The eight focused scene tests passed again; the full suite encountered one unrelated fixed-asset-root water test failure.

### Locked windows (2026-11-29)

`playerwindowlock` matches 1430 Java/Rust lines from actual `OpenWindowState.onAttemptFinished`, including lock/permanent/approach modes, original exertion and ordered strength/trait RNG, sound-emitter draw on lock break, outcome and next RNG value. Both use a substituted seeded Java Random; no production-RNG/full-tick parity is implied. The live lock controller emits distinct checked toggle and jam mutations. Release real-map traces passed exterior struggle success, interior unlock success and ordinary open/close/climb regression. Clean destroyed windows have bounded scene/context support; glass removal is a scene mutation primitive, not a live timed action. Full smashing, glass injuries, alarms, barricades, save persistence and sound output remain unsupported.

### Glass, curtains and wooden barricades (2026-11-29)

Source-derived bounded local unarmed window smashing, timed frame glass removal, initial window injuries, local curtains and wooden barricades are implemented. The original `PlayerWindowInjuryProbe` and Rust `playerwindowinjury` match 576 lines (SHA256 `32bde9040adb5c62e0f9bdd0972d40874cb6009526c67e407979d5a7963c284d`). The separate floor-glass pickup uses original moveable item script identity and sprite, initial bare-hand injury rule with independent Lua RNG, and checked scene mutation. Initial barefoot glass wounds are connected; rough-terrain live facts and complete health progression are not. The original ISContextMenu widget is used with scoped native dispatch, not the full world-object context script. Wooden barricades follow the legacy native window/action algorithm, not full Build 42 entity construction. No metal, armed attacks, equipment lifecycle, XP award, world noise/audio or save-writing parity. See PLAYER_ROADMAP.md for scope and verification.

Actual Java `PlayerFootInjuryProbe` and Rust `playerfootinjury` match 2700 lines (SHA256 `4fa704bdbf194fa280c7d918c6fd4d72ce7e77369514797eda3562971d2bd579`), including explicit terrain inputs, shoe presence, idle/movement, traits, severity, exact RNG/timer and both feet. Live desktop only supplies the glass facts; full terrain classification remains unconnected.

### Ordinary player collision reactions (2026-11-29)

Source-derived reciprocal standing-character separation, bounded static wall/door impact, tree/bush movement, sprint trips, original BumpedState/CollideWithWallState/PlayerGetUpState transitions and initial naked-character wounds are live. `playercollisioninjury` matches 7680 original Java/Rust lines including exact gameplay RNG (SHA256 `357c320a4f459a32faf912f8a8094330b5f80512729c7ecbd0ac3ab456aaa251`). The final release real-map collision trace and ten original-asset controller tests passed. The target-side zombie remains a placeholder mover, not an animated combat character. No full crowd, vehicle, combat, equipment, arbitrary fall, audio, visual damage composition, save or graphical parity claim. See PLAYER_ROADMAP.md.

### Streamed square collision property initialization (2026-11-30)

Fixed missing aggregate `IsoGridSquare` property recalculation in the incremental chunk load path. After WorldGen postprocessing, the same `recalc_properties` pass used at initial scene loading now runs on newly resident and affected neighbouring chunks before synchronous rebuilding or async snapshot publication. This follows the property-before-collision ordering of original `IsoChunk.loadInWorldStreamerThread`; it does not claim that every other branch of that original method is implemented. A new installed-map regression failed before the fix on `fencing_01_33` at (8272,11685,0), and passes afterward with the actual fence, storage furniture, bedding and exterior wall sprite flags preserved in the worker and foreground. Ordinary mover checks block both directions of the fence and approaches to solid furniture and the wall. All 11,932 collide/path/vision matrix triples from the 12x12-chunk original Java CollideProbe comparison match the Rust output; four unrelated water-property differences remain. No golden data changed. All three installed-asset streamed scene tests and 68 ordinary scene tests passed. Full original polygon/vehicle collision and interactive graphical verification remain outside this regression.

### Reported door/window interactions and furniture movement (2026-11-30)

Original ordinary single-door keyless interactions no longer require the door to begin unlocked or both adjacent squares to pass a traversal standability check. Room/exterior-based inside unlocking, force-lock exclusion, actual directional barricades and owner-square static obstruction follow the relevant `IsoDoor.ToggleDoorActual` branches. Denied attempts retain the appropriate state and do not publish unchanged snapshots. Four reported installed-map door fixtures pass both-side context classification and successful/denied mutation checks. The fixed window `fixtures_windows_wood_24` at (8139,11664)#2 legitimately has the same closed/open sprite; the constructor's `WindowLocked` and default zero offset are preserved. Its permanent lock still prevents opening, while smash and clear-glass mutations pass the actual-map regression. Seven authored furniture paths match 140 original Java/Rust bare mover ticks byte for byte, including intentionally traversable chairs and the original `solidtrans` exception beside windows. The character-variant Rust regression passes as well. No new collision flags or golden replacements. Key generation/use, saved and multi-part doors, vehicles, broader window geometry, audio/halo/Lua callbacks and full interactive visual parity remain unimplemented in this slice. See `PLAYER_ROADMAP.md` for fixtures and scope.

The actual Java room/obstruction methods agree on all eight door approaches and seven actual controlled locked/keyless `ToggleDoorActual` invocations agree on whether the door opens. This is outcome parity only: original building key IDs and the `checkKeyId` promotion of `lockedByKey` are not reproduced in the fresh Rust world, and the controlled test does not assert global lock RNG parity. The actual installed-map worker/foreground door publication regression passes open-sprite and collision-state transfer.

### Integrated interaction and moved-object collision (2026-11-30)

Actual `IsoPlayer.postupdate` confirms authored `trashcontainers_01_16` is traversable (190 compared movement ticks across four pairs, original polygon resolution unchanged). The distinct original movedThumpable state makes the same real bin block without either static solid flag. `IsoGridSquare.get_special_solid` now consumes loaded `ObjectSave.moved_thumpable` and `test_collide_special_objects` checks special solids in original cardinal/diagonal order, retaining adjacent window/hoppable exceptions. Original `MovedBinPlayerProbe` and Rust installed-map regression agree on 20 authored and 20 moved coordinate-bit/square/east-collision steps, with a controlled moved state. Snapshot publication and real animated player regressions preserve the difference. Three real authored seating cases also pass original-measured movement outcomes in initial and streamed scenes. No alternate collision mode, general furniture placement or IsoThumpable class implementation.

Stationary window context no longer requires the conservative destination furniture/landing clearance, or rejects unrelated fence edges. Six actual original `doContextWindow`/`ToggleWindow` fixtures now open and close with their actual sprite pairs in Rust; two are tested through the animated desktop context. Original climb eligibility is broader than this port's retained bounded traversal and auxiliary action admission. Typed exact-door and window mutation acknowledgements are FIFO after changed snapshots, separate from fatal streaming errors; the desktop retains pending identities, completes window materials after verified publication, and gives log/title feedback for blocked or successful interaction. The four reported doors and fixed pane pass actual desktop headless context/action traces including real worker mutations and rejection recovery. Building keys, saved/special doors, broader window traversal/geometry, original audio/halo/Lua effects and interactive GUI parity remain incomplete. See `PLAYER_ROADMAP.md` for precise fixtures, test counts and reproducible probe sources.


### Native grouped doors, key identity and counter traversal (2026-11-30)

The bounded interaction slice now represents native `IsoThumpable` separately from moved authored objects, preserves native ordinary/constructed door and base modData fields, and supports complete resident double-door and garage groups with original counterpart sprites and coordinated relocation. Installed-map isolated native chunk roundtrips and collision checks pass for both group families. Key lookup uses actual recursive key-ring identities; building identity is imported from saved map metadata by cell and meta ID, never invented from coordinates. Native key/ring fields and scoped selected-player key restoration use the saved dictionary and transactional ownership checks. Actual Key1 components are derived from installed scripts and Java serialization. Counter-window geometry is admitted only for the validated corridor, using original obstacle callbacks and clips; the original-asset controller test passes. Full player save restoration, fresh-building RNG, partial groups, vehicle obstruction, general constructed objects/locks, broad Lua/audio/visual parity remain incomplete. See PLAYER_ROADMAP.md for test revision details; no local original player save was available for the database integration test.

Final installed-script differential confirms exact Key1 creation, modified origin and restored-item bytes against original Java. Three installed key tests, 314 ordinary tests, eight other asset regressions and 22 selected oracle hashes passed. Release traces verify both multi-section groups after complete unload/reload, both counter windows by E/menu, and offscreen FBO mutation on RX 7600. These do not establish full-save or graphical parity.


## Saved interaction persistence and partial residency (2026-11-30)

Reference: 42.21.0, world version 249. The new headless `SavedPlayerFixtureProbe` calls the installed original player/inventory/meta serialization and original ItemContainer.load/save; it creates an independent SQL fixture using the original localPlayers schema, not a personal save. The mixed fixture contains five top-level items (Key1, KeyRing, Nails, BookCarpentry1, TinnedBeans) and one key in the ring. Original inventory is 365 bytes, original load/resave is 545 bytes, original player BLOB is 3228 bytes. Rust restores six live IDs, preserves nested ownership, matches the original normalized bytes exactly and exports/reimports a changed key ID without changing the fixture database. Only the original setCustomName modData update is admitted as a normalization; arbitrary codec differences are rejected. The older one-key 91-byte fixture also passes canonical admission. Unsupported groups remain opaque in a section export; new IDs cannot be exported against opaque descendant IDs whose uniqueness cannot be established.

The 3,157,482-byte original server map_meta.bin is compared against both the keyed-prefix reader and full server-side parser after loading its original basements. All 9,978 building identities matched; the parser consumed the entire file. Duplicate identities and future versions are rejected transactionally. This is restored key identity, not fresh-world RNG equivalence.

`VehicleDoorObstructionProbe` invokes original BaseVehicle.save, VehiclePoly and PolyPolyIntersect with four saved poses of Base.CarNormal. Four real 2620-byte blobs are placed in an isolated SQLite envelope matching the original schema. Rust matches the eight body/shadow polygons bit-for-bit (64 coordinate values) and 880 square-intersection booleans, and obtains the same geometry via DB decoding. Ordinary, double and garage queries use their respective original footprints and resident-chunk ranges. Unknown local records reject the query rather than imply an empty road; distant nonresident unsupported rows do not fail the whole save. No vehicle movement, physics, rendering or gameplay parity is implied.

Native class-27 barricades, metal/bar health, square extras and object/world-item index repair are supported. Metal barricade construction/removal and padlock/code-entry actions remain unported. Saved constructed containers check the original lock fields and recursive key IDs; ordinary and constructed door toggle semantics remain distinct. Partial double-door and garage groups use the actual resident sections, including original loss of a moved double-door section if its destination square is absent. Adjacent door contextual menu uses the existing original Lua UI widget and the exact synchronous/worker target; full original walk-to/context/timed-action dispatch remains incomplete.

`--export-native-interactions <new directory>` is an opt-in native v249 overlay, not a complete playable save. Requires an existing `--save`, successful expanded player restore, no pending inventory/window interaction, and cannot be combined with `--persist-worldgen`. On close, native serialization is staged from the authoritative worker (or synchronous scene), including dirty parked chunks and changed admitted furniture sections. Original object bytes are validated before replacement; opaque untouched containers are copied intact. Original dictionary and available metadata are copied, changed chunks are written to map/<wx>/<wy>.bin, and the player inventory section is separate from the unported worn/attached-index tail of the player BLOB. COMPLETE.txt is created last. No original files or database are overwritten; an incomplete output is not a valid export. Unchanged saves are not silently rewritten, and unsupported states fail closed. The installed-map door overlay test opens a door, streams its chunk out, exports and reloads the native chunk, and confirms its lock/open/collision state. General furniture transfer persistence across sessions, complete player/vehicle/opaque save state, native database writing and original-game load acceptance of a whole exported save are not established.

Validation: 204 engine, 71 scene and 47 client ordinary tests (322 total); nine installed-map/vehicle scene fixture tests; one real meta fixture test; five installed-item/player fixture tests, plus two GPU page tests. The initial exact-byte assumption for player inventory failed on original customName normalization; the independent Java load/resave was then measured and the two affected fixtures passed. No golden was replaced.

## Native player/world snapshot transaction and constructed locks (2026-11-30)

This extends the preceding isolated overlay milestone, on original 42.21.0/v249. The supported player BLOB is now rewritten, not merely exported as a standalone inventory section. The strict inventory parser retains opaque top-level groups and rejects unproven identity/ownership changes. The bounded original character/player tail is parsed to its end before rewriting. Original equipment references (both hand index representations and worn-item indices) are remapped by registry/item identity after the inventory order changes; an unresolved or removed referenced item rejects export. Coordinates and the 24 supported Stats values are written in their original locations. Other admitted tail bytes are preserved, not asserted to be fully restored live. Sleeping, burning, occupied-vehicle and unparsed tail states, unsupported inventory changes and currently live equipment changes are outside admission.

The new opt-in `--export-native-save NEW_DIRECTORY` mode (requires `--save SOURCE_DIRECTORY`) copies an offline source save into a private staging directory beside the destination. It includes unchanged files, opaque bytes and dirty native chunks (including parked ones). A SQLite immediate transaction compares the selected localPlayers row before replacing it with the validated player BLOB and matching SQL coordinates/chunk coordinates, then checks the database and reads the row back. Original files and directories are checked for changes since scene load and before publication. Symlinks, special files, SQLite sidecars, ambiguous legacy/player database layouts and existing destinations are rejected. On Linux, fsync and renameat2(RENAME_NOREPLACE) publish the staged copy without replacing another path. An ordinary prepublication error removes staging; an interrupted process can leave a private staging directory, which is not a published save. This is not an exclusive lock against concurrent external writers: close the original game and keep the source offline. The file identity checks use metadata, not cryptographic content hashes. Parent directory fsync failure after rename is explicitly distinguishable from prepublication failure. Other platforms reject this publication mode. The overlay mode remains available; the client retains the live session on export failure rather than silently exiting. Finish pending actions before closing.

The actual Java mixed player fixture (3228 bytes) was rewritten to 3408 bytes by Rust after moving key 1111 into key ring 2222 and changing its subtype key ID to 7349. Original IsoPlayer.load consumed the entire BLOB, accepted both nested keys and the new coordinates, and matched all 24 Stats bits. The additional original shirt/hand fixture changes serialized item order [7777,1111] to [1111,7777] and validates reference identities; attempting to remove the referenced key fails. The restart test uses a fresh copy of the actual mixed fixture, exports an opened authored door after parking its chunk, then initializes a new scene/player from the resulting database and chunks. It verifies the door, clear collision, position, hunger, key ownership, unchanged source database, opaque sentinel bytes, no-overwrite and stale-row/source rejection and staging cleanup. This does not yet establish complete original-game world-load acceptance or complete character/body/equipment restoration.

Constructed storage now admits bounded original keyed and combination padlock install/remove operations. ISPadlockAction/ISPadlockByCodeAction and actual item scripts determine item consumption, returned padlock and generated keys; invalid codes, missing matching keys and stale targets reject. Code primitives require a nonzero 1..999 code and exact equality on removal; the original code-entry dialog is not ported. Keyed actions are connected to the context menu and duration/validation path in DesktopPlayer, including same-square/cardinal reach checks and the original wall exclusions; window apertures, diagonals and distant pathfinding remain conservatively excluded. Inventory and RNG are staged before committing a revalidated lock mutation to the synchronous scene or authoritative worker. This is not the full original Lua timed-action implementation. The original ConstructedLockFixtureProbe generates native unlocked/keyed/code-locked crate chunks and original item bytes, and demonstrates no-key/wrong-key denial, matching/nested-key admission and code-lock denial even with a key. The keyed setter must use the original one-argument method: setKeyId(id,false) does not assign. Rust installed-script and actual native chunk reload tests verify installation/removal, stale rejection and code checks. Door obstruction now runs after lock/barricade gates, with unknown saved vehicle obstruction represented explicitly rather than preempting a definitive denial. Known static vehicle geometry is retained; dynamic vehicles, metal barricade building/removal, full storage UI reach/pathfinding, original code-entry UI and fresh-world key RNG ordering remain unported.

No new goldens or proprietary fixture bytes are checked in. Only probe sources are tracked.

## Live hand references, combination dialog and metal sheet substrate (2026-11-30)

The v249 native player snapshot now restores admitted live hand items by the original registry/item identity. Both base-character 32-bit and final player 16-bit hand index pairs are checked. A mismatch, unresolved item or unsupported class protects the original slot; a caller cannot clear that protection by supplying a false mask. The export writer recomputes admission against the original BLOB, rewrites both index pairs for editable live hands and retains/remaps protected hand and opaque worn references. The desktop conservatively refuses equipment operations that could alter a protected opposite hand and refuses live worn mutations on this saved-player path. Body, attachments, clothing serialization and general item subclasses remain outside the admitted live state. Original Java headless `SavedPlayerFixtureProbe hands` consumed two 3408-byte Rust BLOBs in full, reporting `REWRITE HAND held=4444 remainder=0` and `REWRITE HAND cleared remainder=0`.

The installed `ISDigitalCode` Lua dialog is now opened from the adjacent constructed-storage context menu. It uses the original layout, increment/decrement, clamping, confirmation and cancellation; a scoped single-digit field adapter supplies the currently missing generic text-box backend. Mouse selection and numeric input are supported in this bounded dialog; there is no claim of general UITextBox2 or full original action queue/pathfinding parity. Install rejects 000, removal checks exact equality, and actual sub-tile movement cancels the dialog. The validated selection enters the existing timed lock action, staged inventory/RNG and synchronous or authoritative-worker mutation path. Export while the dialog is open is refused. The actual original native crate fixture is used for the menu/dialog/worker/native-reload regression. Source: installed ISDigitalCode, ISWorldObjectContextMenu, ISPadlockByCodeAction and prior original native lock probe.

`scene::metal_barricade` adds bounded sheet-metal prepare/validate/apply primitives on supported resident ordinary windows. The independent Java `MetalBarricadeFixtureProbe` uses actual original IsoBarricade, item factory and native chunk save/load: 10 torch uses, sheet condition 5/10, strength 1.0, health 2500, north sprite constructedobjects_01_27, consumed first matching sheet 42002 while equipped sheet 42003 remains, 9 uses after addition and 8 after removal; returned sheet condition 5/10. Rust compares the health/class against that control using an admitted authored window, adjusting only the direction; checks tool denial, stale mutation rejection, actual native chunk reload and returned item. The original control's saved window geometry is outside the existing bounded action admission; the test does not remove that guard. These are staged inventory and scene primitives, not a playable desktop welding action: callers must supply validated equipped identities, isolated inventory and publication/commit. Metal bars, general BlowTorch/Weapon equipment and save admission, original timed action/XP/construction metadata and async publication for welding are still pending. No arbitrary saved window admission or fake construction behavior has been added.

Prior snapshot limitations remain, including no full original-game save acceptance, complete lifecycle, general world/player transfers or fresh-world key RNG parity. No combat milestone, proprietary fixtures or golden replacements.

## Native clean eyewear and playable sheet-metal window work (2026-11-30)

Extends aaa68fbf164b8e4ae84e67e60ced4c7d0625ae68, on Build 42.21.0 / native world version 249. The live inventory and equipment codec admits the original Base.BlowTorch Drainable and the existing static clean eyewear allowlist (Base.Glasses, Base.Glasses_Aviators, Base.Glasses_Sun). The Clothing subtype and ItemVisual fields are serialized in original order; noncanonical visual bytes, unsupported assets, dirty/wet/patch states and custom visual variants are rejected. The original native wetness timestamp is preserved, not simulated. Native worn indices resolve by registry/item identity, with editable single base:eyes records; unsupported worn entries remain opaque and protect live worn changes. The writer independently checks original admission and remaps both hand pairs and worn references, preserving the previous keyring, ownership, duplicate-ID and opaque-descendant safeguards. Other clothes, body masks, attachments and full character restoration remain unimplemented.

The original menu widget now exposes Barricade (metal sheet) and Remove metal barricade for the admitted adjacent ordinary-window geometry. Equip an owned, usable BlowTorch in the primary hand and SheetMetal in the secondary hand for installation; removal requires the torch and an existing character-side sheet. The original BlowTorch action clip and source-derived base durations are used. Movement/aim and changed tool, material or target cancel the action. At completion the staged inventory/RNG and native player rewrite are checked before applying the scene mutation. Installation consumes one matching root sheet and one torch use, clears the secondary hand and derives native class-27 health from the held material condition and skill strength. Removal returns a real SheetMetal at the source-derived condition and uses one torch charge. The worker is authoritative in async mode; its changed snapshot and matching FIFO acknowledgement replace optimistic foreground mutation, and pending publication blocks inventory actions and native export. Synchronous mode uses the same validated mutation. This is not a crash-atomic transaction spanning every live subsystem.

After native reload, ordinary matching saved windows, uniquely linked native frames and explicitly noncolliding saved erosion grass are admitted with strict class, sprite, orientation and metadata checks. The original IsoWindowFrame.getWindow links its same-square edge after load; the original IsoWindow.load does not serialize rerouteCollide. No artificial collision flags or reroutes are generated. The writer uses the current window health, rather than stale saved class health. Unknown saved objects, unsafe geometry and competing edges continue to reject.

The actual headless Java SavedPlayerFixtureProbe welding produces torch ID 5551 (10 uses), sheet ID 5552 (condition 5), worn aviators ID 5553, spare glasses ID 5554 and key ID 1111. Rust's integrated real-map test replaces the worn accessory using the installed inventory menu, cancels welding both before and during the original animation, installs on the actual window (8286,11642,0)#1, rejects a stale worker mutation, parks the edited chunk and exports a native snapshot without changing the source database. A fresh runtime restores the 2500-health sheet, 9 torch uses, clear secondary hand and worn ID 5554; synchronous removal returns a condition-5 sheet, followed by another native export/restart with 8 uses. The complete trace passed. Independent original Java load of the Rust-written 3287-byte player record reported: REWRITE WELDING torch=9 secondary=none worn=5554 consumed=5552 remainder=0.

The validated scope is manually equipped, root-owned sheet metal on admitted adjacent ordinary windows, not the full original world-object context script, automatic equip/walk-to queue, general doors or MetalBar/HandWeapon codec. Welding XP, zone construction metadata, sound/world-noise, exact generic timed-action moodle/temperature modifiers, full body/trait/XP restoration and original whole-save interactive acceptance remain outstanding. Fresh-world key-generation RNG is still unproven. No new combat milestone, proprietary fixture bytes or golden replacements.

## Native metal bars, welding progression and construction zones (2026-11-30)

The native v249 item codec admits the stock, attachment-free `Base.MetalBar` HandWeapon subclass with its actual original factory fields. It uses the existing noncombat WindowTool runtime; a modified original maxRange control is explicitly rejected rather than normalized. This is not an arbitrary HandWeapon/combat codec. Clean initialized `Base.NoseStud_Gold` and `Base.NoseStud_Silver` accessories join the existing three eyewear types, with separate original `base:nose` and `base:eyes` native worn identities and ordering. Opaque worn entries and both native hand-index pairs retain their protection. An on-character KeyRing is no longer automatically selected as external loot when the original inventory UI opens.

The bounded adjacent-window menu now supports metal bars as well as sheet metal. Three matching root bars are consumed in original inventory order, with the equipped material's condition determining health; the secondary slot clears even when that exact item was not consumed. Removal returns three actual bars using the original `min(conditionMax * min(health / 3000, 1), 1)` truncation rule. One torch use is consumed per completed action. The shared timing projection applies the original unhappy, drunk, hand/forearm pain and temperature modifiers in Lua arithmetic order to the current source-derived nominal action duration. Exact constructor/queue scheduling is not asserted: the legacy ISBarricadeAction constructor computes maxTime before assigning its metal flags, and the modern world context also has a separate build-entity path. The full original timed-action lifecycle remains outside this slice.

Installation stages six unboosted MetalWelding XP, threshold crossings and expired book multiplier removal with inventory/RNG before scene mutation; removal grants no welding XP. Saved traits and parsed XP are restored for the admitted player. Native export splices only the changed MetalWelding records and retains unrelated XP records and leading fields byte-for-byte; general XP callbacks, total character progression and other mutable body fields are not ported by this work.

Existing ZONE v249 map_zone.bin is retained as raw bytes. The parser checks record boundaries and known geometry, locates the native haveConstruction byte, uses the original reverse-registration/preferred-zone selection and existing Zone geometry routines, and preserves all other records, including overflowing original sentinel polygons. Worker snapshots carry validated dirty offsets; the native private snapshot changes only 0-to-1 flags without overwriting the source. A missing zone file is not fabricated. This is limited to admitted metal work and the verified rectangle case, not general polygon/polyline differential parity, fresh-world zone generation, or all construction actions.

The actual Java bars fixture uses a 2500-health barricade, four MetalBar IDs 6101–6104, torch ID 6100, simultaneous eye/nose slots, and nested key 6121 in ring 6120. The integrated Rust original-UI trace selects the exact fourth bar from the expanded original grouped row, preserves that bar at condition 4, consumes the first three, switches nose accessories, rejects cancellation/stale work, publishes the authoritative FIFO snapshot, exports a parked chunk and restarts twice. The original map_zone control differs at exactly byte 130364 (Rosewood Region); the full 291710-byte Rust export equals it. Source files remain unchanged. Independent original Java loads both Rust player records in full: REWRITE BARS uses=9 returned=0 XP=76 level=1 multiplier=0 worn=6110,6112 nested=6121 remainder=0; REWRITE BARS uses=8 returned=3 XP=76 level=1 multiplier=0 worn=6110,6112 nested=6121 remainder=0. Both release player records are byte-identical to these verified debug records.

Remaining: automatic equip/approach, door welding and wider original build-entity/context support, recursive material admission, full weapon and clothing codecs, body and general XP lifecycle, complete timed action/sound/animation callbacks, broader construction zones and original whole-save interactive acceptance. No new combat milestone or fresh-world key RNG claim.

## Contextual metal barricades on native doors (2026-11-30)

Extends the published 674ca4ed799edc9aaa94be4502b13dc42eacc8ad baseline, Build 42.21.0/world 249. The metal action shares its material, fuel, health, sprite, return, XP, zone and staged inventory implementation between admitted windows and doors. Ordinary IsoDoor excludes DoubleDoor and GarageDoor sprites; constructed IsoThumpable must be an actual door with canBarricade, not a doorframe or block-all-square object. Both closed-edge squares must be resident with supported floor geometry. Native canonical door identity covers health, lock fields, sprite IDs and serialized metadata; a changed target is rejected rather than rewritten speculatively. Existing lock/obstruction gates are reused for the actual pre-welding closure of an open door. The closed edge, not the swung leaf, determines the barricade side and original object insertion index. Removal is side-specific. Existing grouped doors and windows retain their independent interaction paths.

The desktop contextual metal action reserves actual item IDs and ownership, equips admitted root-owned torch and material through the installed ISEquipWeaponAction and Lua queue, walks with normal animated controller/root motion, revalidates before work, stages the native player/scene changes, and waits for the exact authoritative worker acknowledgement. The local route search is bounded cardinal BFS within 12 squares of the current start, using original standability, special-object/edge collision and quarter-tile mover checks, and rejecting missing geometry and obstructing saved vehicle polygons (including unsupported nearby records). Actual animation drift triggers bounded replanning rather than teleportation. This is not the original general navmesh, stair, climbing, vehicle or distant door-toggle/lock pathfinder. Movement/aim/run or other interruptions cancel pending work; an already completed original door closure is not rolled back. Unsupported nested material ownership is refused; no arbitrary clothing/weapon/container codecs or automatic backpack transfers are claimed. Existing supported keyring, hand and worn records remain preserved.

The actual headless DoorMetalFixtureProbe produces original native ordinary north and constructed west doors plus a canBarricade=false negative control, uses original ToggleDoorActual and IsoBarricade construction/removal, and records the corresponding player, chunk and zone state. Rust performs the menu action, animated approach and automatic equipment, cancellation, worker publication, parked export and two native restarts. The original Java loader consumed both rewritten player records and both exported chunks without remainder. The original and Rust installed/removed chunks are respectively 1428/1394 bytes; the initial verified comparison differs only in the blending-modified flag byte (streaming updates the four directions) and its CRC, not barricade/door payload. The full exported zone file matches the original control. Whole-save original interactive acceptance, generic build-entity action queues/timing/callbacks, arbitrary opaque item changes, padlocks on doors, complete door-group and dynamic vehicle behavior and exact fresh-world key RNG remain unproven. No proprietary fixtures or goldens are added or changed.
Final release verification (2026-12-01): the independent original Java server accepted the actual release-generated player records (3589/3675 bytes) and chunks (1428/1394 bytes), all with zero unread bytes. Installed/removed torch uses are 8/6, returned bars 0/3 and sheets 0/1, welding XP 82, worn IDs 7110/7111 and nested key 7121. Both chunk comparisons against original controls differ only at one-based byte 19 (blending-modified flag, 0 to 15) and CRC bytes 14–17; both full zone files are byte-identical to the original marked control. Release player SHA256 values are `42575220a6d688d69af55309ca1056a48658b7c5ce8b5f7dca4d86835f0225e6` and `315cf2457daec490ebc9c9b584375a0fd550cedbfe41b156e21cf672fbd05f8a` respectively; no debug/release player byte-identity claim. All 327 ordinary tests, 27 selected installed-asset/native-fixture tests, 22 existing goldens and 14 fresh release traces passed. Release client SHA256 `60797700c471acb012d863560bcfa81525c51a26920c54e15b24cc8000fbc392`, 26,799,360 bytes.

## Resident contextual doors, storage locks and nested metal materials (2026-12-01)

Extends published baseline `cab6f15d70f7748e4114fcb19dc2d46ba7db78bf`, original 42.21.0/world 249. The desktop now selects a unique resident door or admitted storage lock by the exact sprite/object candidate, finds a bounded cardinal approach using existing standability, saved vehicle geometry and collision checks, and follows it with the original animated player/root-motion controller. It prefers the actor's room for door approaches, revalidates the target during walking, cancels on interruption and runs the ordinary door/lock interaction on arrival. The combination dialog uses the installed original widget and opens only after the distant walk completes; invalid codes, movement, cancellation, stale actions and completion without a matching timed token are rejected. Keyed storage operations reserve the matching item identity and original owner; the scoped lock timer uses the original duration modifiers. Locks stage inventory/RNG and native export validation before the authoritative mutation. The current storage-lock worker path still applies the accepted mutation locally as well as publishing a worker snapshot; it does not yet have the distinct FIFO result boundary used for metal. No general door padlock installation, complete original lock timed-action queue, original navmesh, stairs or dynamic vehicle navigation is claimed.

Door targets incorporate a hash of the admitted canonical native record (including complete grouped sections where present). Ambiguous sections reject. Gameplay admission for incomplete/nonresident double/garage groups refuses the toggle without clearing lock flags, while the lower-level original partial-residency helpers remain separately tested. Complete groups retain existing original movement/obstruction behavior. Building key identities are restored from original saves; fresh-world RNG ordering remains unproven and is not approximated.

The bounded inventory codec admits Base.Garbagebag and Base.Plasticbag as actual InventoryContainer subclasses, separately from key rings, and retains native item and inner container IDs, ownership and serialized ordering. Unsupported classes and unverified content remain rejected, and equipped bags are not traversed by contextual material search. The metal job now shares window/door sites, reserves exact material/torch handles, native IDs, ownership and bag ancestry, checks condition/uses and consumption order, and queues the installed ISInventoryTransferAction before equipping/welding. The transfer is staged privately and checked for native player exportability before publishing; cancellation does not consume materials or mutate the target. Already completed inventory transfers or door closures are not rolled back. The original direct hand preflight remains mandatory at actual work, while the menu can offer a contextual action for admitted owned materials not yet equipped. The bars regression explicitly tests that distinction and cancellation before work rather than disabling the new contextual action. No general nested bag, clothing, opaque item or HandWeapon codec claim.

DoorMetalFixtureProbe's nested mode uses original Java native objects with two material bags (IDs 7130/7131, inner container IDs 8130/8131), torch/sheet and four bars, retaining the fourth bar 7105, worn 7110/7111 and nested key 7121. The integrated Rust trace performs distant Lua door close/reopen, cancellation, timed transfers and equipment, both metal actions, authoritative publication, parked export and two native restarts. Native record lengths for installed/removed player are 3755/3841 bytes and chunks 1428/1394 bytes. The dedicated nested-material fixture exercises doors; the common window job is generalized but a full nested-window action fixture remains outstanding. Original whole-save interactive acceptance, broader lock/door classes, full animation/sound/callback lifecycle, arbitrary inventories and general world lifecycle remain outside this bounded increment. Earlier limitations in this document are historical where superseded above.

Independent Java verification of the freshly rebuilt release's nested output consumed both player records and both chunks completely (zero remainder). Installed/removed fuel 8/6, returned bars 0/3, sheets 0/1, XP 82; bag/container IDs, untouched bar 7105, worn 7110/7111 and nested key 7121 remain correct. Both chunks retain key 7301, constructed health 300 and the allowed/denied barricade controls. Against the original controls, only CRC bytes 14–17 and the blending flag at byte 19 differ (one-based); both complete zone files equal the original marked zone control. Both bars-trace player records are byte-identical to the previously independent Java-verified records (SHA256 `c11aac45f695386483f35760b310710366a8945e4ec59b646813d31b649c2cfb` and `b5a9acb1819700beb045d6dcd4e021fef87d076639e1904fefee4c0b66c0e2c7`).

The broader 127-case oracle harness was actually run with PZ_ROOT: 105 passed, 22 differed from stored historical hashes. All 22 differing cases were independently rerun against the retained pre-milestone pz-dump and the rebuilt pz-dump; every output hash was unchanged between them. BodyProbe and LuaVmProbe also match the currently installed original Java byte for byte (SHA256 `220ba2487eaed6b212d005a0d5f9a3103a27985741cc175674d5f532e11ce1c5` and `1a04f42c7bb9f1699ece21e22307270321929da404ca3c415ede1bde419cbea5`). The remaining 20 historical differences are not claimed explained or original-parity verified. All 22 selected existing interaction goldens match; no golden was rewritten.

### Upstream E65i hit blood, damage textures and OutfitRNG (2026-12-02)

E65i (2026-12-02): the blood a hit puts on the zombie (`CombatManager.applyBlood` -> `IsoGameCharacter.addBlood` -> `BloodClothingType.addBlood`, port zombies wear nothing so it lands on the `HumanVisual`), `Item.InstanceItem`'s reseed of the outfit generator (it restarts the generator from a different stream: `getSeed()` returns the splitmix state), and `DamageModelDefinitions.OnHitZombie` for slashing weapons (`ClothingItemReference.randomize` of the `ZedDmg_*` clothing item: probability, base texture and texture choice draws; the `ZombRand(1, 1 + #textures)` of the Lua generator is a draw only when two textures fit, which no row combination does) are ported, and the `OUTFIT` position and the zombie's blood bytes (`zblood`) are compared after a hit: bat, axe, hunting knife, lead pipe and the crawler scenario; `sh tools/oracle.sh zombieattack` -> `OK   zombieattack: 13621 lines identical` (14 scenarios; `zombiethump`, `zombiehit`, `zombiekill`, `zombiestep` rerun OK, siblings unchanged, `zombieattackx` 3710). The extra draw of sharp weapons was this Lua handler (found by tracing `LocationRNG.nextInt` with a patched class: 56 draws of `addBlood`, then `ClothingItemReference.randomize` called from `addVisualDamage`). The weapon's `damageMakeHole` holes land on the `HumanVisual` without a draw.

E65j, a hit on a zombie that eats (2026-12-02; `sh tools/oracle.sh zombieattack` -> `OK   zombieattack: 17623 lines identical`, 20 scenarios; all sibling cases unchanged, `zombieattackx` 3710; `tests/oracle_hashes.rs` `zombie` filter 11 passed). Ported: `ZombieHitReactionState` (enter, execute, exit with `setEatBodyTarget(null, false)` and its eat-speed draw, the anim events `KnockDown`, `CancelKnockDown`, `Collide`, `FallOnFront`) and the `CombatManager.processHit` branch of a zombie with an eat target (`hitReaction` = `OnKnees` or `Eating` from the `onknees` variable, no stagger back); `ZombieGetUpState.enter` from `ZombieEatBodyState`; the `Int` registered variables (`hitHeadType`). The oracle shows what follows: the eating zombie gets up (`getup`), is hit-reacted on the floor (`hitreaction-onfloor`), lies (`onground`), is reanimated as a crawler and turns (all identical). Probe flag `e` of the hit (`hit...@e`): the zombie is not forced to target the player. 7 scenarios (bat Eating and OnKnees, axe, a critical hunting knife with two other eaters, two lead pipe hits, a hit while walking to the corpse). NOT PORTED / UNKNOWN: `RespondToSound` (a hit makes a world sound, `addWorldSoundUnlessInvisible(5, 1, false)`; a zombie answers it once `timeSinceSeenFlesh > 240`: the Java draws `nextInt(16)` there and goes `goal=Sound`, measured at tick 911 of `zai:365:1200:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1`); the port returns `Err` from that tick on (`world_sound_made`), the oracle scenarios end before it. `ZombieHitReactionState` events `DoDeath`, `PlayDeathSound`, `SplatBlood`, `ZombieTurnToPlayer` (`Err`; the eating reactions do not raise them), `isSitAgainstWall` (always false), `hitFromBehind` (always false, only the player's targeting sets it).

E65k, a sprinter's slow factor (2026-12-02; `sh tools/oracle.sh zombieattack` -> `OK   zombieattack: 22201 lines identical`, 25 scenarios; the 19 sibling cases and `zombieattackx` 3710 unchanged; `zombie` hash-test filter 11 passed). `AttackState.execute` for `speedType == 1` on the "start" and "success" outcomes: `slowTimer` 30 when the factor is not above 0, `+= getMultiplier()`, capped at 60, `slowFactor += 0.03`, capped at 0.5 (`attack_state.rs`; the fields are in `PlayerCombat`; `GameServer.server` is false, so no `sendSlowFactor`). Probe `speed=<n>` sets the lore option Speed (1 = every zombie a sprinter) on both sides, and the player line prints ` slow=<factor bits>,<timer bits>`. Measured (all identical): sprinter bites from the front, behind and the side (`slow` grows 0.03 per bite step, the timer 30 up to 60), a sprinter that kills a hurt player, a hit on an eating sprinter. NOT PORTED / UNKNOWN: the player's own update that lets the slow run down (`IsoPlayer.update` is not run for the stand-in), and a hit on a walking sprinter (`AnimLayer.startRagdollTrack: sprinterTripping_RAG`, `Err`: ragdoll).

E65l, drag-down death and lethal hit while eating (2026-12-02; `sh tools/oracle.sh zombieattack` -> `OK   zombieattack: 24468 lines identical`, 28 scenarios; `zombieattackx` 3710 identical). `BodyDamage.AddRandomDamageFromZombie`: when `dragDownZeds >= neededZedToDragDown` with `ZombieLore.ZombiesDragDown` and not sitting, sets `baseChance`/`biteChance`/`lacerationChance` to 0, `hitReaction = "EndDeath"`, `deathDragDown = true` (`iso_player_combat.rs`); `surrounding_attacking` counts extra attacking zombies in the 3x3 square neighborhood within `distSq < 0.80999994F`. Probe `attackers=<n>,<x>,<y>` places `n` non-ticked attacking zombies targeting the player on that square, and `PL` prints `dragDown=<0|1>`. Measured: 3 attackers at strength 2 (`zai:374`) and 2 attackers at strength 1 (`zai:375`) both trigger `EndDeath` / `dragDown=1` and `AttackOutcome=enddeath`; a lethal hit on an eating zombie (`zai:376`) kills it and spawns the corpse (`CORPSE T ...`). NOT PORTED / UNKNOWN: the player's own `EndDeath` animation state and `playDeadSound`, `HumanVisual.copyFrom` hair/beard `OutfitRNG` draws when a killed zombie becomes a corpse (`zai:376` runs without `see=1`).

E65m, zombie senses, `WorldSoundManager`, `ZombieGroupManager`, and active/inactive phases (2026-12-22; `sh tools/oracle.sh zombiesense` -> `OK   zombiesense: 1791 lines identical` on 42.23.0, Windows; golden `tests/golden/engine/zombiesense.windows.sha256`, test `oracle_hashes.rs::zombiesense_matches_original`). Ported from the decompiled 42.21.0 in the upstream fork, then measured again on 42.23.0: `WorldSoundManager` (`addSound`, `getSoundZomb`, `getBiggestSoundZomb`, `getSoundAttract`, `getStressFromSounds`, `update` with chunk sound cleanup), `IsoZombie` hearing/vision (`RespondToSound`, `shouldStopThumpingToRespondToSound`, `spotted`, `spottedNew`, `spottedOld`, `spottedFinish`, `updateVisionRadius`, `getVisionRadiusAdjusted`, `getObstacleMod`, `closeSneakBonusCoeff`, `getSneakSpotMod`, `getWeatherHearingMultiplier`, `pathToCharacter`, `makeInactive`, `ZombieIdleState.enter` sound reset, `ZombieTurnAlerted.exit` `pathToSound`), `ZombieGroupManager` + `ZombieGroup` (group creation, `freeGroups` recycling, leader spread-out, member rallying, `lineClearCollideCount`), and `GameTime.isZombieActivityPhase`/`isZombieInactivityPhase`/`isDay`/`isNight`/`isEndlessDay`/`isEndlessNight` + `IsoZombie` inactive constructor. Measured across 4 sections: `sound` (875 lines: priority, deaf/blind/crawler/hearing-lore, weather/fog/rain/wind, repeating/source-flag/stress), `spotted` (vision cone, sneak/aim/traits/light/fog/rain, both spottedNew and spottedOld, obstacles), `groups` (group formation, leader handoff, `freeGroups` recycling, `ZombieIdleState` spread-out and rallying), and `activephase` (63 `GameTime` phase cases across Sandbox `ActiveOnly` 1/2/3 and seasons + inactive zombie init & tick). NOT PORTED / UNKNOWN: multiplayer `ZombieGroupManager` client sync, `IsoZombie.spotted` vehicle/disguise/lighting-JNI live queries (probe sets `IsoGridSquare.Lighting` directly).

E65m, what was completed after the merge (2026-12-22): `RespondToSound` with the way to the sound blocked (the heard position is off by `Math.random`, a stream of its own that the caller gives; the probe seeds the original's generator; 4 scenarios with a wall in between, `lore.hearing` 1/2/3, with and without rain). `addSound` reports what it starts elsewhere as `WorldSoundEffect`, in the original's order: the `OnWorldSound` event and the fish noise (both measured: 3 sources, 4 radii) and `n_worldSound` (read from the source, UNKNOWN by measurement: the call is native). Released sounds are reused (`freeSounds`), where the list grew for the whole session before. NOT PORTED: the receiver of the fish noise (`FishSchoolManager.addSoundNoise`); `ghost`, `isUseless`, `isFakeDead`, `isReused`, `isReanimatedForGrappleOnly`, `isNearSirenVehicle`, vehicles as obstacles and a target in one, the worn items' hearing and sight modifiers, the option `isZombieGroupSound` (assumed true), `getSoundAnimal`/`getSoundAttractAnimal`, `render`. Nothing in the running game calls this module yet: the client's zombies still use `iso_zombie_sound.rs`, and they do not run on Windows.

## Chunk load, the rest of the host calls: setCache, updateBuildings, calculateZExtentsForChunkMap, VehiclesDB2.loadChunk (2026-12-08)

`sh tools/oracle.sh zextents` -> `OK   zextents: 11 lines identical`; `sh tools/oracle.sh vehload` -> `OK   vehload: 60 lines identical` (Windows).

- `IsoChunkMap.calculateZExtentsForChunkMap` and `getChunk` (`iso_chunk_map.rs`, new fields `max_height` / `min_height`): the
  original over the scripted maps of `tests/zextents_cases.txt` (both read buffers, an array narrower and wider than the static
  `chunkGridWidth`, width 0, a chunk with minLevel > maxLevel, the ArrayIndexOutOfBoundsException when the static width grew
  past the array: the fields stay unchanged).
- `IsoChunk.setCache` -> `IsoCell.setCacheChunk(IsoChunk)` and `IsoChunk.updateBuildings`: no effect in 42.21.0 (bytecode
  `getstatic GameServer.server; ifeq; return; return` and `return`); the probe runs both originals and they return.
- `VehiclesDB2.loadChunk(IsoChunk)` (`vehicles_db2::VehiclesDb2::load_chunk`): WorldStreamerThread.loadChunk, SQLStore.loadChunk's
  query and row loop (serialise / class-id filter; a NULL blob ends the loop with NullPointerException, a 1-byte blob with
  BufferUnderflowException, as the original's catch does) and vehicleLoaded's square `(int) (x - wx * 8)`. Measured over the save's
  13 vehicles (12 chunks), chunk 0,0, a scratch db of edge rows, no connection, a null chunk.
- NOT PORTED (the cut, in `vehicleLoaded`): from `chunk.getGridSquare(x, y, 0)` on: `new BaseVehicle(cell)`, setSquare/setCurrent,
  `load` (the byte reader exists as `VehicleBuffer::load_vehicle`, proven by `chunksave`, but not in this path), the delete on a
  load error, `sqlId`, `vehicle.chunk`, `softReset`, `chunk.vehicles.add`. The host wiring (ChunkHost) is the integrator's.
- UNKNOWN: the Linux hashes of `zextents` and `vehload` (not run).

### Chunk data on Continue: IsoChunk.LoadChunk on the World Streamer (slice chunkload, 2026-12-08)

`iso_chunk_load.rs` ports `IsoChunk.LoadChunk` (no server buffer), `LoadOrCreate`, `LoadFromDisk`/`LoadFromDiskOrBuffer`
(over the `chunksave` reader; the "black chunk" case is read twice and thrown, as the original does), `Blam` (levels
0..maxLevel-1, as written), `LoadBrandNew` (2x2 block from `WorldGenUtils.getCornerOfGeneration`, filled through the
`chunkobjects` `CellLoader.LoadCellBinaryChunk`; the three neighbours come from `getFromPool` with `assignLoadID` and go back
to `IsoChunkMap.chunkStore` after `resetForStore`), `Basements.chunkOverlaps`, `Core.addZombieOnCellLoad` → `addZombies`.
`ChunkChecksum.setChecksum` only fills a cache the network code reads: nothing kept. The MenuSession's World Streamer now
runs it on every chunk job (`ChunkLoadHost::load_chunk_in`, which also hands over IsoChunkMap's statics) and
`IsoChunk.loadInWorldStreamerThread`, with tables loaded once per Continue (tile definitions over the session's
ScriptManager, the save's `WorldDictionary.bin` / `recorded_media.bin`), the meta grid of the load and the session's `Rand`.
Measured: `cargo test --release -p zomboid-engine --test menu_session` (the save 2026-11-28_18-31-51: all 169 chunks of
the 13x13 window hold every square and the object sprite names, in order, that an independent read of their
`map/<wx>/<wy>.bin` gives, no chunk gap; the vehicle rows the session reads equal an independent `vehicles.db` query of
the window). (Corrected: this said 167 of 169, the two others holding an `IsoCompost` the reader did not load; it does now.)
UNKNOWN: the real game's `Rand` state when the first chunk loads (draws of room/building creation and brand-new tints are
made in the original order, from the session's RandStandard); no oracle diff of the whole Continue's chunks.
NOT PORTED (reported): `WorldGenChunk.generateChunks` (`doWorldgen`), `ZoneGenerator.genForaging` (`doForaging`),
`IsoChunk.BackupBlam` (never writes into the save), the chunk save's own gaps
(saved vehicles and a few object classes: the chunk is then logged, blammed and made brand new, as an exception would),
`HasLightOnSprite` (no texture lookup when the session loads the tile definitions). An exception in the middle of a chunk
file leaves the chunk empty before `Blam` (the original keeps the squares read so far).

## Continue chunk data oracle: `chunkload` (2026-12-08)

`sh tools/oracle.sh chunkload` (args as `cellload`: the save, 8036 11561, chunkGridWidth 19, cells 0 0 77 62) compares the
chunk DATA a single-player Continue loads. Java (`tests/original_probe/ChunkLoadProbe.java`, server harness): the ORIGINAL
`IsoChunk.LoadChunk(wx, wy, null)` then `loadInWorldStreamerThread`, in the World Streamer's order taken from
`CellLoadProbe.run` (the original `CellLoader.LoadCellBinaryChunk` + `WorldStreamer.threadLoop`, run in the same JVM
before the server boots), the window's `map/*.bin` copied into the scratch save, `Rand` = `java.util.Random(12345)`,
`GameServer.server = false` around each call, the probe run before the game's own `OnServerStarted` Lua handlers.
Output: the `chunksave` dump per chunk plus one `M` line per square (property flags and properties, hasTypes,
collide/path/vision matrices). Rust (`pz-dump chunkload`, `src/bin/pz-dump-chunkload.rs`): the ported order
(`load_cell_binary_chunk_cell` + `WorldStreamer::thread_loop`) with a `ChunkLoadHost` whose per-chunk load is
`iso_chunk_load::load_chunk` (the same function the Continue session runs), then `loadInWorldStreamerThread`.

Result (2026-12-08, Windows, save `2026-11-28_18-31-51`, after the integration of feat/cell-load): `OK chunkload: 164985
lines identical` (361 chunks). (Corrected: a first run, with a stand-in for `load_chunk`, failed on three lines: the
`Key.setKeyId(-1)` draw and two `IsoCompost` chunks; both are ported now, see "Item creation Rand draws" and the
`IsoCompost` reader in `chunk_save.rs`, class id 23.)
Fixed on the way: `IsoChunk.assignRoom` (ensureNotNull squares) now follows `IsoGridSquare.setRoomID` (links the room via
`getRoomByID`, which may draw `Rand`, and unsets `exterior`); `load_in_world_streamer_thread` takes `&mut IsoMetaGrid` and a
`Rand` closure. `pathfind`, `erosion`, `zombieai`, `cellload`, `cellload-edge` still OK after it.

Server vs single player (the harness is a dedicated server): reads of `GameServer.server` / `GameClient.client` reached
from `LoadChunk` and `loadInWorldStreamerThread` are listed in the probe's header. The ones that change printed state:
`Food.load` (server: `lastAged` -1 becomes the world age; `save_dump` prints that as `W`, so a food with -1 would differ in
SP mode; none in this window) and `IsoGridSquare.load` (`setIsSeen` only when neither; not printed). The probe flips
`GameServer.server` to false, so its outputs are the single-player branches. `CustomTileProps.lua` (sprite flags such as
`waterPiped`) runs on `OnServerStarted` and on SP `OnGameStart`, i.e. AFTER the first chunk load of a Continue; the probe
therefore runs first. Still UNKNOWN: the real game's `Rand` state at that point; `lockedHouses` (the server preset's 6 is
used; SP takes the save's sandbox); the world seed (worldgen of brand-new chunks uses the server's `DeadOxideOracle`).

`chunkload-edge` (20 15990, width 13: 117 brand-new chunks) FAILs at the first line, as expected while
`WorldGenChunk.generateChunks` is not ported: the original's `WorldGenChunk.generateChunks` sets
`blendingDoneFull`/`attachmentsState` and plants trees (275 objects in Java, 0 in the port).

## Item creation Rand draws in chunk loads (itemrand slice, 2026-12-08)

`InventoryItemFactory.CreateItem(short)` (the start of every `InventoryItem.loadItem` and of a weapon's saved parts) draws
`Rand`; the port now draws the same in chunk loads: `InventoryItemFactory::create_draws` (inventory_item_factory.rs),
reached through `ItemFactory::load_create_item` / `create_item_drawing` (defaults draw nothing; the chunk loads'
`RandItems` passes the load's `Rand`; vehicles, players and the inventory oracles keep the non-drawing default). Order as
in `Item.InstanceItem` + `createItemInternal`: the class branch (padlock key id; clothing palette + `Clothing`'s 3 colour
draws; `AlarmClock`/`AlarmClockClothing.randomizeAlarm`; `DeviceData.generatePresets` (one `Next(1000)` per in-range
channel of Emergency/Radio, + Amateur when two-way, + Military when high tier) + `setRandomChannel`;
`Moveable.ReadFromWorldSprite` flatpack colour (3 `Next(F,F)` for an `IsMoveAble` sprite-grid sprite without
`CustomItem`); `MapDefinitions.pickRandom`), `FluidContainer.readFromScript` (`getInitialAmount` twice, random fluid
pick), `OutfitRNG.setSeed(Rand.Next(MAX))`, `synchWithVisual`'s model index, then `item.id`, then a
`Moveables.<sprite>` type's `ReadFromWorldSprite`. Inputs from the game: `set_flatpack_sprites`, `set_radio_channels`,
`set_map_definitions` (0 = "Default", no draw, as on the oracle server).

Thread: `Item.InstanceItem` runs `initialiseItem` (the script's Lua `OnCreate`, which draws) only on the game, loader or
server main thread. The real game's chunk loads run on the "World Streamer" thread, so it never runs there; the
`chunkload` and `chunksave` probes now load on a worker thread (`ChunkSaveProbe.onStreamerThread`). Before, they ran on
the server main thread and the newspapers' OnCreate drew (264 vs 3 draws before the CombinationPadlock).
`ChunkSaveProbe` now seeds `RandStandard` with `java.util.Random(0)` (as `pz-dump chunksave`), so its key ids are fixed.

Measured (Windows, save 2026-11-28_18-31-51): `itemcreate` OK 5100 lines (every registry id, next() count and the drawn
id / key id / model index / palette / alarm / radio presets / map id, plus the server's radio channel lists);
`chunkload` OK 164985 lines; `chunksave` OK 122723 lines.
NOT PORTED: `ItemConfigurator.ConfigureItemOnCreate` randomizers (no vanilla item has an `ItemConfig`; such a script is an
`Err`); which preset a radio tunes to and which `MapDefinitions` id a map picks (the draws are made, the values not
modelled); the Lua `OnCreate` (never on the streamer thread). NOT WIRED: the Continue session's (`world_init_host`) radio
channel lists, so a radio item created by a real Continue's chunk load misses its preset draws there (UNKNOWN: the
session's `ZomboidRadio` state); the map definitions count of a real SP game (client Lua `LootMaps.Init`, UNKNOWN).
The oracle server's dynamic emergency channel takes a random frequency in 88000..108000 per start; every radio script's
range holds that band, so the draw counts do not depend on it.

## Format families measured (2026-12-08, Windows) — the site's "Reading the game's files"

`sh tools/measure_formats.sh` runs, for each of the 16 format families of `tools/gen_progress.mjs`, the oracle cases
(original Java vs the port, byte for byte) or real-file tests listed in the script, and writes `docs/formats_measure.json`
(gen_progress reads it: the area is `measured: true`). A family counts only if all of its checks pass on that run.
Result on Windows 11, the isolated profile's save `2026-11-28_18-31-51`: **16/16 families** (100%): 14/16 on the first run, then family 16 re-measured
after the Windows path fix (`FAMILIES="16" sh tools/measure_formats.sh`, branch `mods-windows`) and family 9 after the MSVC STL
port (`FAMILIES="9" sh tools/measure_formats.sh`, branch `models-windows`, all 16 of its cases OK); the other families keep the
first run's result.

| # | Family | Checks | Windows |
|---:|---|---|---|
| 1 | lotheader (with rooms) | `lotheaders` (1,037,796 lines) | OK |
| 2 | lotpack | `lotpack` | OK |
| 3 | texture packs (.pack) | `texturepacks` (NEW: `TexturePacksProbe`, port `zombie/file_system/texture_pack_device.rs`) | OK |
| 4 | tile definitions | `tiledefs`, `tilenames` (NEW) | OK |
| 5 | item scripts and blocks | `scriptparser`, `items` | OK |
| 6 | translations | `translator` | OK |
| 7 | map zones (objects.lua) | `zomboid-lua` test `objects_lua` (NEW), `mapzone` | OK |
| 8 | save: players.db | `chunksave` | OK |
| 9 | 3D models and animations | `txtmodels`, `xscene`, `animscene`, `xmodelscene`, `xmodels`, `animclips`, the five `fbx*`, the five `glb*` | OK (since 2026-12-08: the MSVC STL order of `jassimp64.dll` ported, see the Windows list above) |
| 10 | FMOD sound banks | `fmodbanks`, `fmodstrings`, `fmodevents`, `fmodsamples` | OK |
| 11 | fonts (.fnt) | `fonts` | OK (paths printed with `/`, see above) |
| 12 | recipe and vehicle scripts | `recipes`, `vehicles` | OK |
| 13 | other save files | `mapmeta`, `worlddictionary`, `sandbox`, `mapver`, `erosionini`, `gos`, `savemeta`, `visited`, `isoregion`, `animalzones`, `gametime` | OK |
| 14 | cell header tail | `lotheaders`, `pz-dump lotbytes` | OK |
| 15 | UI layout and UI textures | `xui`, `texturepacks` | OK |
| 16 | mod loading | `mods` | OK (the mod side's paths built as Windows' `java.io.File` builds them, see above) |

New this run:
- `texturepacks`: every `media/texturepacks/*.pack` (24 packs, versions 0 and 1) through the original
  `TexturePackDevice.initMetaData` (pages, sub-textures, `pngStart`), every page of the seven UI packs `GameWindow.init`
  loads decoded as `FileTask_LoadPackImage` decodes it (`new ImageData(stream, true)`: pixels and the PNGDecoder mask), and
  every `media/ui/**/*.png` (1,567 images in all): 67,459 lines identical. `texturepacks-all` decodes every page of every
  pack: 68,062 lines identical. Ported for it: the mask (`ImageData.from_png_mask`) and the animated-PNG case (the three
  APNGs of `media/ui/Progress` leave `data` null in the original, so `getData()` is a zeroed buffer; their frames: see "The loading
  screen's walking man").
- `tilenames`: 26,063 distinct tile names in the 4,065 Muldraugh headers, looked up in `IsoSpriteManager.namedMap` as
  `IsoCell.PlaceLot` does: 25,927 found, 136 missing in the original too; 26,064 lines identical.
- `pz-dump lotbytes .. "Muldraugh, KY"`: the port's LotHeader reader consumes 31,749,022 of 31,749,022 bytes, all 4,065
  files to the last byte (test `lotheaders_read_to_the_last_byte`).
- `objects_lua`: the real Lua 5.1 (mlua) runs `media/maps/Muldraugh, KY/objects.lua`; all 37,389 entries, 256,920
  top-level fields, equal the `zomboid_content::zones` value tree key by key.
Not measured: the families on Linux this time (the 2026-11-27 Linux run is listed above), mods' own files, and code
paths the installed files never reach.

## Menus, interface, settings: a measurement and `Core.loadOptions` (ui-area slice, 2026-12-09, Windows)

The site's area `ui` had `score: 0.2`, an author estimate. It is now measured by `sh tools/measure_ui.sh`
(results in `docs/ui_measure.json`, read by `tools/gen_progress.mjs`): a fixed list of 32 items of the original's
interface (states, screens, panels, settings files and the UI plumbing under them), each with the oracle cases that
prove it and the original code it stands for (`media/lua` files, `decompiled` classes, or single methods counted by
`tools/ui_code_lines.mjs`). An item is proven only if it has oracle cases and every one is identical on the run; the
score is the lines of original code of the proven items over the lines of all items (~127.6k lines; the world map
alone is ~30k). A proven item means its cases are identical in the scenarios they run, not every branch covered.
Result of this run (Windows, commit adeb0f9 + docs): 12 of 32 items proven, 18,936 of 127,492 lines = 14.9%
(items 1-4, 6-9, 12, 17-19; item 5 Bink fails on Windows, the other 19 have no oracle case).

New oracle `options` (`OptionsProbe` runs the original `new Core()` + `Core.loadOptions` on seven hand-written
`options.ini` files in `tests/options_cases/`: typical, a version-1 file with old save folders (`upgradeOptionValue`,
`handleNewSaveFolderFormat`), a broken file (`ConfigFile.read` false), multi-line controller GUIDs with a bad version,
an empty file, BOM + CRLF, and the two options with change callbacks): 2,293 lines identical (Windows). It compares the
return value, the "LightingFPS" stdout lines, the statics written (Core.width/height, PerformanceSettings,
MovingObjectUpdateScheduler, TextManager.currentCodeFont, JoypadManager.activeControllerGuids), every option value, the
rewritten `options.ini` byte for byte and the Saves folder listing. Port: `zombie/core/core_options.rs`
(`CoreOptions::load_options`, `LoadState`). NOT PORTED: `initOptionsINI` (the missing-file path: it touches GLFW and
copies the mods folder). The option change callbacks that run Lua events were not observed: UNKNOWN.

Windows baseline of the cases the items use: OK tislogo, gamestates, msstate, msmain, msstartup, msrender, menudraw,
menuinput, loadingqueue, gameloading, ingame, saveinfo, choosegameinfo, mods, fonts, translator, xui, texturepacks,
options; `luagame` OK on the measurement run. FAIL:
- `luagame` on an earlier run the same day, by 1 ulp (NewGameScreen `previewHeight` and a few more): the JVM picks a `PZMath.clamp` overload by
  `getMethods` order, which differs from run to run; the port calls the double one (measured on Linux), that Windows run
  picked the float one. So item 4 is proven only on runs where the JVM picks the double overload: flaky. The call lives in `exposed_boot.rs` (main session's slice): not changed here.
- `bink`: pz-dump fails on Windows, as noted earlier (UNKNOWN on Windows).

New case `menuscreens` (`MenuScreensProbe`, script `tests/menuscreens_script.txt`: clicks and keys on the real main
menu, dumps the draw list of marked frames). The original was measured: Options opens with 1,339 sprites and closes on
Escape; Mods (375 sprites) does not close on Escape, only on its Back button; the button at y 381 is TUTORIAL, SOLO is
at 433. Status 2026-12-10: the port passes it (`sh tools/oracle.sh menuscreens`: 2025 lines identical, Windows; the
script clicks SOLO, Escape back to the main menu, then MODS; OPTIONS stays out until `getPerformance()` exists). What
made it pass, each found as the Lua error that stopped a handler (the event's pcall swallows it):
- the Escape that closes New Game (frames 17-19): `ToggleEscapeMenu` needs `Core.isKey` (with `invalidBindingShiftCtrl`,
  GameKeyboard.isKeyDownRaw and Mouse.isButtonDownUICheck, whose right button `isRightDelay` stays NOT PORTED), the
  global `getCell` (null: this branch makes no IsoCell) and `UIManager.isModalVisible` (UIElement.isModalVisible);
- `UITextBox2.render` of a frameless box not doing text entry: text, placeholder, stencil of the inset rectangle.
  Still NOT PORTED there (an error if reached): keepCursorVisible and the cursor/selection of a focused box, the clear
  button, the highlight lines, `consoleHasFocus`;
- the Mods screen (frames 20-25): the globals `getMouseX`/`getMouseY` (Mouse.getXA/getYA), `UIManager.getUI` (a copy
  of `UI`: the menu Lua only walks it), `Core.getOptionModsEnabled`/`setOptionModsEnabled`,
  `Core.isModsPopupDone`/`setModsPopupDone`, `MapGroups.checkMapConflicts` (its engine port existed, the Lua binding
  did not) and `UIElement.DrawTextureScaledAspect`.
Goldens: `menuscreens.windows.sha256` is new; `msmain`, `msrender`, `tislogo` were refreshed (their outputs hold no
repo path); `msstartup`, `luagame` and `ingame` print the repo path, so their goldens hold for the main checkout only and
were left alone here. `tools/oracle.sh` (game_case): a scratch folder Windows keeps delete-pending (seen 2026-12-10 on
`pz-oracle-msstartup/version_blocked/version.txt` after two overlapping `measure_ui.sh` runs) no longer fails the case:
it runs in a fresh sibling `pz-oracle-<name>.<n>` and does not refresh the golden. UI area (`sh tools/measure_ui.sh`,
clean run): 12 of 32 items, 14.3% of the code, with item 3 down only by that folder; `msstartup` passed afterwards
(123 lines), so 13 of 32, about 15.0%, on the next run. Item 15 (credits) is checked by `menuscreens`.
The list below is what it needed before (kept for the history; the stencil items were ported earlier):
- `getPerformance()` exposed to Lua (PerformanceSettings in `exposed_table.rs`, main session's slice): MainOptions
  calls it while building.
- `zombie.core.opengl.GLState` (StencilMask/Test/Func/Op, ColorMask, AlphaFunc/Test) as queued TextureDraws, and
  `SpriteRenderer.glClear`: needed by `UIElement.setStencilRect`, `clearStencilRect`, `repaintStencilRect` (scrolling
  panels of NewGameScreen and the mods list). The port's TextureDraw has only GlDraw, GlEnable, GlDisable,
  GlBlendFuncSeparate.
- `UITextBox2.render` (text boxes of the options and new-game screens): NOT PORTED.
Joypads with no controller connected (the case the menus run headless): `JoypadButton.isDown` false, axes 0,
`JoypadAxis2d.isApplied` false, slot index outside -1..15 throws the JDK's ArrayIndexOutOfBoundsException text
(`exposed_client.rs`); `Keyboard.initKeyNames` exposed. `menudraw` and `menuinput` stay identical with these.

Menu screens, second pass (2026-12-10, branch `feat/ui-area`). `sh tools/oracle.sh menuscreens`: 45225 lines identical
(Windows); new case `menuload`: 3720 lines identical; `msmain`, `menuinput`, `saveinfo` stay identical. The script now:
- OPTIONS: the seven tabs and back (PerformanceSettings exposed, class 185: lock FPS, lighting FPS, fog, view cone;
  `setWaterQuality`/`setPuddlesQuality` stay NOT PORTED, they touch IsoWater/IsoPuddles); the key bindings tab, a binding's
  button and a key press (GameKeyboard class 186, `Keyboard.isKeyDown`). Headless, `glfwGetKey` with no window is a
  NullPointerException, so `isKeyDown` gives Lua nil (MethodCaller logs it) and ISDuplicateKeybindDialog cannot open
  there: the duplicate-binding dialog is UNKNOWN until measured with a window.
- SOLO: the five mode panels, NEXT on Challenges (the list), the first challenge, NEXT: `doChallenge`, then (one spawn
  region) CharacterCreationProfession: a profession, a good and a bad trait with ADD, RESET, BACK. Ported for it:
  `doChallenge`, Core `getGameMode`/`isChallenge`/`getChallengeID`, WorldGenParams (class 187), the definitions'
  `getTexture` (Texture.trygetTexture), `UIElement.DrawTextRight`, `ArrayList.remove(Object)`.
  `WorldGenUtils.generateSeed` is a PLACEHOLDER seed: the original's `new Random()` seeds from nanoTime (no oracle can
  compare it); the value only reaches MapSpawnSelect's hidden text box and WorldGenParams.
- MODS: nag panel, help, mod load order (AUTO, BACK), map order (disabled: no map mods), filter combo, enabled tickbox,
  favourites, BACK (acceptChanges: `checkMissingMods`/`checkMissingMaps` for empty lists, `saveModsFile` with
  ActiveModsFile.write, ScriptParser prettyPrintElements). With active mods both checks stay NOT PORTED (ChooseGameInfo
  and the mutable file system are not held by the Lua state). The mod list itself is empty in the probe (the game folder's
  `mods/examplemod` is not listed there): selecting a mod and ModMoreInfo are UNKNOWN.
- LOAD (`menuload`, `tests/menuload_script.txt`): a save seeded in the scratch cache (`file`/`mtime` lines, read by both
  drivers; UTC), the load screen (`getTextureFromSaveDir`, `getMapInfo` without active mods), DELETE then NO, CONFIG,
  BACK. PLAY (loading the game) is left out.
Blocked, left for later:
- The spawn region list is covered by the new-game flow below. The interactive map still needs UIWorldMapV3,
  WorldMapRenderer, ImagePyramid and the map data. Sandbox options and challenges with several regions are outside
  the menuscreens fixture.
- The avatar screen (CharacterCreationMain, NEXT on the profession screen) has a desktop body preview. See the
  preview's measured scope and remaining outfit initialization below.
- In-game panels and multiplayer screens are not part of this branch: they come in a later one.
Measure map (`tools/measure_ui.sh`): items 10 (options) and 11 (key bindings) and 31 (mods) are checked by
`menuscreens`, item 30 (load game) by `menuload`; 13 (new game) and 14 (character creation) are partial and unmapped.

## Wall cutaway, slice 1: `FBORenderCutaways` and the cutaway part of `IsoCell` (cutaway slice, 2026-12-10, Windows)

Ported (`zombie/iso/fbo_render_chunk/fbo_render_cutaways.rs`, `fbo_render_levels.rs`): `checkPlayerRoom`, `checkExteriorWalls`,
`checkSlopedSurfaces`, `checkOccludedRooms`, `checkOrphanStructures`, both `doCutawayVisitSquares`, `IsCutawaySquare`,
`isCutawayDueToPeeking` (garage door chain), `cutawayVisit`, `hasAnyCutawayWalls`, `invalidateChunk`, `IsCollapsibleBuildingSquare`,
`CalculatePointsOfInterest`, `CalculateBuildingsToCollapse`, `checkHiddenBuildingLevels`, the getters (`getCollapsedBuildings`,
`isBuildingCollapsed`, `CanBuildingSquareOccludePlayer`, `getFirstMultiLevelObject`, `isForceRenderSquare`,
`shouldHideElevatedFloor`, `shouldRenderBuildingSquare`, `isRoofRoomSquare`), `ChunkLevelsData` (`recreateLevel*`,
`clearPlayerCutawayFlags(2)`, `isAdjacentToRoom`, `hasRoomBelow`, `invalidateAll`, `removeFromWorld`), `OrphanStructures`,
`CutawayWall`, `SlopedSurface`; `IsoCell.SetCutawayRoomsForPlayer`, `GetBuildingsInFrontOfCharacter`,
`GetSquaresAroundPlayerSquare`; `IsoGridOcclusionData` (floors projected on a square); the `IsoGridSquare` player cutaway flags
and their 750 ms lock; the part of `FBORenderLevels` the cutaway touches (on-screen, dirty flags).
Entry point: `FboRenderCutaways::run_frame(&mut Env, &[chunk handles])`, the sequence of `FBORenderCell.renderTilesInternal`.

Measured: `sh tools/oracle.sh cutaway` (`CutawayProbe`, `ClockAgent`, `tests/cutaway_walk.txt`): the ORIGINAL classes inside the
booted oracle server over the `chunkload` window (19x19 chunks of the Continue save), per chunk level the exterior/all walls
(with occluded room ids), sloped surfaces, orphan structure bits, `adjacentChunkLoadedCounter` and the four edge flags; then 13
frames of a player walking around and through the two-storey house at 8034,11554 (streets on three sides, three ground-floor rooms,
the roof level, 100 ms re-frames inside the 750 ms lock): per frame the eight booleans of the renderer, points of interest,
buildings to collapse, cutaway room ids, every square with a cutaway flag (target, shown, lock time, flag at two clocks), the
walls in range (exterior, all with occluded-squares masks, sloped, orphan), and the render levels' dirty flags. 2752 lines
identical.
Conditions: tileScale 2, zoom 1.0, `fboRenderChunk` on, one player, not aiming, no joypad, offscreen 1920x1080 centred on the
player, `playerWindowPeekingRoomId` -1, fixed clock (`System.currentTimeMillis` inside `FBORenderCutaways` replaced by the
probe's value), visibility all false.
Not covered by the oracle (ported from the same Java, UNKNOWN until measured): aiming (the mouse point of interest, the second
point of interest of `shouldCutaway*`), peeking through a window (`playerWindowPeekingRoomId != -1`, `isCutawayDueToPeeking`),
garage doors, sloped surfaces in range (the window has none the walk reaches), visible squares (`isCouldSee`/`isCanSee`) and
several players.
PLACEHOLDERS: square visibility is the caller's `Visibility` (the native lighting is not ported); the renderer's "square has light
info" test in `prepareChunksForUpdating` is taken as true; `IsoGridOcclusionData` is recomputed per call (the original caches it
until `SquareChanged`), and its building set keeps discovery order where the original's `THashSet` iterates by identity hash (the
probe's walk keeps one building in front of the player, so the order cannot matter there).
Not ported: `LineDrawer` debug drawing, `ChunkLevelData.debugRender`, the object pools, everything else of `FBORenderCell`.

## World rendering: the wall cutaway mask choice (2026-12-10, Windows 11)

Ported literally (`zombie/iso/iso_grid_square_cutaway.rs`, a module of IsoGridSquare methods): the choice that
`IsoGridSquare.DoCutawayShader` and `DoCutawayShaderSprite` make before they draw, as pure functions that return what the
original would have handed to `SpriteRenderer.setCutawayTexture` (`do_cutaway_shader` -> `CutawayPass`: texture of
wallcutaways.png / windowframe_cutaways.png / _2 / _3, source rectangle, depth preset, `WallShaderTexRender`, the outline flag, the
`DoCutawayShaderAttached` arguments), plus `hasCutawayCapableWallNorth/West` and `calculateCutawayOutlineAlpha`. The five
per-square cutaway flags (self, N, S, W, E) are plain inputs. Kept as in the original: the one `tex2` shared by the N and W
pass of an NW call (a W pass without a window frame of its own keeps the N pass's frame texture), the SE pass's attached call
with 66x226, the dead branches of `DoCutawayShaderSprite`, and its unguarded `Integer.parseInt` (a `location_community_medical*` or
`walls_exterior_roofs*` name that does not end in an int returns `Err(NumberFormatException ...)`, as does `Core.tileScale == 0`
(ArithmeticException)).

- Measured: `sh tools/oracle.sh cutawaymask` -> `OK   cutawaymask: 195580 lines identical`. The probe (`CutawayMaskProbe.java`) runs the ORIGINAL `DoCutawayShader`,
  `DoCutawayShaderSprite`, the private `hasCutawayCapableWallNorth/West` and `calculateCutawayOutlineAlpha` from the jar, with the
  real tile definitions loaded (IsoWorld.init's sequence) and real `IsoGridSquare` objects whose neighbours are set with
  `setAdjacentSquare`. Only the bytes of those two methods are rewritten (java.lang.classfile): the GL layer
  (`SpriteRenderer.setCutawayTexture/2`, `setExtraWallShaderParams`, `TileDepthMapManager.getTextureForPreset`,
  `renderWallTileOnly`, `DoCutawayShaderAttached`, `IndieGL.bindShader`) logs its arguments, `Texture.getSharedTexture` answers stub
  textures (a good id, id -1, or null), and `PerformanceSettings.fboRenderChunk`, `FBORenderCell.lowestCutawayObjectN/W`,
  `renderWindowFrameOutline` and `Core.tileScale` are inputs. The Rust printer (`pz-dump-cutawaymask.rs`) prints the same lines.
  Covered: every value of the five flags {0..3}^5 x all 32 neighbour-capability combinations for the NW and SE calls of the
  shader and for the NW (plain and WallSE sprite) and SE calls of the sprite version; every real (GarageDoor, CutawayHint,
  WindowShape) combination of the vanilla tile definitions with every door/window boolean per direction, fboRenderChunk off, on
  with the lowest-object gate true and false, with and without `renderWindowFrameOutline`; synthetic hints and shapes (0, 20, 21,
  22, -1, "abc", " 7 ", "", ...) added to the alias map; all 16 combinations of loaded textures for N, W, NW, SE, S; the real sprites
  named in the offset table and synthetic names (NumberFormatException cases) for the sprite version; texture sizes, offsets and
  both `Core.tileScale`; the capability tests over every pair of real sprite kinds (and IsoDoor/IsoThumpable garage door
  variants) and null; `calculateCutawayOutlineAlpha` for a window on the asked edge, on the other edge and none.
- Not covered by `cutawaymask` (ported from the Java text only): the upstream gates `is_cutaway_nw/n/w` and `circle_stencil_*`
  (`DoWallLighting*`, `calculateWallAlphaAndCircleStencilEdge/Corner`).
- Not ported: the GL drawing itself, the vertex lighting colours (`getVertLight`, `WallShaper.col`), the blacked-out building fade
  (`FBORenderCell.isBlackedOutBuildingSquare`), `DoCutawayShaderAttached`'s body, the debug-option gates, the `IsoWindow`
  render-info lookup behind `calculateCutawayOutlineAlpha` (the caller passes the window's `targetAlpha`), and the choice of the
  five flags (`FBORenderCell`, another slice).

Also fixed on the way: `IsoGridSquare::get_garage_door` ignored an `IsoThumpable` garage door (`IsoDoor.getGarageDoorIndex` takes either class); the E section of the case found it.

## Process note: parallel slices (2026-12-10)

Oracle cases now live one per file (`tools/oracle.d/<NNNN>-<case>.sh`, `crates/zomboid-engine/src/bin/pz-dump/cases/<case>.rs`),
so branches that add cases no longer edit the same lines; save-based probes extend `tests/original_probe/SaveProbeBase.java`.
After the split the full `oracle.sh` gave the same OK set and the same golden hashes as before (feat/infra-split report).
`exposed_table.rs` does NOT regenerate byte-identically from `tools/gen_lua_expose.py` (it was spliced from macOS, Linux and
Windows measurements, and the macOS one no longer exists): extend it through `tools/lua_expose_classes.d/`. The supervised
flow (Haiku maps, Sonnet ports, the oracle gates the review, slices by Java package) is described in `CLAUDE.md`, "Parallel work".

## World rendering: the wall cutaway drawn by the client, slice 3 (2026-12-10, Windows 11)

What the Rust client now draws: the walls that the original cuts down to a stub so the player shows. Per frame for player 0
(`zomboid-scene::cutaway_view::CutawayView`, called from `Gfx::draw_player_sample` before the chunks are drawn) the engine's
`FboRenderCutaways::run_frame` runs over a private copy of the scene's chunks around the player (radius 4 chunks, 2 on screen,
`fbo_render_chunk` fixed true, client frame clock), the squares with a cutaway flag are collected, and each wall object of such a
square is run through `do_cutaway_shader` (the dispatch of `FBORenderCell.renderMinusFloor_DoorOrWall`: WallSE / NW / W / N,
circle-stencil gates) to get its passes (mask texture, rectangle, depth preset, `WallShaderTexRender`, attached rectangle). In
`world_depth.rs` (both the resident-page path and the atlas path) the wall's quad is replaced by one quad per pass, clipped as
`GenericSpriteRenderState.render` clips it (sprite rect ∩ cutaway rect ∩ the 128x256 depth tile, LeftOnly x <= 63, RightOnly x >=
63), and `world_fbo.wgsl` (`cut_mask`) applies CircleStencil.frag (non-outline mode: discard where mask.r == 0, rgb *= m.r, a *= m.a,
+0.75 m.b, a = max(a, m.b m.a, m.g m.a), rgb -= m.g) or CutawayAttached.frag for the object's attached sprites (mode bit 256), reading
`media/wallcutaways.png` / `windowframe_cutaways{,_2,_3}.png` uploaded once as a 4-layer texture. Depth keeps the wall's own preset
logic; seams are not drawn for cut walls (the original does not for CircleStencil walls). Only chunks whose cut walls changed are
rebuilt (resident-page mode rebuilds just those chunks' tiles from the already resident pages, no re-staging).
`ZOMBOID_NO_CUTAWAY=1` keeps the walls whole (before-shot).

- Measured: the squares flagged for player 0 at 8032.5 11551.5 z0 (frame `nw_behind`) equal, square for square and flag for flag, the
  engine's oracle-proven `pz-dump cutaway` output (`cargo test -p zomboid-scene --test cutaway_view`, the expected list is copied from
  that output).
- Measured against the original (2026-12-10 17:50, Windows 11, supervisor): the original 42.21 loaded the save `2026-11-28_18-31-51`
  with Continue in the isolated profile (log: `World seed: DENQfGylOSqCkdbr`, WorldDictionary read from `profile/Saves/Sandbox/2026-11-28_18-31-51`),
  window 1280x720, default zoom, night, player at the save's 8036.52 11561.73 z0, survival guide and info panel closed:
  `screenshots/cutaway/game_save_original.png`. The Rust windowed client on the same save, same window size:
  `screenshots/cutaway/janela_rust_recorte.png`. `zomboid-ctl imgdiff .. game_save_original.png janela_rust_recorte.png 330 60 850 500`
  gives mean luma diff 33.18 with the best shift at 0,0: same camera, same zoom, same house. By eye: in both the kitchen's two
  camera-facing walls are cut down to the stub, the player stands visible on the red-brown tile floor, and the long east siding
  wall of the next room stays up. Differences: (1) the port still draws the DOORS of the cut walls (the front door of the kitchen
  and the door right of the fridge) where the original cuts them away with them: the door masks (`bHasDoorN/W`, rect y 904) are
  not reached because the placeholder visibility passes no door/window flags; (2) everything the original leaves dark (unseen,
  unlit squares, roofs of the next house drawn at night) is lit in the port: lighting/visibility are not ported. The diff value is
  dominated by (2).
- Corrected 2026-12-10: the first "original reference" (`screenshots/cutaway/game_ref_original.png`, a copy of
  `screenshots/cutaway_game_load.png`) is NOT of this save. The launch passed `-cachedir=C:\Program Files (x86)\...` unquoted, the
  game cut it at the space and used `C:\Program` as its cache dir, found no save there and started a NEW GAME (log:
  `isNewGame = true`, `World seed: ZwxYQwysZOAxPElg`), a different house. The port's interior is the save's:
  `cargo test -p zomboid-scene --test save_player_objects` checks that the client scene loads, square for square, the sprite names
  the ORIGINAL `IsoChunk.LoadChunk` reads (`chunkload` oracle output: kitchen floor `floors_interior_tilesandwood_01_32`, fridge
  `appliances_refrigeration_01_8`, walls `walls_interior_house_04_5`...), confirmed by the correct reference above.
- PLACEHOLDER: `isCouldSee/isCanSee` (native lighting thread, not ported). With the player inside a room the squares of that room
  and the room-less squares within 6 tiles on the player's level count as seen, no line of sight; outdoors nothing is seen (the oracle's
  answer). Consequences: doors and windows never get a mask rectangle of their own (bHasDoor/bHasWindow false), rooms behind an open
  door do not cut, fences are cut only within 6 tiles indoors. The outline pass (`renderWindowFrameOutline`, window-frame alpha)
  is not drawn. Vertex lighting colours of cut walls (`getVertLight`, `WallShaper.col`) are not ported. The forward vector is the
  character's heading (`cos/sin` of the model angle). `IsoThumpable` windows are not considered when choosing the window-frame
  mask. On-screen chunks are the 5x5 around the player, not the exact camera frustum. The view is rebuilt when the player changes
  chunk or a chunk in the window changes revision (81 chunks x levels cloned: a stutter on chunk change, UNKNOWN cost).

## Character appearance preview (2026-12-10, Windows)

The installed Lua still owns the profession and appearance screens. The desktop host consumes a `UI3DModel`
draw at the original widget's position in the menu's sprite list. It renders the descriptor's body mesh and skin
from the local installation in a fixed idle pose, then caches unchanged preview images. The direction buttons use
the existing `IsoDirections` rotations. The desktop preview loads base skin names only when enabled. The headless
Lua probe keeps its original uninitialized ModelManager conditions.

Verified:
- The real-Lua MenuSession test `profession_next_queues_avatar_and_skin_picker_updates_it` clicks NEXT from the
  profession screen at 1280×720 and observes a queued model. It invokes the installed skin picker and turn-right
  callbacks and checks that the next frames queue a different skin and direction.
- The WGPU test `headless_menu_human_skin_changes_are_visible` renders both installed `MaleBody01` and
  `MaleBody05` at 256×420. Each produces visible pixels and the two pixel buffers differ. The test also renders
  visible pixels from the installed `FemaleBody01` mesh and texture at the same viewport size.
- Existing `menuscreens` fixture: 45,225 lines byte-identical at 1280×720 with the new Rust code.
- `menucharacter` diagnostic follows SOLO → Challenges → profession → appearance. On the final 1280×720 frame,
  Java logged a null model in AnimatedModel.updateInternal and queued 31 draws; Rust queued 431. The diagnostic
  remains opt-in and has no matching golden hash.

The first slice stopped at `ResourceLocation.of` while applying the initial outfit. See the follow-up below for
the outfit, hair and beard support measured after that change. Camera (2026-12-19): the preview no longer fits the
mesh into the client's isometric projection; it uses `AnimatedModel.UIModelCamera.Begin` literally
(`character_renderer.rs::ui_camera_rows`: ortho of `sizeV = (isometric ? 22 : 25) - zoom` scaled by sqrt(2048) with
x mirrored, `rotate(PI/6, X) * rotate(angle + PI/4, Y)` when isometric else `rotate(angle, Y)`, then the offset
`(xOffset, yOffset or -0.45/-0.5, 0)` of UI3DModel.Drawer.init), with the angle AnimationPlayer.getRenderedAngle gives
after `SetForceDir` (`getDirection(x, y) + PI/2`). The appearance screen (`setIsometric(false)`, `setZoom(-3)`) now
shows the whole character from the front, filling the panel; `setFacePreview` (zoom 14, yOffset -0.85) frames the
head. Not compared with a screenshot of the real screen: the lighting (one diffuse term + ambient), the idle
animation's frame and the pixels remain UNKNOWN.
The spawn flow is outside these tests.

### Hair, beard and clothing controls (2026-12-10, Windows)

The installed Lua assembles the initial outfit through `ResourceLocation.of`, the body location registry,
`instanceItem`, and `SurvivorDesc`'s worn slots. Item choices and mesh/texture metadata come from the installed
scripts and ClothingItem assets. The menu passes chosen hair and beard meshes, color, worn clothing tint and
texture selections to the desktop preview. It uses the existing skinned equipment and body-layer compositor,
including texture-only garments, and caches by the visible appearance. Body skin initialization is still
desktop-only; the Java headless menu probe has no initialized AnimatedModel instance.

Verified:
- `profession_next_queues_avatar_and_appearance_controls_update_it` clicks NEXT at 1280×720, checks the
  initial outfit, then invokes the installed appearance callbacks for body, skin, rotation, haircut, beard,
  hair color, and garment removal. The next queued model reflects the changes.
- The three headless menu GPU tests include the real MenuSession's initial clothed overlay and pixel differences
  for hair, beard, garment and garment texture choice. The independent asset test uses a 300×460 avatar target.
- `menuscreens`, rerun with the rebased Rust build against the original Java dump, remains byte-identical
  (45,225 lines). The split `menucharacter` diagnostic agrees through frame 29; frames 30 and 31 have 31 draws
  in headless Java and 721 in Rust. Full appearance-screen parity remains UNKNOWN.

The start screen subset uses installed vanilla outfit assets. Worn items (2026-12-19): `SurvivorDesc.setWornItem`
now runs `WornItems.setItem` literally over the descriptor's list (`exposed_boot.rs::menu_worn_set_item`, group
"Human"): the item at the same location goes unless the location is multi-item, every item at a location exclusive
with it goes (`BodyLocations.lua`'s `setExclusive`: a skirt takes trousers and shorts off), the same item worn
elsewhere is removed, and the new one is inserted before the first item whose location comes later in the group.
Before, only the same location was replaced, so a random outfit could show shorts over a long skirt. Test:
`menu_session::a_long_skirt_takes_the_trousers_off_the_descriptor` (the installed Lua and items). Body stubble
overlays, hat-specific hair variations and decal controls have not been verified end to end.

### Spawn region and new-game avatar (2026-12-10, Windows)

The installed MapSpawnSelect lists regions from the installed maps and their spawnpoints Lua files.
The installed CharacterCreationProfession.initWorld callback selects a square from that region,
using the chosen profession with the original unemployed fallback. The desktop client streams around
that square and builds the local player with the selected descriptor, traits and resolved appearance.
New save directories are made under the menu cache. The existing saved-player path still reads
players.db when opening a saved character.

UNKNOWN: Java parity for the full route, initial-room relocation, save/reload of a newly created
character, and custom maps. The spawn screen lays out its map panel like the original (see below).
Clothing uses the installed visual layers.

### New player UI and initial state (2026-12-12, Windows)

The desktop client enables the existing live HUD for a newly selected character. I toggles the Lua inventory,
Escape closes it, Up/Down select rendered rows and Left/Right switch between the player and loot pages.
H toggles health and M toggles the minimap. The new-game trace uses a separate cache. It does not export a save.
UNKNOWN: live HUD pixel parity and controller input (no oracle).

Spawn screen map. The original `MapSpawnSelect` never loads a `thumb.png`: it fills `mapPanel` (a UIWorldMapV3) with
`MapUtils.initDirectoryMapData` (worldmap-forest.xml, worldmap.xml, `endDirectoryData`, `addImages`: pyramid.zip and
forest.pyramid.zip) or `addImagePyramid(info.spawnSelectImagePyramid)` (Muldraugh), and `hasSomethingToDisplay()`
(`getDataCount() + getImagesCount() > 0`) decides the layout. Ported (`world_map/ui_world_map.rs`,
`lua/exposed_world_map.rs`, from `WorldMap.addData/addImages/addImagePyramid/clearData/clearImages/endDirectoryData`):
the lists of data files and pyramids with the original's existence checks and de-duplication, so the real Lua lays the
panel out for Muldraugh and the other regions. Trace result: `--new-game-trace` passes the spawn screen check
(`hasSomethingToDisplay`, width > 0, an image) and ends at a controllable player at Rosewood.

Spawn screen map drawn from the image pyramid (2026-12-19, 42.23, branch feat/worldmap-pyramid). Ported:
`zombie.worldMap.ImagePyramid` (`world_map/image_pyramid.rs`: pyramid.txt, the zip's tiles, the request numbers,
the loading queue, `calculateRequiredTiles` and the lower-resolution fallback), `WorldMapImages` and its cache
(`world_map_images.rs`), the view half of `WorldMapRenderer` (`world_map_renderer.rs`: `calcMatrices`, the camera ray,
`uiToWorld`/`worldToUI`, `zoomAt`, `centerOn`, `moveView`, `setZoom`, `resetView`, `transitionTo`, `updateView`) and of
its `Drawer` (`calcVisiblePyramidTiles` through `rasterize.rs`, `renderImagePyramid`, `paintAreasOutsideBounds`,
`renderWorldBounds`, the drop shadow), JOML's `Matrix4f` (`org/joml/matrix4f.rs`) and the UIWorldMapV3 Lua API that
MapSpawnSelect calls (`setBoundsInSquares`, `getImagePyramidWidthInSquares`, `resetView`, `centerOn`, `zoomAt`,
`setZoom`, `transitionTo`, `uiToWorldX/Y`, `worldToUIX/Y`...). `UIWorldMap.render` (`exposed_ui.rs::world_map_render`)
issues the original's order: stencil, background colour, `updateView`, the pyramid tiles, the areas outside the bounds,
the world bounds, then the element's children. The CPU reference rasterizer (`ui_raster.rs`) and the GPU path
(`ui_gpu.rs`) gained untextured quads with four corners and four colours (the drop shadow's triangles, rotated
lines) and `@zip@/<zip>!/<entry>` texture paths. The old ISImage thumbnail PLACEHOLDER is gone.
Measured: `sh tools/oracle.sh worldmapview` (WorldMapViewProbe runs the original WorldMapRenderer and ImagePyramid
headless over Muldraugh's spawnSelectImagePyramid.zip: the matrices, uiToWorld/worldToUI round trips, zoomAt,
transitionTo, resetView, the visible tiles per zoom and the required/lower-res tiles) is byte-identical (580 lines,
Windows). One fact found on the way: `getZoom`'s `adj` is a double from `Math.log`/`Math.pow`, which HotSpot's
intrinsics round differently from the ported fdlibm in the last bit (see `fdlibm`); both sides print it as the float
`getZoom` uses.
Seen, not measured against the real game: `zomboid-client .. --menu --shot` (CPU and `--gpu`, 1280 x 720, Apocalypse,
NEXT) shows Muldraugh's pyramid at the region's zoom, and a double click (`resetView`) the whole Knox Country map with
its border and shadow (`screenshots/spawnmap_cpu.png`, `spawnmap_gpu.png`, `spawnmap_reset_gpu.png` of the worktree).
Not ported: the vector map data (`worldmap.xml` via `WorldMapData`, used by maps without a spawn pyramid: those show
only the background), the isometric view's slerp, the symbols and the mouse-over highlight of spawn regions drawn by
`WorldMapRenderer` (MapSpawnSelect draws its own markers in Lua). Pyramid tiles stay in the GPU texture cache (no
eviction yet). Pixel parity with a screenshot of the real spawn screen: UNKNOWN.

XP of a new character. Measured: `sh tools/oracle.sh playerstart` (PlayerStartProbe in the original headless server:
`SurvivorDesc.setProfessionSkills` then `IsoGameCharacter.applyTraits`) prints for Unemployed, Carpenter with Handy,
Weak and Cook, and Doctor with Fit and Strong every perk's level, XP and descriptor boost; the Rust port
(`LocalPlayer::initialize_starting_perks`) is byte-identical (18 lines). `LevelPerk` events, nutrition
(`applyWeightFromTraits`) and the granted recipes are not dispatched: UNKNOWN.

Starting items. Measured: the same case runs the original Lua `SpawnItems.OnNewGame` through the OnNewGame event
(single-player, ordinary map, fixed `Rand` and `RandLua` seeds) for 800 characters (Doctor with Speed Demon and Cook
on open ground, Park Ranger with Hiker and Hunter inside a building whose key id the probe pins) and compares each
inventory: type, name, item id, `lockedBy`, key id and the key ring contents, plus the next draw of both generators.
Ported literally into `inventory/runtime/spawn_items.rs`: the ID card or passport (`ZombRand(100) < 1`), the Speed
Demon ticket, badge and pager, `nameAfterDescriptor`, the special key ring (`GenerateSpecialKeyRing` with both tables),
`createKeyRing` (name, 40% chance of a `Base.Key1` with the building's key) and `ItemCodeOnCreate.onCreateIDCard*`
(run inside the factory before the item id is drawn). Last run: 4196 identical lines, including passports, tickets
and special key rings. Items whose OnCreate is another function still return `not ported`.
`sh tools/oracle.sh playerinventory` (66 lines) covers the inventory operations. The desktop client calls
`on_new_game` with the sim `rng` (the original's `Rand` is not seeded the same way, so the sequence is UNKNOWN).
PLACEHOLDER/UNKNOWN: `SandboxVars.StarterKit`, the Darkwallow Lake, Bunker and Ranch grants, a DogTag already in the
inventory, the multiplayer `SpawnItems` option, known-trait order of the menu versus `getKnownTraits`, inventory
copies of outfit layers.

The `newgamesave` oracle on Windows now prints `OK   newgamesave: 33 lines identical` for a synthetic
`Clothing.saveWithSize` item with a sprite, nonzero dirt, blood, wetness and last-update fields, one cotton patch,
and an `ItemVisual` with base texture 2. The loaded-inventory writer accepts this clothing subtype. The menu's
actual clothing, other starting items, and full character blob remain UNKNOWN by oracle. Patch keys that collide in the Java HashMap's iteration buckets are rejected by the writer because the
loaded view does not retain their insertion order.

`RUSTC_WRAPPER="" sh tools/oracle.sh newgamesave` prints `OK   newgamesave: 35 lines identical`
(2026-12-13, Windows). The new line constructs a fresh local `IsoPlayer` in Rust with the same descriptor,
visual and position as the original's freshly constructed player and compares its complete 2,917-byte
`IsoPlayer.save` blob. This measures the constructor defaults before the menu's spawn, starting perks and
inventory callbacks; it does not measure the actual menu character.

`RUSTC_WRAPPER="" sh tools/oracle.sh newgamesave` now prints `OK   newgamesave: 34 lines identical` (2026-12-13,
Windows). The added line compares the complete `DictionaryData.saveToByteBuffer` result after
`parseInfoLoadList` assigns IDs to a synthetic five-item `HashMap` with two modules, one modded item and one
obsolete item. The real item-script list, entities and erosion names are measured below; XUI registrations remain UNKNOWN.

`RUSTC_WRAPPER="" sh tools/oracle.sh dictionaryscripts` prints `OK   dictionaryscripts: 4 lines identical`
(2026-12-13, Windows): the installed vanilla `ScriptManager.Load` fills the original item load list with 5,092
items, and the Rust `ScriptManager` plus `DictionaryData.parseInfoLoadList` writes the same 110,054-byte
`WorldDictionary.bin` subset, byte for byte. The 219-entity registration extends it to 114,674 bytes,
and the separate 46-name erosion registration writes the same 860 bytes. Their combined dictionary is
115,385 bytes, also byte-identical.

The whole `WorldDictionary.init` for a new world is now in the same case (2026-12-13, Windows):
`RUSTC_WRAPPER="" sh tools/oracle.sh dictionaryscripts` prints `OK   dictionaryscripts: 7 lines identical`. The probe
runs the ORIGINAL `WorldDictionary.init` over the installed scripts and prints its `WorldDictionary.bin` in hex
(121,521 bytes) and the length and sha256 of `WorldDictionaryReadable.lua` (953,513 bytes) and of
`WorldDictionaryLog.lua`; the Rust `init_new_game` writes the same three files, byte for byte. The 6,136 bytes the
partial dictionary lacked are the two script registers: `SpriteConfigs` (211 entity scripts with a `SpriteConfig`
component) and `SpriteOverlayConfigs` (7), each entry a sha256-based `VersionHash` (`getVersion` of the config:
owner name, validity, faces, layers, rows, tiles; overlay styles in HashMap order) in the HashMap order of the
register's load list. Measured empty in the original's own init: the `Generic` string register (XuiManager layouts
and FluidFilterScript names) and `ContextMenuConfigs` (no script calls `registerScript` for them); the Rust side
registers nothing there, which is PLACEHOLDER only for the case that XuiScript or FluidFilterScript get ported and
start to register. The log's two wall-clock times (the `-- Time:` comment and the info record's `timeStamp`) are
replaced by `T` on both sides before hashing, so the log is compared exactly apart from the clock; Rust takes the
time as a parameter (the client passes the local time) and appends, as the original's `FileWriter(f, true)` does.
Only a fresh dictionary is covered (a loaded one also logs reinstated, obsolete, removed and changed entries).
The client's new-game save now calls this full init.

Controllable new-game player (2026-12-13, Windows, client trace rather than an original-game oracle): `zomboid-client .. --new-game-trace --cachedir <dir>`
drives the installed menus headless (Solo, first preset, Rosewood, Unemployed + Slow Reader, a female character, Play,
loading click-through) and hands the menu's `WorldStart` to `--player-trace`. Measured: square 8078.5 11547.5 z1 (a
Rosewood spawnpoints.lua point), Kate Trace, female, FemaleBody01, 5 clothing layers, 35 bones; idle → walk 1.70 tiles
west → run into a wall (`collided=true`) → turn 45° → idle, needs moodles updated. A new game's save folder now receives `map_ver.bin`, `WorldDictionary.bin` (121,521 bytes with the full init below; 115,385 when this note was written),
`map_meta.bin`, `map_t.bin`, `id_manager_data.bin`, a `players.db` local row, and generated map chunks. The
new-game trace in a fresh scratch cachedir wrote 81 chunks, moved Kate Trace to (8075.245605, 11546.319336, 1),
and reopened that directory through `--save`; Continue read 81 saved chunks and recovered Kate Trace, female,
`base:unemployed`, one trait, skin `FemaleBody01` and hair `kate_hair_longbraid02` at those exact coordinates.
The second fresh scratch trace produced the same position and 81 saved chunks; Continue reported `clothing=0, worn=0`
although the menu preview had five clothing layers. This is a client round trip, not an oracle of the complete
original save.
The scratch output measured `map_ver.bin` 330 bytes (the menu's full map list), `WorldDictionary.bin` 115,385,
`map_meta.bin` 3,154,286 after the exit rewrite (3,135,880 initially), `map_t.bin` 163,
`id_manager_data.bin` 41, `players.db` 16,384, and 81 chunk files.
The initial row contains the selected descriptor, human visual and Slow Reader trait; the exit writer updates the
row's saved position, ported stats, body damage, traits, XP, nutrition and fitness, then rewrites the meta grid.
UNKNOWN by original-file oracle: the menu-selected player's full blob, the actual map metadata
and time bytes, and the exit update. PLACEHOLDER/NOT PORTED: starting inventory and worn clothing (see the newgamedress entries), climate
state, item/world mutations after entry, and other original new-save files. Continued clothing appearance was
measured as missing (zero layers). The `--persist-worldgen` path writes generated chunks, but no claim is made for
the original's full save/exit sequence.
The original's route was not measured for comparison (UNKNOWN: same square for the same seed, initial-room relocation).

### Visibility half of Lighting64.dll: ported (`lightingvis` oracle)

- Code: `crates/zomboid-engine/src/zombie/iso/lighting_native.rs` (the DLL's own square copy and the vision pass) and `lighting_jni.rs` (the per-square feed of `LightingJNI.updateChunk`). Case: `pz-dump lightingvis`, probe `tests/original_probe/LightingVisProbe.java` (the ORIGINAL `LightingJNI` + `Lighting64.dll` headless: `stateBeginUpdate`, `playerSet`, `updateChunk`, `stateEndUpdate`, then `DoLightingUpdateNew`; no GL needed, the DLL imports only KERNEL32).
- MEASURED: the Rust `Q` lines (`vis` byte: bit0 seen, bit1 canSee, bit2 couldSee; squares within 12 tiles of the player, z 0..3) are byte-identical to the original DLL's for every position of `tests/cutaway_walk.txt` (14913 lines, chunk window of the `chunkload`/`cutaway` cases, save 2026-11-28_18-31-51). Conditions: player look from the walk file, perception distance 3.5, fatigue 0, cone (144-180)/180, light update 0, one visibility pass per position.
- Functions read from the disassembly: update pass 0x180009c30 (z ascending; per level rows 0..H/2-1 then H-1 down to H/2; LOS cache of 200x200x32 bytes cleared when the player's floor position changes), per square 0x1800041a0, lineClearCached 0x18000de50, testVisionAdjacent 0x1800060e0, diagonal 0x1800046b0, object TestVision 0x180003310, squareSet 0x180015b50.
- Rule (0x1800041a0): `dot` of the unit look vector and the unit vector player->square centre; dot = -1 for the player's own square and for squares closer than `(1-fatigue)*perceptionDistance`; LOS blocked = result 3 of lineClearCached. `dot > cone`: couldSee = not blocked, canSee = 0, seen stays; `dot <= cone`: not blocked sets seen, canSee and couldSee, blocked clears canSee/couldSee and keeps seen. Seen persists between updates of the same square (the published byte is kept; it starts from the saved `vis` bit of the chunk for a square never processed).
- UNKNOWN / PLACEHOLDER: door curtains (`HasCurtains` on doors) are not fed (no curtain); the three passes of the original probe are collapsed into one `update` (the result was identical for this walk); the dirty/publish double buffering and the visible-room set are kept only as far as the flags need; the player inputs of `CutawayView` are the live ones only when `set_vision` is called (see below). `LightingJNI.ForcedVis` (canSee for the squares in front of the player) is applied in `LightingVisibility`, ported from the Java text only.
- Plugged into the cutaway: `zomboid-scene` `CutawayView` now uses `LightingVisibility` instead of the room-radius `ApproxVisible`; the engine cutaway oracles (`cutaway`, `cutawaymask`) keep `NothingVisible` (the headless server has no lighting).
- Player inputs (`LightingJNI.updatePlayer`: PROVEN, oracle `lightingvis`, `OK lightingvis: 17706 lines identical`): `lighting_jni::update_player` ports `calculateVisionCone` (stateful `visionConeLerp` 0.033 / `lumaInvertedLerp` 0.1 per call, `getLumaInverted` from the cached light of the player's square and the square in front), `getEffectiveFatigue` (`max(0, fatigue-0.6)*2.5`), `getDetectionRange` (Deaf 2.0 else 3.5, KeenHearing +3, HardOfHearing -1, hearing multiplier, minus fatigue, minus intoxication*0.01), the look vector (vehicle: reverse, rotated by PI) and the `playerSet` flags. Ten player states (`tests/lighting_vis_players.txt`: day, dusk, night, night vision, EagleEyed, tired, exhausted+drunk, panic+deaf, keen+hard of hearing, short sighted indoors) print `S` lines (what the DLL receives) and the `Q` squares around the player, byte-identical to the original. `CutawayView::set_vision` feeds the live character; without it the probe constants (3.5 / 0 / 144 degrees) remain.
- PLACEHOLDER in the live feed (client): the cached light of the player's square and of the square ahead (`lightInfo[]`) is the climate's day light for both (the per-square light is not ported, so `getLumaInverted` sees the same value there); worn vision/hearing modifiers are 1.0 (clothing not wired); no vehicle; the look angle is the model's heading (not `getLookAngleRadians` with twist/aim); `isInARoom` is whether the square has a room (the world region `isPlayerRoom` is not modelled). The DLL stores `ghost` (+0x27) and `shortSighted` (+0x28) but no read of them was found in the decoded vision/colour functions: UNKNOWN whether they matter.
- Colour half, measured only (no port yet; probe `tests/original_probe/LightingColorProbe.java`, scenarios `tests/lighting_color_scenarios.txt`, no oracle case registered because the Rust side does not exist): the 43-int `getSquareLighting` array of the squares around the player after 3 frames of the original feed. Facts: the render settings given to `stateEndFrame` (rmod/gmod/bmod, ambient, night, view distance, sky light) did NOT change the array in 6 scenarios (day/dusk/night, room/street): the ambient is applied by the shader, not by the library. Without lights `colour` and the 8 corner colours stay 0 / -16777216 (alpha only) and `lightLevel` 0. `darkMulti` (x100000) takes the values 0, 50000, 66666, 75000 and 100000 (fractions k/(k+1) of a count) and `targetDarkMulti` 0 or 100000: it is a function of the visibility/occlusion pass, not of the clock. One `addLight` (radius 8, colour 1.0/0.9/0.7, 5 tiles from the player) gives colours such as 5862015 (= 0x59.. B<<16|G<<8|R) and a light count of 1 on the lit squares. The first frame after a position change still shows vis 0 / darkMulti 50000 (the pass has not published yet).
- Not ported (next slices): per-square colours and `darkMulti` (0x180003970 colour, 0x180004010 corner colours, 0x180007c40/7a70/9600 light propagation, 0x180008650 exterior/room flood), the Java light feed (`addLight`/`addRoomLight`/`addTempLight`/`updateTorch`) and the client darkness rendering. Tooling note: Ghidra headless could not start in this session (OSGi cache lock denied in `%APPDATA%\ghidra`), so the colour functions have to be read from the gdb/objdump disassembly dump.

### Colour half of Lighting64.dll: ported (`lightingcolor` oracle)

- Code: `crates/zomboid-engine/src/zombie/iso/lighting_colour.rs` (the pass of `0x180009c30` after the vision loops: `0x180008650` sky and light floods, then per square `0x180003970`, `0x180004010`, `0x1800090d0`, `0x180009370`, `0x180009950`), the colour inputs of `LightingJNI.updateChunk` in `lighting_jni::feed_colour_inputs` (8 vision-unblocked bits, canGoUp/Down, open air, light transmission of curtains, closed doors 0.15 and barricades) and the vision `target` in `lighting_native`. Case: `pz-dump lightingcolor`, probe `tests/original_probe/LightingColorProbe.java`, scenarios `tests/lighting_color_scenarios.txt` (10: day/dusk/night rooms and street, a lamp, two coloured lamps, three with a nonzero sky light).
- MEASURED: `getSquareLighting` after three frames (flags, colour, darkMulti, target, light level, 8 corner colours, the light list) of the squares around the player, byte-identical to the original (`tools/oracle.sh lightingcolor`). The published bank is the second pass (pass 0 has no lights; `stateEndUpdate` of frame 1 registers them); the probe reuses one output array, so the ints past the lights of a square keep the previous square's values (the case emulates that).
- MEASURED: darkMulti = (own target + the targets of brighter, seen W/N/E/S neighbours) / count; the globals rmod/gmod/bmod do not enter `3970`; light entries carry the colour unattenuated and the per-square colour uses `1 - dist/radius`.
- The player of the probe matches with day light strength 0 and light info 0 for the squares under and in front of the player (inferred from the match, not measured on its own).
- Room lights (`0x180001cf0`, called by `0x18000eda0` before the point lights; feat/room-lights, 2026-12-12): MEASURED by the same oracle with eight new scenarios (`R x y z w h active` = `LightingJNI.addRoomLight`: on at night, on by day, off, seen from the street, three overlapping rects, with a lamp, with a nonzero sky, on the roof level): 3962 lines byte-identical. The DLL writes, on every square of the rectangle that lies in the window (the rectangle widened by 7 must touch it), ONE entry at distance 0 with id = the room light's id, radius 7, the constant colour 0x01D1D8E5 (bytes r=0xE5 g=0xD8 b=0xD1, flag 1) and the position of THAT square (not the light's); each such square then seeds the flood like a point light, so the light leaks through doors and windows by the usual transmission filters. Found by the oracle, not by the decompile: the flood seeds are scanned y-major (the chunk's square array is `y + x * 8` and `0x180008650` walks the index `u` as `(u >> 3) + (u & 7) * 8`), which decides the ties between equal distances (the old x-major order matched only because the probe had one seed per light).
- Torches (`0x180007c40`): ported on 2026-12-25, not yet compared; see "The light of vehicles and flashlights".
- NOT PORTED / UNKNOWN: `addTempLight` (life counter; `colour_pass` has no temp lights), the per-square room-light mask of `0x180002140` (a byte array the colour and vision passes never read), the partially dirty paths and the bank swap (only the fully dirty pass is modelled), door curtains (not in the engine), the order of the unordered sky seed set (assumed irrelevant: one sky colour).

### Room lights and placed lamps in the client (feat/room-lights, 2026-12-12, Windows)

- Code: `zombie/iso/lighting_lights.rs` (`LightingJNI.checkLights`, ported from the Java text: ONLY the library half it feeds is proven, by `lightingcolor`), `cutaway_view::set_light_power`, `lighting::ClimateLight.power` / `power_grid_exists` (`IsoWorld.isHydroPowerOn`: world age in days since begin <= ElecShutModifier, TimeSinceApo and ElecShut read from the save's `map_sand.bin`).
- Room lights: a room gets `IsoRoomLight`s (one per rect, `IsoRoom.createLights`) when a loaded square of it has a light switch (`hasLightSwitches`: a loaded `IsoLightSwitch` that lights the room, or a `MetaObject` of type 7); active = `RoomDef.lightsActive` (from `map_meta.bin`) and the grid power. Without the grid a room needs a switch with a generator's electricity (2026-12-24, NOT RUN).
- Lamps: `IsoLightSwitch` objects with a `lightR` sprite (radius 8 from a save, 10 from the map loader, `LightRadius` overrides; `canSwitchLight`, the `streetlight` night rule) and plain objects with `lightR/G/B` (active when the grid exists and the square is in a building, or street light at night: approximation of `isObjectPowered`). Converted as `checkLights` does (`min(radius, 20)`, `clamp(rgb * 2)`).
- MEASURED against the original at night (`screenshots/cutaway/game_save_original.png`, save `2026-11-28_18-31-51`, copy of the save, player 8036.52 11561.73 z0, 1280x720, `--real-player --time-of-day 23`, `DEADOXIDE_GPU_PAGE_MIB=4096`): the kitchen is lit by its room light as in the original (`screenshots/lighting/rooms_t23.png`). Region 330 60 850 500: mean luma original 70.48 (70.40 earlier measure), previous night shot 28.42, now 61.21; `zomboid-ctl imgdiff` mean|luma diff| 14.89 at shift 0,0 (day `--time-of-day 12`, `rooms_t12.png`: luma 67.42, diff 11.46). The outdoors at 23:00 is darker than the original's (grass mean rgb 41/33/23 against 63/56/31): the original's clock was not recorded, so the gap is not attributed.
- PLACEHOLDER / UNKNOWN: `addTempLight`, `isFascia`, fire/fireplace/television/thumpable light sources, the order of the cell's room-light and lamppost lists (decides ties only), no oracle for the world feed itself (the original needs a live cell), the red/blue order of `sky_bytes` still UNVERIFIED (the outdoor shots give R > B in both images, which a grass tile cannot separate).

## Drawing the ported light in the desktop client (feat/lighting-shader, 2026-12-12, Windows)

What changed: the client draws per-vertex light colours in the chunk FBO raster, as the original does, instead of a global tint.

- Engine: `zombie/core/opengl/render_settings.rs` ports `RenderSettings.PlayerRenderSettings.updateRenderSettings` (shipped branch: weather shader present, `isExterior` forced) and `GameTime.getSkyLightLevel`, the `sky` argument of `colour_pass`. Unit tests with hand-computed values (5). No oracle: the Java needs a live `ClimateManager`/`IsoPlayer`.
- Scene: `cutaway_view` now feeds `feed_colour_inputs` with that sky, runs `colour_pass` (no global lights) and publishes a per-square `SquareLight` map (`LightMap`, keyed by real level) the way `JNILighting.updateFBORenderChunk` reads the 43 ints of `getSquareLighting`; chunks whose squares changed are reported (`take_light_changed`) so only those are rebuilt.
- Client `lighting.rs`: `tile_colours` gives the four corner colours of a tile. Floors: `FBORenderCell.renderFloor` -> `FloorShaperDeDiamond` (`getVertLight(0..3)` rotated, `lerpABGR`), attached floor sprites `FloorShaperAttachedSprites` (direct corners). Walls: `IsoGridSquare.DoWallLightingN/W` (`vl0/1/4/5`, `vl0/3/4/7`, the 1.045/0.955 edge factor, `WallShaperWhole`). Everything else: one flat `lightInfo` colour (`IsoObject.prepareToRender`, `colorToABGR` truncation). `world_fbo.wgsl` multiplies `texture * vertex colour`; the chunk composite keeps only the screen pass `screen.frag` `screenWorld` (desaturation by `DesaturationVal`, `desaturate(.,0.1)`, `contrast(.,1.2)`). `--no-light` keeps the old unlit path (its global proxy tint included) so old screenshots stay reproducible.
- Measured (the four oracles stay byte-identical, run after the change on Windows): `lightingcolor` 2165 lines, `lightingvis` 17706, `cutaway` 2752, `cutawaymask` 195580; `cargo test --release -p zomboid-scene` (all pass); `lighting` client tests (6) and `render_settings` (5).
- Measured against the original (night, `screenshots/cutaway/game_save_original.png`, save `2026-11-28_18-31-51`, player 8036.52 11561.73 z0, 1280x720): the Rust shot with `--real-player --save <scratch copy>` and the same camera (`screenshots/lighting/rust_save_*.png`; `DEADOXIDE_GPU_PAGE_MIB=4096` is needed for the resident pages of this cell). `zomboid-ctl imgdiff .. game_save_original.png <shot> 330 60 850 500` (region without the HUD), mean luma of that region in brackets: original (70.40); before, `--no-light --time-of-day 12`: 31.16 (84.76); lit, `--time-of-day 12`: 15.76 (60.13); lit, `--time-of-day 23`: 41.69 (28.42). The original was captured at night, but its kitchen is lit by the room light (an electric light, not ported), so the unlit-by-lamp port is darker than the original at 23:00 and the day shot is closer in luma. Do not read the 15.76 as day matching night: by eye, the unseen squares go black and the seen ones follow the sky/vision as in the original, and the room light is the missing piece.
- PLACEHOLDER / UNKNOWN (not drawn or approximated): no global lights at all (lamps, torches, room lights/`IsoLightSource`, vehicle lights, `addTempLight`, lightning, flares: `colour_pass` receives an empty list); `unlit`, `customColor`, `tintMod`, `forceAmbient` of `IsoObject` are not applied; the NW wall is one approximate quad (the original draws two half quads); wall attached/overlay sprites and door leaves are lit by their depth kind (wall or flat), not by their own shaper; water floors use the DeDiamond shaper (`FloorShaperDiamond` not separated); the blacked-out building fade; the screen shader grain (`0.0003`) is omitted; characters, zombies and the HUD do not go through the screen pass or any lighting; the non-FBO direct draw path stays unlit; `NightDarkness` defaults to 3 in the windowed client (the shot reads it from `map_sand.bin`); night vision, last stand, lightning/flare terms of `RenderSettings` are not read; `ambient`/`desaturation` of `RenderSettings` come from the live `ClimateManager` and are not diffed against the original.
- UNVERIFIED: `lighting_colour::sky_bytes` reads byte 0 of the sky int as the red channel while `getSkyLightLevel` packs blue in byte 0; the `lightingcolor` oracle passes with it (its three sky scenarios), so it is kept, but at dusk a red/blue swap is possible. Not measured separately.
- Build note for this host: the `proc-macro2` build script probe fails here (rustc temp dirs under the probe cannot be removed: os error 145); building with `RUSTC_STAGE=1` skips the probe and is harmless to the result.

## Vision memory and the view-cone shadow (feat/vision-memory, 2026-12-13, Windows)

What the original does (read from `decompiled/` and the DLL oracles; the original game was NOT launched):

- Seen memory: `Lighting64.dll` 0x1800041a0 keeps bit 0 of the square's flag byte (`seen = was_seen || in view`), so what was seen stays seen whatever the player looks at; the target dark is 1.0 for a seen square and 0 for a never-seen one (`darkMulti` then averages with seen neighbours: k/(k+1) fractions, the soft border). A seen square that is not in view is NOT dimmed by the library (MEASURED: lightingcolor flags 1 / 5 have dark = target = 1.0 for every ambient value). The byte is saved: `IsoGridSquare.save` writes `vis` (bit per local player, only when not client/server), `load` feeds it back through `setIsSeen`, and `LightingJNI.updateChunk` hands it to the library. `WorldMapVisited` is a separate map-UI memory, not this one.
- Cone edge and the shadow behind it: `FBORenderCell.renderTilesInternal` calls `VisibilityPolygon2.renderMain` (default `Visibility.UseNew`): shadow triangles (outside the cone, and 70 tiles behind every wall run and solid square in view) rendered into a depth target, then one black quad of alpha `0.022 * viewConeOpacity` (option default 3 = 0.066) blended where it passes the world depth test (`visibilityBlur.frag`). There is no other darkening of seen-but-not-visible squares in the Java or the shaders (UNKNOWN only in that the original window was not run for a screenshot).

What the Rust port did wrong: `CutawayView::update` rebuilt the library state from scratch whenever the player's square or look changed (flags lost, so only the current cone was ever "seen"), and drew no polygon shadow.

Now: `CutawayView` keeps one `LightingState` per window and only re-runs the pass on a look/position change; a session-wide seen set also survives window rebuilds; `Scene::remember_seen` writes bit 0 into the chunks' `SquareSave.vis` (resident and parked chunks, only squares that have a save record), so the byte is what `save_to_buffer`/the native export writes when a chunk is saved and what `feed_square` reads when it comes back. The client does not write a chunk just because a square was seen (the original does not mark it modified either; UNKNOWN whether the original saves an otherwise unchanged chunk). Geometry port: `zombie/vispoly/visibility_polygon2.rs` (`ChunkLevelData.recreate`, `calculateVisibilityPolygonNew`, `addViewShadow`, `addLineShadow`, `addSquareShadow`); client `vision_shadow.rs/.wgsl` draws it after the translucent floors.

- PROVEN: oracle `lightingmemory` (`tools/oracle.d/1740-lightingmemory.sh`, `tests/vision_memory_walk.txt`, nine poses with turn-aways, DLL state carried over, flags + darkMulti + target + 8 corner colours): `OK lightingmemory: 1844 lines identical`; `lightingvis` 17706, `lightingcolor` 3962, `cutaway` 2752, `cutawaymask` 195580 still identical.
- Unit-tested only (independent values, NOT oracle-proven): the polygon geometry, the persistence of the flags (`lighting_native` tests), the depth/projection helpers. UNKNOWN: the shadow's pixels against the original.
- PLACEHOLDER: shadow polygons use a full-resolution depth target (original: half resolution), are drawn after the translucent floors (original: inside the translucent loop of the player's level), the window is the chunk map (19x19 at 1920x1080 and up) since 2026-12-26, the vehicle reverse look flip and `isDirty` zoom term are not modelled, the saved `vis` byte is not flushed unless the chunk is exported for another reason.

## The character's model lights (ModelInstance.updateLights, main, 2026-12-19, Windows)

What the original does (read from `decompiled-42.23/`; the original game was NOT launched): `ModelInstance.PlayerData.updateLights` (once per frame per player and model) takes the four lower vertex colours of the character's square, interpolated at (x%1, y%1) (mixed with the square above when z frac > 0.2), as the target ambient, and steps the current ambient towards it by (target - cur) / (10 * multiplier). It fades five frame lights (signum / (60 * multiplier)) chosen from the square's `ResultLight`s: a room light (flag 1) moves to the character one level up, at 0.7 times its colour, while the room still has it (`IsoRoom.findRoomLightByID`). A torch (flag 2) is skipped when its id is the player's own (pi*4+1..pi*4+4). The player's own flashlight goes in slot 2 when at most three lights reach the square. Lights 3 and 4 are ambient * 1.7 / 4 at +-2 tiles, radius 5000, when the square is outside or in a room. `Shader.startCharacter` hands them to `basicEffect.frag` through `setLight` (direction in model space, colour * clamp(1 - dist/rad)) and `setAmbient(ambient * 0.45)`. The fragment shader sums the five diffuse terms plus the ambient, each channel capped at 1. The UI previews (`AnimatedModel.DoRender`, UI3DModel) never get `setAmbient`/`setLights`, so they use a white ambient, `outside` true, and lights 3/4 at the origin +-2.

- PROVEN: oracle `modellights` (`tools/oracle.d/1790-modellights.sh`, probe `tests/original_probe/ModelLightsProbe.java` running the original `ModelInstance.PlayerData.updateLights` by reflection, `tests/model_lights_scenarios.txt`, 12 scenarios: street by day at multipliers 1/2/0.5, room lamp, room light kept then removed, other players' torches and the player's own, the flashlight, five lights, stairs mixes with the square above, roof): `OK modellights: 306 lines identical` (ambient and the five effect lights per frame). Code: `zombie/core/skinnedmodel/model/model_instance.rs`.
- Unit-tested only (hand-computed values, NOT oracle-proven: these values go to the GPU): `zombie/core/skinnedmodel/shader/shader.rs` (`Shader.setLight`, `character_lights` = `startCharacter`'s light part, `ui_model_lights` = `AnimatedModel.DoRender` without lights).
- Client: the local player and every zombie drawn that frame run `updateLights` once per drawn frame (`main.rs` `update_model_lights`, one `PlayerData` per zombie, as player 0's view; a zombie that leaves the view starts again from `bNeverDone`) from the cutaway's `LightMap`. `SquareLight` now also decodes `lightsCount` and the first four lights of the 43 ints; the fifth light's colour is not in them. `IsoRoom.roomLights` ids come from the light feed (`LightFeed.room_of`), and outside/room from `Scene::square_outside_room`. `character.wgsl` follows `basicEffect.frag`'s lighting. The creation-screen avatar uses `ui_model_lights`.
- The other lighting oracles stay byte-identical after the change (Windows, 2026-12-19): `lightingcolor` 3962 lines, `lightingvis` 17706, `lightingmemory` 1844, `cutaway` 2752, `cutawaymask` 195580; `cargo test --release -p zomboid-client` (85) and `-p zomboid-scene --lib` (81) pass, the menu avatar tests with `--include-ignored` (3) pass.
- Shots (not compared with the original): `screenshots/lighting/model_lights_t23.png`, `model_lights_t12.png` (save `2026-11-28_18-31-51` scratch copy, `--real-player`, 1280x720).
- UNKNOWN: the character's pixels against the original (never measured), in game and in the creation screen (the old approximation, 0.45 + 0.55 * diffuse from the camera, was not measured either).
- Torch strength: `IsoPlayer.getTorchStrength` / `getActiveLightItem` (`PlayerInventory::torch_strength`), `InventoryItem.canEmitLight` / `isEmittingLight` and the item's `lightStrength` (`Item.InstanceItem`). Unit test: `torch_strength_needs_an_active_light_in_hand` (a torch like 42.23's `Base.Torch`, `LightStrength = 2.0`). In a game started from the menu it is the light the session's Lua put in the hands or on the body and turned on (`MenuSession::active_light_items`, 2026-12-25, not run). Without a session it is still 0: `validate_hand_item` does not let the client equip a torch (only `Base.BlowTorch` among drainables).
- After the zombie and torch changes (Windows, 2026-12-19): `itemcreate` 5101 lines, `items` 5093, `playerinventory` 66, `inventory` 15519, `invbytes` 11232 and `modellights` 306 stay byte-identical; engine lib tests 348, client 85, scene 81 pass.
- Shader inputs other than the lights: `HueChange` is 0 for characters in the original too (`ModelInstance.hue` is set only for world items; clothing hue goes through `ModelInstanceTextureCreator`). `TintColour` is baked into the texture by the client (`tint_texture`; same product, 8-bit rounding).
- PLACEHOLDER:
  - the multiplier is 0.8 * min(60 * frame seconds, 5): `FPSTracking.frameStep`'s instant FPS, with `GameTime.multiplier`, bias and perObject at 1;
  - the `AttachedItems` loop of `getActiveLightItem` (a torch on the belt) runs only in a game started from the menu;
  - `Alpha` (`IsoGameCharacter.getAlpha(playerIndex)`, the fade of characters out of view) is 1;
  - `DebugOptions nolighting` is not read;
  - worn clothes with a tint, hue, masks or a texture composition are still refused by `EquipmentLoader::load_worn` (`ModelInstanceTextureCreator` not ported).

## The loading screen's walking man (feat/loading-anim, 2026-12-13, Windows)

What the original does (read from `decompiled/`; the original game was NOT launched): `GameLoadingState.renderProgressIndicator` asks
`AnimatedTextures.getTexture("media/ui/Progress/MaleWalk2.png")` (`MaleSprint06.png` when `SandboxOptions.lore.speed` is 1, `MaleDoor.png` while converting a
world), draws it 196 px wide above the text at alpha 0.66, fading out in 200 ms after the click. The file is an APNG: `ImageData(InputStream, boolean)` decodes
every frame with `PNGDecoder.decodeFrame` into a full 256x256 composited frame (the composite so far copied, the frame's rectangle decoded over it, an OVER blend
with float math when `blendOp` is 1, then the dispose op: none copies the frame into the composite, background clears its rectangle, previous leaves it).
`AnimatedTexture.render` draws frame `frameNumber` and then picks the next one from `System.currentTimeMillis()`.

Ported: `zombie/core/textures/animated_texture.rs` (AnimatedTexture, AnimatedTextureID, AnimatedTextureIDFrame, AnimatedTextures), the APNG frames in
`image_data.rs` (`ImageData.frames`, `ApngFrame`), the host in `zombie/lua/loading_host.rs` (`animated_texture`, `render_animated_texture` through
`SpriteRenderer.renderi`, `zombie_speed` from the session's `SandboxOptions` `ZombieLore.Speed`, default 2 before the instance exists), and the window client's
`menu.rs` (`upload_animated`: the frames' pixels into the rasterizer's `ImageCache` after each session frame, as the TextureIDs' `glTexImage2D` does).
The wall clock is a value the caller passes (`now_ms`), the session's clock in the client.

PROVEN: oracle `animatedtexture` (`tools/oracle.d/1750-animatedtexture.sh`, `AnimatedTextureProbe` + `AnimatedTextureAgent`). The original `ImageData` decode and the
original `AnimatedTexture.render` over a fixed sequence of 45 render times (gaps 0 to 2500 ms, frame wrap-around) for `MaleWalk2.png`, `MaleSprint06.png`, `MaleDoor.png`
and three synthetic APNGs (5x3 RGBA, four frames with every dispose op and both blend ops; delay 3/100, delay 0 and a zero denominator): width, height, frame count,
each frame's fcTL fields and the CRC32 of its whole RGBA buffer, then the texture each render draws and `frameNumber` after it. NOT covered by the oracle: the GL
upload (`TextureID`, needs the render thread: the probe's `AnimatedTextureAgent` replaces the GL draw of `Texture.render` by a log line and `System.currentTimeMillis`
inside `AnimatedTexture` by the probe's clock, the probe builds the frames' `Texture` objects without GL), the asset loader's threads, the pixels the window shows.

PLACEHOLDER / UNKNOWN: (1) the original loads the APNG on a file-system thread, so `isReady()` is false for the first frames of the loading screen and the man appears a
moment later; the port decodes the file at the first call (frames ready at once). UNKNOWN how long the original waits. (2) The error texture the original draws when
the asset is not ready or a frame is missing is not drawn. (3) A zero `duration` (numerator times frames times 1000/denominator under 1) loops for ever in the original;
the port keeps the time as it is. (4) The pixels on screen are bilinear over the frame's own 256x256 texture through `ui_raster`; compared with the game's screenshot of the
loading screen: UNKNOWN (no pixel comparison made). (5) The loading screen still freezes 1 to 4 s on some main-thread preload stages of the window client (DesktopPlayer,
Lua inventory, mirror scene, combat); not touched here, the man stops while they run.


New character's clothing and starting items in the save (2026-12-13, Windows): `IsoGameCharacter.Dressup` is ported on the live item arena
(`inventory/runtime/dress_up.rs`: `WornItems.setFromItemVisuals` = `CreateItem` + `ItemVisual.copyFrom` + `synchWithVisual`, then
`addItemsToItemContainer` = condition minus 3 per hole + `AddItem`), and `IsoPlayer.save` can write a live inventory (`player_inventory_blob`,
`IsoPlayer::save_with`): `ItemContainer.save` bytes, each worn item's saved index, both hands' saved and container indexes.
`RUSTC_WRAPPER="" sh tools/oracle.sh newgamedress` printed `OK   newgamedress: 200 lines identical` (2026-12-13): the ORIGINAL (`NewGameDressProbe`, a booted
server) dresses 40 descriptors (the menu's default outfit: belt, T-shirt, trousers, socks, trainers; a cap every 4th, reading glasses every 5th; both
genders; unemployed and doctor) through `IsoGameCharacter.Dressup`, runs `OnNewGame` (SpawnItems.lua), and saves the container; the port dresses the same
visuals (the probe writes them to its scratch folder) and runs `SpawnItems.OnNewGame` on the same seeded generator: container bytes, worn indexes, hand
indexes and the next draws equal. Not covered by that case: the rest of the `IsoPlayer.save` blob around the inventory for the real menu character
(UNKNOWN), starting items beyond SpawnItems.OnNewGame (StarterKit bag, map-specific grants: PLACEHOLDER), a bag or non-Clothing worn item (`Err`).
Client: the new character's outfit lives in its own arena (`DesktopPlayer.new_outfit`) because the live equipment cannot wear general clothing yet
(PLACEHOLDER; it would draw twice with the avatar). `new_game_save::write_player` joins the outfit's groups and the live inventory's (types must be
disjoint, else `Err`; the worn slots of the live equipment together with outfit slots are an `Err` too) and now also runs right after the player is made,
so the file holds the starting items from the start. `zomboid-client .. --new-game-trace`: `NEW GAME ... clothing=5`, then after Continue
`CONTINUE ... clothing=5 worn=5` (before this change `clothing=0 worn=0`). Not done: the rest of `WorldDictionary.init` (sprite and context-menu script registers, readable and log
files; 115,385 of the original's 121,521 bytes) remains UNKNOWN/NOT PORTED.

## In-game UI pieces (branch feat/ingame-ui, 2026-12-14)

The imitations of the original's in-game UI are being replaced by the original's own code. State:

- **Mouse cursor**: `zombie.input.Mouse.initCustomCursor` / `renderCursorTexture` ported in `crates/zomboid-client/src/cursor.rs`.
  `media/ui/cursor_white.png` is the window's cursor (winit `CustomCursor`, hotspot 1,1, as `Cursor`'s `flipImages`
  hotspot), so the OS arrow is gone; `lockCursorToWindow` hides the OS cursor, confines it (`Display.updateMouseCursor`
  GLFW modes) and draws the same image in software. UNKNOWN / not proven: the image's orientation and colours against the
  original (a native cursor has no oracle); `blankCursor` is loaded by the original and never used.
- **Clock**: `zombie.ui.Clock` ported literally (`zombie/ui/clock.rs`: render, renderDisplay, digits, date, temperature).
  `sh tools/oracle.sh clock` (probe `ClockDrawProbe`): `OK clock: 283 lines identical`, run 2026-12-14 00:06-00:10, before
  the game updated to 42.23 (golden `tests/golden/engine/clock.windows.sha256` is that 42.21 hash). It covers nine clock
  states: sizes 1/2, 12/24 h, digital and analogue, alarm set/ringing, with and without `clockPlayer` temperature.
  Not covered: `Clock.resize`'s search for the worn watch (the host does it: `hud_bridge::ingame_status`, worn
  AlarmClock/AlarmClockClothing in the player's equipment), `onMouseDown`, `ClimateManager` (PLACEHOLDER: the outdoor
  `getTemperature()`, not `getAirTemperatureForCharacter`'s room and vehicle branches). The clock appears only with a
  worn watch (the old always-on widget was wrong). Drawn on the GPU UI path (`ui_gpu.rs`, transparent layer) on the
  `--menu` path, and by `clock_overlay.rs` on the direct `--save` path (default clock options there: PLACEHOLDER).
- **Pause menu**: the imitation (`draw_pause_menu`, `pause_menu_layout`, its hit-testing, and the invented SAVE button) is
  deleted. ESC and the mouse now reach the original `MainScreen.lua` (`ToggleEscapeMenu`, `ISUIHandler.setVisibleAllUI`)
  through the menu session in the world phase (`session_ui::SessionInput`). Ported for it from 42.21:
  `UIManager.setVisibleAllUI`, `LuaManager.setGameSpeed`, `GameTime.isGamePaused` and the state of
  `SpeedControls.SetCurrentGameSpeed` (speed, speed before pause, music state PauseMenu/InGame; the buttons are not
  ported: the HUD's speed strip stays PLACEHOLDER). Only on the `--menu`/Continue path: the direct `--save` path has no
  menu session, so ESC does nothing there. Not run against the original yet (no oracle for this flow).
- **Left rail** (`ISEquippedItem.lua`): NOT done. `draw_left_rail` and its hit-testing in `zomboid-ui` are still the
  imitation. Needs the Lua UI runtime of the inventory (`getPlayerInventory`, `getPlayerLoot`, `getPlayerInfoPanel`) plus
  `IsoGameCharacter.getSafety`, `getMoveableMode`, `getOptionSidebarSize` and others ported.
- Tests changed because they encoded the imitation: `zomboid-ui` `lib.rs` `hud_renders_watch_moodles_hotbar_and_left_rail`
  (no longer expects the clock text "09:30"/"09/07"/"22.4°C"), the pause-menu block of the HUD click test (RESUME/OPTIONS/
  SAVE/QUIT TO DESKTOP, the hidden "QUIT" marker, `pause_menu_layout` hit-tests) is removed, and the options test opens the
  options screen directly instead of through the pause menu.
- 42.21 vs 42.23 (diff of the decompiled Java): `Clock`, `Mouse`, `SpeedControls` (except a Tutorial check) identical;
  `UIElement`, `UIManager` differ only in code the port does not use (`LastStand` checks, `addFirst`); `GameTime`,
  `Core` changed elsewhere (not in the methods used).

## randomizedWorld: the story objects and the zone story pick (feat/randomized-world, 2026-12-19, Windows)

`zombie.randomizedWorld` (146 story classes: RandomizedWorldBase, 34 RB, 9 RBTS table stories, 32 RDS, 23 RVS, 41 RZS, their five bases, the ranch
base; about 16k lines) in `crates/zomboid-engine/src/zombie/randomized_world/`. Before this the client logged about 130
`not ported: new randomizedWorld.*` lines at world start (IsoWorld.init making every story) and the old `stories.rs` was a
regex-extracted table with its own invented `eligible_stories` filter (removed: no caller, no oracle).

Oracle: `sh tools/oracle.sh randomizedworld` → `OK   randomizedworld: 2241 lines identical` (and `OK   worldinit: 9222 lines
identical` after the IsoWorldInit change). Inside the booted original server (`server_case`), `RandomizedWorldProbe` prints the
classes the server's own IsoWorld.init put in its three lists; every instance field (reflection, RandomizedWorldBase down to the
class) of fresh objects of those classes, of RBBasic and its 31 dead survivor stories, and of RandomizedWorldBase; the statics;
`getMinZoneWidth/Height` of the 23 vehicle stories; for 22 `time` scenarios (nights 0-364, times of day across 7:00, TimeSinceApo
1/2/4/13, four sandbox settings of MaximumLooted / DaysUntilMaximumLooted / MaximumRatIndex / DaysUntilMaximumRatIndex)
`isTimeValid(false)` and `getChance()` of all 128 objects, `getCurrentRatIndex`, `getCurrentLootedChance()`; three
`initAllRBMapChance` runs (its static total is never reset, the port keeps that); and 37 zones through
`RandomizedZoneStoryBase.isValidForStory` (seeded `Rand`, a cell with no chunk, `GameServer.server` false): always-do stories
(Baseball, Duke, JackieJaye, MusicFest, MusicFestStage, FrankHemingway, KirstyKormick, SirTwiggy), weighted picks with one
candidate (Sexy Time, Hog Wild), the candidate sets and totals of many-candidate zones (Forest, Beach, Lake at 2x2 to 40x40, with a
40-day world), the hourLastSeen / haveConstruction / force gates, the seven ZoneStoryChance values, a second call on a picked zone
(checkCanSpawnStory with no chunk loaded), negative coordinates, the draw count after each call.

Ported (each fn's doc names its Java member):
- `constructors.rs`, generated by `tools/gen_randomized_world.py` from the decompiled Java: one fn per class running `new X()`
  in order (parent part, field initializers in declaration order, constructor body). The four bases' fields are typed
  (`story.rs`); a subclass's own fields (item lists, `deadSurvivorsStory`, the table stories' `rooms`...) are explicit
  `JavaValue`s. RVSUtilityVehicle's `params` (a nested `Params` holder) is only its class name: PLACEHOLDER, its fields are
  not modelled.
- `registry.rs`: IsoWorld's randomizedBuildingList / randomizedVehicleStoryList / randomizedZoneList / rbBasic /
  randomizedWorldBase and the static totals and maps; `getRandomizedZoneStoryByName`, `getRandomizedVehicleStoryByName`,
  `initAllRBMapChance`, the shared weighted `getRandomStory`. `IsoWorldInit::init` fills it (`world_init.rs`) and the
  session host (`world_init_host.rs`) no longer reports the constructors or `RBBasic.getUniqueRDSSpawned` as not ported.
- `story.rs`: `isTimeValid`, `getChance` (the Rat Infested / Trashed weights), `isAlwaysDo`, `getMinZoneWidth/Height`.
  `SandboxOptions::get_current_rat_index` / `get_current_looted_chance` (null square).
- `zone_story.rs`: `isValidForStory`, `initAllRZSMapChance`, `isValid` (water squares, zone types, size), `doRandomStory`,
  `checkCanSpawnStory`, over a `ZoneStoryWorld` (squares, loaded chunks, world age, ZoneStoryChance). `Zone` got
  `picked_x/y_for_zone_story` and `picked_rz_story` (an index into the zone list).

PLACEHOLDER, measured: the chance maps (`rbMap`, `rzsMap`, `rvsMap`, RBBasic's `rdsMap`) are `HashMap`s keyed by story
objects that do not override `hashCode`, and `getRandomStory` walks their key order: the identity-hash order of the JVM. A
plain JVM putting the six Lake stories in a HashMap gave `RZSRockerParty,RZSBBQParty,RZSSexyTime,RZSVanCamp,RZSFishingTrip,
RZSBeachParty` four runs out of four (stable for an identical run, not the insertion order); in the game it depends on every
identity hash the thread asked for before, which the port cannot reproduce. The port walks insertion (list) order: same
weights, totals and number of draws, but with several candidates the story a given draw lands on, and the spot drawn for it,
can differ from a given Java run. The oracle prints `picked=?` there on both sides.

UNKNOWN (not covered by the oracle): `isValid` with a water square in the zone, and `isValidForStory` spawning a picked story
when its chunks are loaded (the probe's cell has no chunk; spawning would run an unported `randomizeZoneStory`).

Story selection, ported later on the same branch (`building_story.rs`, `vehicle_story.rs`, `chunk_hooks.rs`; oracle
`sh tools/oracle.sh storyselect` → `OK   storyselect: 2176 lines identical`, Windows, 2026-12-19). `StorySelectProbe` runs
inside the booted original server (`server_case`, `GameServer.server` true) with a java agent (`StoryTraceAgent`, ClassFile
API) that turns the four story bodies into no-ops and records which ran. The chance maps are swapped for LinkedHashMaps so
the pick is exact. The world is fake: Unsafe-made ServerMap cells and IsoChunks with no square, the scenario's isNewChunk
and water flag, dummy players, StashSystem and SpawnPoints lists. Over `tests/story_select_scenarios.txt`:
- every RB / RBBasic / RDS `isValid(def, false|true)` (63 stories) and the debugLine it leaves, on 43 real BuildingDefs of
  Muldraugh (the meta grid as IsoMetaGrid.Create builds it), with and without a stash building and a spawn building;
- `RandomizedBuildingBase.ChunkLoaded` on 18 buildings: no player on a server, new / old / partly streamed chunks,
  SurvivorHouseChance 1/2/3/6/7, a 30-day world, the trace of the bodies it calls, `seen`, the draw count, rbMap;
- `RBBasic.addRandomDeadSurvivorStory` / `initRDSMap` (10 calls: totals, maps, the unique stories, MaximumRatIndex 0, a 60-day world);
- `IsoChunk.canAddRandomCarCrash` and `RandomizedVehicleStoryBase.doRandomStory` on 27 Nav / TownZone zones (rectangles
  across and along the chunk, polylines, water, hourLastSeen, haveConstruction, VehicleStoryChance 1/2/3/6/7, a 30-day
  world): result, the spawn data (story, float bits of x, y, direction, AABB), totals, maps, draws, every story's
  `isValid` and its debugLine / horizontalZone / zoneWidth.

Measured: `IsoChunk.canAddRandomCarCrash` is false on all 27 zones. That is the game's arithmetic, not a gap in the
scenarios: it needs an overlap of at least 10 x 5 tiles between the zone and the chunk, and a 42.x chunk is 8 x 8 tiles.
Only the Lua debug command calls it (`LuaManager.java:10201`). `AddVehicles` calls `addRandomCarCrash` directly for every
zone of the meta chunk (`IsoChunk.java:1814`).

UNKNOWN (the probe's chunks have no square): the square-dependent branches of `isValid`. These are the RB/RDS checks on
zombie types, on rural squares and on squares existing (RBDorm, `isRural` true), and the vehicle `isValid` floor scan
(FootstepMaterial and sprite names around the chunk centre). With a null floor the original throws an NPE; the port
skips the story instead. The port's `getCurrentLootedChance` drops the square argument. `ChunkLoaded`'s DebugLog line
"too large" is ported but not printed.

NOT PORTED, and what blocks it (Rust state of each dependency at 2026-12-19):
- UPDATE 2026-12-20: the selection now has a caller for the chunks of a new game (`iso/do_load_gridsquare.rs`, next
  section). `chunk_hooks.rs` has the three tails of doLoadGridsquare: randomizeBuildingsEtc → ChunkLoaded,
  AddZombieZoneStory → isValidForStory, AddVehicles' gate → addRandomCarCrash.
- UPDATE 2026-12-26 (houses): `RBBasic.randomizeBuilding`, what nearly every building of a new part of the map gets, is
  `lua/vehicles/basic_building.rs`, with the nine table stories (`table_stories.rs`), from the Java text: inside doors left
  open, windows and curtains moved, food in the oven, things on counters, sinks, beds, desks and tables. It runs in the
  session when the building's chunks are here (`ReadyStory.building`). Proof: `tests/vehicle_stories.rs` runs it twenty times
  in each house near a save's player and counts doors, items and ovens; the text of RBBasic was compared by a second reader.
  There is NO oracle against the original and none was looked at in a window. Known differences: the containers have their
  loot before the story (after it in the original), a bag comes to the ground some frames later. NOT PORTED: `alarmed = false` when a window is moved, the plank stash, `randomizeFirearmAsLoot`,
  `getOnCooked`, `unsealIfNotFull`. The other building stories (`RB*`): see "places" below.
- UPDATE 2026-12-26 (dead survivors): the story one building in four ends with is drawn after RBBasic is picked
  (`ChunkStories.rds`), and its body is `lua/vehicles/dead_survivor_stories.rs`: 32 of the 33 classes `RDS*`, from the Java text.
  The building is then explored and without an alarm (`desktop_vehicles.rs`). What a corpse carries goes in its container
  (`CorpseDrop.carried`). Proof: `tests/vehicle_stories.rs` runs each in the houses near a save's player and counts what it
  leaves; NO oracle against the original, none looked at in a window. RDSResourceGarage came later (`fixed_stories.rs`, see the end of this file). NOT PORTED:
  what the head of the file lists (blood, zombies that eat, the weapon in the
  corpse's hand, the loot of a band's garage and of a profession's corpse). DEVIATION: RDSBanditRaid in a building of 50 rooms
  never ends in the original (its two loops share a counter); here it stops after the rounds it means to do.
- UPDATE 2026-12-26 (places): `lua/vehicles/place_stories.rs` has the body of 32 classes `RB*` (three burnt houses; with
  `boarded_stories.rs` the police and the gun store sieges and Jackie Jaye's studio, with `trashed_stories.rs` RBTrashed and
  RBSafehouse, with `swat_stories.rs` RBSWATStation; cafe, office, hair salon, pizza,
  crepes, Spiffo's, clinic, barn, bar, dorm, school, bank robbery, strip club, looted house, looted shop, RBOther and the seven
  people with a name), from the Java text. Proof: `tests/vehicle_stories.rs` runs them in the houses near a save's player with
  the living room and the kitchen renamed, and counts what each leaves; NO oracle, none looked at in a
  window. RBKateAndBaldspot came later (`fixed_stories.rs`, see the end of this file). NOT PORTED: what the heads of
  the three files list (the loot lists `SafehouseLoot*`, the sleeping bag of Jackie Jaye, names and skins, clothes' dirt).
- A door can be taken off its square (`IsoGridSquare.RemoveTileObject`), for the stories and for the Lua.
- UPDATE 2026-12-26 (zone stories): the bodies of the 41 zone stories (camps, parties, dumps, the animals that got away)
  are `zone_story_bodies.rs`, from the Java text, run in the session by `lua/vehicles/zone_story_host.rs` when the chunks
  around their spot are here; their sprites then get the functions of MapObjects (`map_load.rs`, `new_and_load_square`), so a
  camp fire is a real one. Proof: `tests/vehicle_stories.rs` runs each three times in a session and counts what it leaves;
  there is NO oracle against the original and none was looked at in a window. NOT PORTED: `removeBlood`, the condition of the clothes in RZSMurderScene, and an object of a door on
  several squares is not cleaned away. The same holds for the corpse of RZSRangerSmith. Known differences: a bag gets its
  loot some frames later and the roll does not see what the story put in it (it can end over its capacity); with zombies
  switched off RZSMurderScene and RZSHogWild draw other random numbers; RZSHogWild always leaves its skeleton.
- UPDATE 2026-12-26: the vehicle stories run in a new map chunk. `IsoChunk.updateVehicleStory` is
  `ChunkStories.update_vehicle_stories` (asked when a chunk comes, not at every update of it); `randomizeVehicleStory` with the
  bodies of all 23 stories is `vehicle_story_bodies.rs`, run by `lua/vehicles/story_host.rs` in the session, with
  `lua/animals/story.rs` and, for the zombies and corpses, `zomboid-client/src/desktop_story_people.rs`. Proof: oracle
  `storylayout` (the layout of every story, 40 seeds each) and `tests/vehicle_stories.rs` (every story in a session, on a flat
  street). What the bodies then do with each element follows the Java text and has no oracle. NOT PORTED: blood on the
  ground, giblets, the bandages of a zombie, the texture of a skeleton, a corpse that plays dead getting up, the
  `trySpawnBuildingKey`. An outfit a zombie's sex does not have gives a random one (naked
  in the original). The notes below are from before, and still hold for the building and survivor stories.
- What every story does (`randomizeBuilding`, `randomizeDeadSurvivor`, `randomizeZoneStory`, `randomizeVehicleStory` and the
  RandomizedWorldBase helpers): zombies (`VirtualZombieManager.createRealZombieAlways`, only a note at
  `population_spawn.rs:231`), corpses (`createCorpse` / `IsoDeadBody` from a zombie: only the saved fields exist,
  `iso/objects/iso_dead_body.rs`), vehicles (`addVehicle` / `spawnCarOnNearestNav` / `BaseVehicle` creation and keys:
  `vehicles/base_vehicle.rs` loads saved vehicles only), items on the ground and in containers (`InventoryItemFactory.CreateItem`,
  `ItemPickerJava`: `inventory/item_picker_roll.rs` fills containers, `addItemOnGround` is absent), tile objects (`addTileObject`
  with `IsoObject` placement and `RecalcProperties`), blood (`addBloodSplat`, `addTrailOfBlood`), barricades, burning
  (`RBBurnt*`), the clutter lists (static, filled by Lua through `getXClutter()`; the Lua side is not hooked) and the stash system.
  Mapped on 2026-12-19 (139 bodies: 43 randomizeBuilding, 32 randomizeDeadSurvivor, 41 randomizeZoneStory, 23 vehicle
  spawners). None can run on what the Rust world has today. Even the shortest bodies (RBCafe / RBOffice →
  `RBBasic.doCafeStuff/doOfficeStuff`, RBTrashed → `trashHouse`, RDSRatInfested / RDSRatWar → `ratRoom`, RDSResourceGarage
  → `IsoRoom.spawnRandomWorkstation`) walk the building's squares and fill or empty their containers. Map-made
  objects have containers and `IsoGridSquare.AddWorldInventoryItem` exists since 2026-12-20 (next section);
  `ItemSpawner.spawnItem` is absent. In order of how many bodies wait on them: items on the ground or in containers
  (about 80 %), zombies (`VirtualZombieManager.createRealZombieAlways`; `IsoZombie::new` at `characters/iso_zombie.rs:619`
  exists, the outfit dressing does not) and corpses (`createRandomDeadBody`; `IsoDeadBody` has only its saved fields,
  `iso/objects/iso_dead_body.rs:12`), vehicles (`BaseVehicle` creation; `vehicles/base_vehicle.rs:105` only loads), then
  tile objects (`IsoObject.getNew` from a sprite name; `IsoGridSquare.AddTileObject` exists at `iso/server_map.rs:92`),
  fires (IsoFireplace / IsoBarbecue / IsoFireManager), animals (IsoAnimal), blood (`IsoChunk.addBloodSplat`) and
  `cleanAreaForStory`. Pieces that exist and a body port would reuse: `create_item` (`inventory/runtime/world.rs:343`),
  `fill_container_type` (`inventory/item_picker_roll.rs:494`), `attach_weapon_part` (`inventory/runtime/world.rs:865`),
  `add_barricade` (`characters/iso_zombie_thump.rs:184`), `get_aabb` / `get_spawn_point` (`vehicle_story.rs`).
  `RandomizedVehicleStoryBase.callVehicleStorySpawner` (`++angleRadians`, a float `+= PI/2`: check `javap -c`) and
  `IsoChunk.AddCorpses` (`-= 1.5F` printed as `--`) are not ported. The CLAUDE.md float trap applies when they are.
- `randomizedRanch` (`RandomizedRanchBase.checkRanchStory`, `RanchZoneDefinitions`): constructors only. `checkRanchStory`
  needs `DesignationZoneAnimal` (the animal zones: `getAllDZones`, absent) and `Zone.isFullyStreamed`, and
  `randomizeRanch` creates `IsoAnimal`s (an enum variant in `iso/catalog.rs` only). `RanchZoneDefinitions.loadDefinitions` /
  `getRandomDef` (a Lua table and `Rand`) and `doRandomRanch`'s AnimalRanchChance switch could be ported alone. There is
  nothing to hook them to until the animal zones exist.

## Containers of the map, their loot and items on the ground (feat/chunk-containers, 2026-12-20, Windows)

Oracles (original classes in the booted dedicated server against `pz-dump`, chunks of Muldraugh for the first two):

| Case | What it runs | Result |
|---|---|---|
| `chunkcontainers` (1830) | `IsoObject.createContainersFromSpriteProperties`, the IsoBarbecue / IsoFireplace constructors | `OK   chunkcontainers: 648 lines identical` |
| `chunkloot` (1840) | `LoadGridsquarePerformanceWorkaround.LoadGridsquare` → `ItemPickerJava` on 256 real chunks | `OK   chunkloot: 2650 lines identical` |
| `worlditem` (1850) | `IsoGridSquare.AddWorldInventoryItem`, the 22 calls of `tests/world_item_cases.txt` | `OK   worlditem: 22 lines identical` |
| `loot` (existing) | the loot rolls, again after the changes | `OK   loot: 340291 lines identical` |

`iso/do_load_gridsquare.rs` runs the story selection and then the loot, in the order of `IsoChunk.doLoadGridsquare`. Each half
has its oracle (`storyselect`, `chunkloot`). UNKNOWN, not compared: what `StoryView` answers from real squares, and the
`Rand` draws of the whole method in one go.

New worlds (`--persist-worldgen`, what "New game" runs with): `zomboid-scene/src/new_chunk_loot.rs` fills a chunk made by
the session once its eight neighbours are loaded, on the World Streamer's thread when there is one. The containers are kept
as the bytes of `ItemContainer.save`. `cargo test --release -p zomboid-scene --test persist_worldgen` (3 passed): a door
opened in a new world is open after a reload; nine chunks got 24 containers with 65 items and the same bytes after a reload
(tables 3.4 s, rolls 67 ms); the same through the worker, which since 2026-12-21 also makes the first window ("Entering the game"). These tests compare the port with itself, not with the original.

Doors of map-generated objects: they were refused under `--persist-worldgen` because nothing wrote a chunk again after its
first save. Now the chunks the session made accept changes and are written again when they leave the map and at exit
(`IsoChunk::rewrite_chunk`). UPDATE 2026-12-24: so do the chunks read from a save (see "The chunks of a continued game").

The desktop client's side (the inventory UI showing these containers, saving at exit) compiles and its tests pass on the
merged code (86), with `--new-game-trace` and `--continue-trace`. No check looks into a container or opens a door in the
window: UNKNOWN.

NOT PORTED:
- Story bodies. The picked stories are only listed (`ChunkStories::not_run`).
- The rest of doLoadGridsquare: vehicles, ranch animals, grass regrowth, survivors, corpses and blood, the objects'
  `addToWorld`, the map object hooks, `StashSystem.doBuildingStash`, indoor zombies, Lua events.
  `ChunkLoadHost::do_load_gridsquare` in `lua/world_init_host.rs` still says so.
- Container and tile overlay sprites (`updateOverlaySprite`).
- Items the live runtime cannot make are left out of the containers, with a list in `NewChunkLoot::skipped`: items with fluid
  components (bottles, also `Base.Rake`), radios and other classes. A player finds fewer items than in the original.
- What `OnCreate` writes on an item (names, mod data; the draws are made), car keys and key names, fish sizes, weapon
  attachments on the live item, the dirt and blood of clothing, the channels of radio presets, stash maps.
- A freezer stays unexplored and empty (the game fills it from the Lua UI).
- `AddWorldInventoryItem` for corpses, generators, animals and fluid items: refused.
- Corrected 2026-12-24: chunks an earlier session saved unfilled at the edge are now filled (see "The loot at the edge of the map").

## Differences seen against the original's screens (main, 2026-12-20, Windows)

From the user's screenshots of both games. `rustversion` (through `mlua`) had a build script this machine would not run
("Acesso negado"); the client no longer depends on `zomboid-lua`, whose Lua state was empty in play. Gone with it: the
diagnostic options `--lua-script`, `--fishing-data` and `--rng-seed`; the crate keeps its fishing code and tests.

- Random button of the customization screen: `SurvivorDesc.getExtras`, `HumanVisual.clear`
  (`the_random_button_makes_other_characters`). The list `getExtras` gives is a copy (PLACEHOLDER).
- Language option: `Language.name()` was shadowed by the enums' `name`; `Translator.setLanguage` ported. APPLY changes the
  translator and options.ini (`the_options_screen_changes_the_language`). In the main menu `Core.DelayResetLua` now makes a
  fresh session and triggers OnResetLua; not seen in the window yet. In a game it is still only stored.
- Version text: "integrity=pending" only until a report is published; the client's session takes the report as clean
  (PLACEHOLDER: nothing is verified).
- Roofs: the levels above the player were cut at the player's level. `CutawayFrame::hidden` now lists the squares
  `shouldRenderBuildingSquare` rejects, and `hidden_objects` the fascias and raised floors; the client draws every level
  but those (client). Ported for it: `IsoObject.isFascia`, `getFasciaAttachedSquare`, `shouldHideFascia` (no oracle case).
  `roofs_are_drawn_from_the_street_and_left_out_inside_the_house`.
- UI over the world: the GPU layer never wrote its alpha, so it was added to the world: the pause menu's half black rectangle
  and the windows' backgrounds had no effect. The layer now keeps its coverage (client).
- Inventory, loot window and hotbar: the items were loaded; the drawing stopped at the first method not ported. All of them
  draw without an error (`inventory_windows_draw_and_the_pause_menu_dims_the_world`). A new character's weight is 1.105; the
  original's window showed 1.11. PLACEHOLDER answers: fluid containers (null), colour and fluid masks of an icon, recipe stars,
  ticks of read magazines, maps and media, poison known through Herbalist or Cooking, item mod data (a copy). The session still
  shows the inventory as it was loaded: what the world's own inventory changes later is not copied to it.
- Memory, measured with the build of 12:25: the world alone (`--continue-trace`) peaks at 2239 MB of private memory, the menu
  alone at 997 MB; the user saw 4.4 GB in game. What filled them and what was reduced: "Memory of the client", 2026-12-21.
- `luagame`: the Java side differed by 1 ulp in 9 values of BootstrapConnectPopup; the port's output still has the golden hash.

### Side-by-side captures of one save (reported by another session, 2026-12-20, Windows)

Reported, not re-checked here: 42.23.0, 1920x1080, PTBR, default zoom, Sandbox save 2026-11-28_18-31-51, Continue. The port was the
12:25 build of 2c2aa24, so without the changes above. Not covered: walking, the street, a new game, 2560x1440.

- Addressed above, not yet seen in the window: the neighbour's missing roof, the undimmed pause menu, the empty inventory
  window, "integrity=pending". The white strip at the house's roof edge may be the fascias (hypothesis).
- Open: doors and the window near the player are opaque (translucent in the original); pictures and the TV on a cut wall are
  drawn; a black object near the feet, about (928,597), cause UNKNOWN; street light falls in blocks; no power lines; no
  TV speech over the world; a click at (560,10) does not expand the inventory window; the hotbar frame is at x 960, 193 px wide
  (849 and 221 in the original); the survival guide lacks topics and its video and has a transparent background; the
  character sheet lacks name, profession and portrait; "Semente:" is empty in the pause menu.
- The pause menu's logo fades in in the original too: not a difference.
- Memory: working set 3669 MB (5679 private) against the original's 5127 MB with ZGC. Inconclusive.

Second report of the same session (same build; walking in the street and a new game), not re-checked here:

- ESC > "Sair" ends the whole process with no dialog (the original confirms, then returns to the main menu); after walking and
  leaving, players.db still held the old position (8036.5,11577.5; the original wrote 8028.77,11577.13).
- Addressed above, not yet seen in the window: upper floors and roofs from the street, the washed-out UI over light ground,
  the Random button.
- Open: power lines and pole tops; the shadow under the character; the edge of the darkness in blocks; the video of the mode
  screen; the town photo of the spawn screen; the save name in UTC instead of local time; clothing names in English; more than
  10 s without answering after "click to start"; a new character's hotbar with 1 slot (3 in the original);
  `getClimateManager` not ported (OnCreatePlayer).
- Walking speed about 5% lower in one measurement with 0.5 s captures: not enough to call it a difference.
- Correction: "Semente:" is empty only in the loaded save, not in a new game.

Causes found by reading the code (nothing changed yet, not run):

- "SAIR" in a game calls `Core.quit` (MainScreen.lua, internal EXIT). In the original it sets `Core.exiting`, and
  IngameState saves the players and the world, triggers OnPostSave and goes on to the next state. The port's `Core.quit` is a
  PLACEHOLDER that asks the window to close. That Lua branch has no dialog; the one it has is for QUIT_TO_DESKTOP, the option
  below it. The reported dialog on "Sair" is therefore unexplained.
- After "Continue" the player is never written: `App::persist_new_game` returns at once unless the game is a new one, so
  position and everything else in players.db stay as they were loaded. Only changed chunks are saved (`App::exiting`).

Done after that (2026-12-20):

- QUIT in a game: `Core.exiting`, the scene saves, OnPostSave, then a fresh menu session in the same window (`Flow::reboot`).
  Run on a copy of a port save: the menu was back after about 5 s; private memory went from 5.4 GB to 2.1 GB.
- A continued game saves its player on exit (`write_continued_player`): position, stats, body, traits, experience, nutrition
  and fitness. The saved row opened again at the new position. The inventory keeps the bytes it was loaded with, so what was
  taken or dropped is NOT saved; neither is the world's time. Saves of another version and dead players are refused.
- `a_loaded_player_saves_back_to_the_same_bytes`: two rows 42.23 wrote (copied to `profile/Saves253`) come back with the same
  bytes, except for the order of the experience map (`HashMap<Perk, Float>`; `Perk` has no hashCode).
- Seen in captures of the window at 2560x1440: inventory 1.11 / 12, "Ground 0 / 50", 3 hotbar slots, dark window backgrounds,
  roofs from the street, the version text. The pause menu itself was not captured.

### Memory of the client (2026-12-21, Windows, branch feat/memory)

Original build d892b3f against this branch: a copy of Sandbox save 2026-12-20_15-51-26, 2560x1440, Continue, `--hold-keys D` (the
player stops at a wall after 8 tiles), `--mute`, RX 9070 XT (Vulkan). Two runs of each, in opposite orders; MB, the higher of the two.

| Moment | working set before | after | private before | after |
|---|---|---|---|---|
| loading, peak | 3320 | 1486 | 4787 | 2591 |
| in game, peak | 3609 | 1285 | 5414 | 2773 |
| in game, steady | 3578 | 1250 | 5378 | 2753 |
| menu after QUIT | 1682 | 548 | 2053 | 639 |

"game loading took" 19 s before, 14 s after. Mean session frame 32.6 ms before, 32.0 ms after; an earlier run of the day gave 13.7 and
13.9 ms, cause of the difference UNKNOWN (both builds alike). Slowest logged frame: 55.1 and 38.1 ms before, 52.5 and 50.3 ms after.

- What filled it: finished Lua states were never freed (cycles of `Rc`), and each world and Lua state had its own scripts, map headers,
  sprites, file map and texture index. Now they are freed (`LuaManager::release`) or shared when equal. Compiled Lua chunks are shared too.
- The atlas keeps one bit of alpha per pixel once its pixels are on the GPU; decoded pages 64 MB in game; a Lua table has no hash index
  up to 8 entries; depth sheets keep two channels; only the Vulkan driver is loaded when it serves the window.
- The original (read, not measured) has one Lua environment (`LuaManager.env`), one `IsoWorld` and one GL context, and drops the pixels
  once uploaded (`TextureID.generateHwId`). The port still has two Lua states and three worlds in game; the world draws on the
  menu's GPU device (corrected: an earlier note here said two devices).
- About 1.2 GB of the private memory goes only with that device: taken to be video memory, not proven.
- The original's memory: next section (2026-12-26). UNKNOWN: long walks, vehicles, zombies, integrated GPUs, Linux; the DX12/OpenGL fallback was not run.
- Checks: 47 oracle cases identical; `luagame` differed once in 9 values of BootstrapConnectPopup on the Java side (the port's output
  did not change) and was identical when repeated.

### The original's 19x19 map in less memory (2026-12-26, Windows, branch feat/perf)

435f0b36 (9x9 chunks) against this branch (19x19, as `IsoChunkMap.CalcChunkWidth` from 1920x1080 up) and the original 42.23
(`-Xmx3072m`, its own `java.exe`): a copy of the save Apocalypse 2026-12-26_08-47-16, 2560x1440, muted, walking D, S, A, W for 8 s
each; Ryzen 7 5700X, 16 GB, RX 9070 XT, 60 frames a second. Two runs of each, MB. "RAM" is the private working set, the
number the Task Manager shows; "private" also counts the video card's memory mapped into the process.

| | port before | port now | original |
|---|---|---|---|
| map loaded | 9x9 | 19x19 | 19x19 |
| RAM in the first menu | 554 | 432 / 451 | 690 / 621 |
| RAM while loading, peak | 1906 / 1908 | 1473 / 1456 | 2359 / 2523 |
| RAM in game, 3 s | 1731 / 1732 | 1571 / 1515 | 2379 / 2620 |
| RAM in game, 20 s | 1766 / 1773 | 1600 / 1564 | 2345 / 2565 |
| RAM in game, peak | 1807 / 1799 | 1623 / 1602 | 2517 / 2651 |
| RAM back in the menu | 704 / 764 | 616 / 604 | UNKNOWN |
| working set in game, peak | 1871 / 1863 | 1715 / 1667 | 5152 / 5775 |
| private in game, peak | 3539 / 3562 | 3943 / 3871 | 8862 / 8915 |
| load, from Continue to the first frame | 23.2 / 17.6 s | 22.9 / 20.9 s | 21 / 23.6 s |
| time between frames: mean | 16.67 / 16.67 ms | 16.75 / 16.81 ms | UNKNOWN |
| time between frames: p99, slowest | 27.6, 31 / 27.9, 31 ms | 29.6, 49 / 31.2, 63 ms | UNKNOWN |
| CPU of a frame: mean | 7.8 / 7.3 ms | 11.9 / 11.9 ms | UNKNOWN |

- The map has 4.5 times the chunks, so a frame costs about 4 ms more CPU; it still fits in 60 frames a second. Radius 9 with nothing else
  changed was not kept as a row.
- Walking 4 minutes (the build before the last fix below): 1528, 1576, 1565, 1590 and 1557 MB at 3 s, 1, 2, 3 and 4 minutes. The last build in 97 s: 1537, 1580, 1616.
- Largest zoom out: 1485-1508 MB, 17.0 ms between frames, no grey cut at the edge (`screenshots/arvore_original_e_port.png`).
  The port's profile allows 200% and the original's 250% (option `zoomLevels2x`); with the same option both show the same area.
- What was saved: the squares of a chunk are shared (`Arc`) by the World Streamer's scene, the window's and the cutaway's; packs are read piece by
  piece (`Tiles2x.pack` alone has 271 MB); a script item keeps only the fields that differ from their default (40 MB); the loot tables take the scripts
  already loaded and the menu session keeps none; the UI's images are given back once on the GPU; decoded pages while loading 128 MB, not 256; the
  process uses the Windows segment heap (`windows.manifest`).
- What still holds it: the 361 chunks and their light, the Lua state, the scripts, the driver's share of the video memory. (An earlier note said
  "two Lua states": a game started from the menu opens no `LuaInventory`, so it has one.)
- Written on 2026-12-26 in `feat/perf2`, compiled only, NOT RUN and NOT MEASURED: a square's light keeps only the lights that reach it (it held room
  for four: 208 bytes a square); the string constants of the scripts are one object per text, as the original's `intern()` (`LexState.newstring`,
  so `rawequal` of equal constants is true as there), and a file's functions share its name; a small Lua table takes room for 2 entries, not 4, and
  grows by half; a loaded chunk gives back the unused room of its object lists; a chunk's sprites are one list per level, not one per square;
  `PropertyContainer` is a sorted list. To run: `luavm`, `luacompile`, `luagame`, `lightingcolor`, `lightingvis`, `cellload`, the tests of engine,
  scene and client, then the memory table above again.
- Stalls of the larger map while walking, removed: a new light and cutaway window for each published chunk (far ones now share one, at most
  250 ms later), a whole row of chunks fed to the light and drawn in one frame (now 12 and 32 a frame), and 250-300 ms at every hot save, which started a
  Lua machine to read `BodyLocations.lua` again (`player_db::human_body_locations`; 30 of 30 stalls fell on a hot save).
- Hot saves are more frequent with 19x19 (30 in 4 minutes); in the port they run on the window's thread, in the original mostly on the World Streamer's.
- Since `feat/perf2` (2026-12-26, compiled only, NOT RUN and NOT MEASURED) the window's thread only takes the state of a hot save; the files are read
  and written by one thread in the order asked (`iso/chunk_save_worker.rs`): `players.db`, `map_meta.bin`, `map_animals.bin`, `map_t.bin`,
  `map_symbols.bin`, `map_visited.bin`, `entity_data.bin`. A player that could not be written leaves the rest of that hot save out, as before. A new
  hot save waits for the one being written; every other save, load or exit waits for it too (`chunk_save_worker::finish`). `map_meta.bin` is written
  once, not twice, and the session reads only the cells that changed since the last hot save (the first one after a whole save reads all; what the
  session's Lua wrote on a building of an unchanged cell now stays in the session's grid until that cell changes or the next whole save).
  To run: the tests of engine and client, `newgamesave`, `saveplayer`, `mapmeta`, `visited`; a walk with the frame times; and a save, exit and
  Continue where the player, the clock and the visited map are the ones left.
- `ON_SCREEN_RADIUS` of the cutaway stays 5x5 chunks. The light at the edge of view depends on the window's width, in the original's
  DLL too: `lightingvis` with width 9 is identical to the DLL at that width and differs from width 19 at the squares 8040/8041,11549.
- Checks: 47 oracle cases, `saveplayer` and `newgamesave` identical; tests of engine, content, scene and client pass but the two path-dependent goldens
  (`luagame`, `msstartup`) in a worktree, whose cases are identical when run.
- UNKNOWN: with many zombies, in a vehicle, integrated or slower video cards, Linux, the original's frame time; `--shot` was not compared before and after.

### Frame time of the client (2026-12-21, Windows, branch feat/memory)

e897ad4 against the change below, both release builds with LTO; same save, conditions and machine as the section above, 165 Hz with
vsync. Two runs of each, order before, after, after, before. First 300 frames in game (the player walks 8 tiles, then stands at a wall):

| | before | after |
|---|---|---|
| session frame (the game's Lua and UI), mean | 11.64 and 13.59 ms | 2.95 and 2.88 ms |
| time between frames, mean (from the log's clock) | 18.3 and 21.0 ms | 7.2 and 7.1 ms |

Memory and load time did not change (working set in game 1290/1275 and 1334/1258 MB at the peak, load 14-15 s).

- Largest cause: `getCapacityWeight`, called by the inventory window each frame, looked each item's script up by walking all scripts and
  building each one's name; 60% of the session frame. `ScriptManager.getItem` is now a map, as in the original.
- The Lua VM: instructions that only touch registers, constants and plain table entries run in one loop (`exec_plain`) with the same
  results; clearing and copying the stack, key hashes and metatable names no longer allocate or repeat work.
- The squares above the player for the wall cutaway are listed once per window of chunks, not each frame.
- UNKNOWN: why earlier runs of one build gave 14 ms on one occasion and 32 ms on others; frame times outside these 300 frames,
  with zombies, on slower machines, and the original's on this save.
- Open: the menu decodes its background video on the main thread (11-16 ms per frame), the original one frame ahead on another.
- Spikes while walking: next section (the "11-14 ms" first written here came from a walk that ended at a wall and was too low).
- Checks: 19 oracle cases identical (Lua VM, menus, `luagame`, cutaway, items, new game);
  `--shot` of a house with its roof hidden and of its lit room byte-identical (standing still; moving frames were not compared).

### Spikes while walking (2026-12-21, Windows, branch feat/memory)

11cb9c2 against the change below, LTO builds, same save and machine, 165 Hz with vsync. CPU time of the world's part of the moving frames
of the first 14 tiles, without the first 40 frames in game. West: two runs each, order before, after, after, before. South: one each.

| | west before | west after | south before | south after |
|---|---|---|---|---|
| median | 6.5 / 5.8 ms | 6.5 / 7.0 ms | 5.7 ms | 3.3 ms |
| mean | 9.8 / 9.6 ms | 6.6 / 7.1 ms | 8.4 ms | 3.8 ms |
| p95 | 31.7 / 29.2 ms | 9.6 / 11.5 ms | 30.9 ms | 8.3 ms |
| worst | 57.5 / 52.7 ms | 14.8 / 14.0 ms | 53.0 ms | 13.0 ms |
| frames over 16.7 ms | 27 / 22 of 191 | 0 / 0 of 198 | 18 of 230 | 0 of 240 |

- Each published chunk remade the 9x9 window: 81 chunks copied, their walls and light squares recomputed. Now only the chunks whose
  revision or set of neighbours changed (`cutaway_view.rs`: `prepare`, `ChunkSource`).
- Publishing, making the window and handing the light its squares fall on successive frames in the live game: the cutaway and the light
  can follow a new chunk one frame later. `--shot` and the tests, without the lighting thread, do it all in one frame.
- `PageId` compared and hashed the pack's path; scans of every atlas name per publication are gone
  (`placement_names`, `staged_names`); a cutaway or light refresh no longer resolves the placements again.
- The replaced room and building tables are freed on another thread (8-10 ms).
- Checks: during a walk, reused chunks, walls and light squares equal to recomputed ones at every change; the test
  `a_window_reached_by_walking_equals_one_made_from_nothing`; `--shot` full and lit room byte-identical. No engine file changed.
- Open: a frame that publishes a chunk still misses one or two 165 Hz refreshes.
- UNKNOWN: with zombies, in a vehicle, on slower machines, and the original's own spikes on this save.

### Entering the game (2026-12-21, Windows, branch feat/memory)

8a4286d against the change below, LTO builds, muted, 2560x1440, order before, after, after, before. "Blocked" is one window event
handler, during which the window answers nothing; Windows calls a window not responding after about 5 s.

| | new game before | new game after | Continue before | Continue after |
|---|---|---|---|---|
| click to the first world frame | 19.8 / 19.4 s | 98 / 77 ms | 163 / 154 ms | 93 / 92 ms |
| longest block after the click | 19.8 / 19.4 s | none over 0.2 s | none over 0.2 s | none over 0.2 s |
| longest block while loading | 2.3 / 1.3 s | 1.4 / 1.4 s | 2.6 / 2.5 s | 1.8 / 1.7 s |
| program start to the world | 47.2 / 42.8 s | 32.0 / 31.5 s | 18.2 / 18.0 s | 17.4 / 17.5 s |
| first world frame, CPU | 111 / 111 ms | 19 / 19 ms | 68 / 66 ms | 14 / 14 ms |

The runs click by themselves as soon as the screen allows it.

- A new game was loaded twice on the window's thread after the click. Now its first save is written and the World Streamer's worker makes,
  fills and writes the first window under the loading screen (`prefetch_world`, `spawn_world_streamer`). The original also saves before
  "click to start" (`GameLoadingState.run`). So closing the window at that screen leaves the new save.
- The containers of a new world are full in its first snapshot (they came some seconds after the entry).
- The loading screen's long stages are split, the player's animation set is read on another thread, the HUD is made before the click.
- The render warmup draws with the game's light until the chunk textures settle. The first frame in game was drawn without light or vision.
- The first movement clips are imported on another thread. The session UI's texture is shared with the world, not read back.
- Checks: animclips, animscene, bonepose, maskedpose, adjustedpose, humanpose, animsets, gameloading, ingame, luaboot identical;
  the 370 clips imported ahead equal those imported on request; `--shot` full and lit room byte-identical; walking times unchanged.
- UNKNOWN: slower machines, where the 1.8 s blocks grow; the original's own times.

### Leaving to the menu (2026-12-21, Windows, branch feat/memory)

The original's `IngameState.exit` fades to black, then resets and re-inits Lua (`LuaManager.init`) before the main screen; the port boots
a fresh menu session the same way. That boot (`MenuSession::boot_with_display`) ran in one window event: 3.6 s, so the window
answered nothing for 4.1-4.8 s with the last game frame frozen on screen. Now `MenuBoot` runs the same calls in the same order in six
parts (startup, LuaManager.init, initShared, the shared Lua, the client Lua, the rest), one per event-loop turn, after the old world
and the old session are dropped on their own turns; the scene presents a black frame after saving. Non-LTO builds, muted, one run each:

| | Continue before | Continue after | new game after |
|---|---|---|---|
| longest block while leaving | 4.1 s | 0.86 s | 0.86 s (the save alone 0.73 s) |
| quit to menu shown | 4.2 s | 4.2 s | 4.6 s |
| on screen meanwhile | the last game frame | black | black |

- Checks: client, scene and engine tests pass but the two path-dependent goldens (`luagame`, `msstartup`); `tests/menu_session.rs`
  boots through the parts. No oracle case boots the menu session.
- Open: the fade itself (`ScreenFader`) is not drawn; the total time is unchanged (the parts take as long as before).
- UNKNOWN: slower machines; the original's own exit time.

### The six blockers of the side-by-side report (2026-12-21, Windows, branch fix/playable)

Found by playing the same steps in the original and the port. Each cause is read in the code; the results are seen in the real
client at 1280x720 (EN, muted), one or two runs each. No oracle case covers the drawing or the loot window.

| Report | Cause | Now |
|---|---|---|
| Continue: black world | a save leaves out empty squares and the load did not make them again | the load makes them (`load_in_world_streamer_thread`); world, house and character drawn |
| new character has no items | the UI's player was never given the inventory the world scene saves | `SavedWorldFollow` reads `players.db` back once written: 7 items, 1.11/12 |
| loot window only shows the floor | the UI's chunks were read once, and calls it makes were missing (`canUnplug`, `isOutside`, `getClimateMoon`...) | the 3x3 chunks around the player are read again when their file changes: drawer and shelves listed |
| doors and furniture as black shadows | every object was drawn opaque | `object_alpha.rs`: `FBORenderCell.calculateObjectTargetAlpha` |
| windows do not open on hover, one stuck open | mouse and pin state of the session | open on hover, collapse again |
| hotbar with 1 slot or none | made from an undressed player | 3 slots in a new game and on Continue |

- The method lists of `exposed_table.rs` were still those of 42.21; now 42.23's as measured by `luaexpose`. The global function list is not refreshed.
- A crash fixed on the way: walking could stop the client (`world_depth.rs`, index out of bounds) when the cutaway hid a roof piece.
- PLACEHOLDER: the opacity jumps to its target (no fade); barricades do not take the alpha of what they bar; client global objects
  (campfires, traps...) hold no objects; `fillContainer` and `triggerMusicIntensityEvent` do nothing in the session.
- Trees in front of the character: done on 2026-12-26 (next section). Open: the inventory preload error;
  `ErosionMain.getInstance` and `IsoSpriteManager.instance` at OnGameStart; a `BufferUnderflowException` logged once when a save the port wrote is loaded.
- UNKNOWN: moving items in the windows, food, doors and options in this build; the opacities against a picture of the original at the same position.
- Checks: luagame, msstartup, newgamesave, cutaway, cutawaymask, gameloading, ingame, luaboot, luaclient, menudraw, menuinput, chunkload and
  loadingqueue identical to the original; engine, scene and client tests pass but the two path-dependent goldens (`luagame`, `msstartup`) in a worktree.

### Trees in front of the character (2026-12-26, Windows, branch feat/perf)

`FBORenderCell.isTranslucentTree`, `IsoTree.render` (`fadeAlpha`, `renderFlag`) and `FBORenderTrees`: a tree on a square with x and y
not smaller than the player's (any tree while aiming or driving) whose sprite touches the mask `media/mask_transparency_player.png`
fades by 0.045 a step (0.09 in a vehicle) to 0.05 and comes back when it no longer does. Inside the mask it is drawn at that opacity
with the outline of `vboRenderer_Tree.frag`, outside whole. Code: `world_fbo.rs` (`fade_trees`), `world_fbo.wgsl` (`faded_tree`), `world_cutaway.rs` (the masks).

- Seen: the original and the port on copies of one save, 2560 wide, at zoom 250%: the tree over the character dissolves into the same specks and the
  character shows (`screenshots/arvore_original_e_port.png`). One position; the pixels were not compared one by one.
- Unit test: `trees_in_front_of_the_player_fade_and_come_back`. The shader is parsed and validated by `the_world_shader_is_valid`.
- Giant trees (`JUMBOXL`, `JUMBOXXL`; branch feat/perf2, WRITTEN FROM THE JAVA, NOT RUN: it only compiles): `IsoTree.render`'s `transparent`
  (aiming with the tree or four squares around it in sight, the player in a room or within 9 squares of one, the cones in front of a vehicle)
  puts the trunk and the treetop of `IsoTreeJumbo` in place of the whole tree, and the treetop goes by `cutawayAlpha`. Code: `iso_tree_jumbo.rs`,
  `world_fbo.rs` (`TreeAlpha`, `is_cut_tree`), `world_depth.rs` (`TreeCut`), `main.rs` (`tree_cut`).
- A tree new on the screen fades in from 0, as `cutawayAlpha` of a new `IsoTree` is 0 (one reused by `isoTreeCache` starts at 1); the first frame
  of the window draws them as they end up, for `--shot`.
- UNKNOWN: how it looks beside the original; the video memory of the cut sprites, which are now asked for with every giant tree on the map.
- NOT PORTED: the stump a felled giant tree leaves (`toppleTree`), a room the player built (`isInARoom`), the nearest sampling of whole trees,
  the depth trees write.
- UNKNOWN: the mask at the cursor while aiming and the faster step in a vehicle were not looked at in either game.

### Which Java functions the game's Lua calls (2026-12-22, Windows, game 42.23)

Measured by `node tools/measure_lua_api.mjs` (result in `docs/lua_api_measure.json`; `--missing N` lists the most used ones not
written, `--in <path>` restricts it to some files): the exposed list of the original (`luaexpose`, 42.23) against `pz-dump luaapi`,
for the calls written in the 1242 Lua files outside the debug UIs.

| | called by the Lua | written in the port |
|---|---|---|
| global functions | 500 | 121 |
| static methods and constructors | 396 | 126 |
| instance method names | 3753 | 1058 on some class, 626 on every class that has the name |
| all | 4649 | 1305 (28%), or 873 (19%) counting only the complete names |

- Limits: read from the text, so the class of the receiver is not known; names the Lua also defines are left out; written does not mean
  compared with the original nor that every overload is there.

### The site's percentages measured again (2026-12-22, Windows, game 42.23, commit 6c5d140)

`sh tools/measure_ui.sh` and `sh tools/measure_formats.sh` ran again on 42.23 (they were of 42.21). Formats: 16 of 16 families.
Interface: 18 of the 32 items, 22.9% of the original's lines.

- Rerun: `luagame` failed in the first pass (the 1-ulp `PZMath.clamp` overload the JVM picks, noted above) and was identical, 58,520,067
  bytes, when run again; item 4 counts by that second run.
- Kept from 2026-12-08: the `objects_lua` test of family 7 (its build script is refused with "access denied" on this PC, cause UNKNOWN).
- The Lua area's score is now `docs/lua_api_measure.json`: at the change, 778 of the 4649 Java functions the Lua calls are written for every class
  that has the name (16.7%). It was 20% times the files that execute. The total goes from 41.4% to 40.8% by this change of ruler alone.

### Items and containers from Lua (2026-12-22, Windows, game 42.23)

`sh tools/oracle.sh luaitems` → `OK   luaitems: 3449 lines identical`: the original and the port load the same saved player and run
the same `tests/luaitems_script.lua` (searches by type and tag, counts, uses, weights and room, a bag moved in and out, removals,
hands, 44 getters of every carried item plus those of its class, a few setters, worn items). `sh tools/oracle.sh luasupers`: the superclasses and interfaces of every exposed class, which the global `instanceof` now
follows (before, it answered true for the object's own class only).

- One item is one Lua value wherever it moves (`lua/item_place.rs`); `lua/container_items.rs`, `container_search.rs`,
  `item_uses.rs`, `item_state.rs` and `item_wear.rs` hold the ItemContainer, uses, item state and worn item methods.
- **The changes live only in the Lua session: nothing is written back to the save yet**, and the simulated player does not follow.
- NOT PORTED: `AddItem(String)` on a saved player, `AddItems(type, count)`, `FindAndReturn` and `getNumberOfItem` with lists,
  `contains(item, doInv)`, a washer that is running, vehicles, taking out an item that is worn or in a hand (refused; the original
  allows it), the hand models of `setPrimaryHandItem`; taking off a garment the inventory
  has no room for (the original drops it, here it stays); wearing an item from outside the inventory (refused); fertilized eggs.
- PLACEHOLDER: `updateAge` ages no food in the session (the script calls it since `instanceof` answers for superclasses).
- Not covered by the comparison: item classes the saved player does not carry, containers of the map, multiplayer.

### Timed actions from Lua: eat, smoke, wear, take off, equip (2026-12-22, Windows, game 42.23)

`sh tools/oracle.sh luaitems` → `OK   luaitems: 7797 lines identical`: the same script now also runs the game's own `ISEatFoodAction`,
`ISWearClothing`, `ISUnequipAction` and `ISEquipWeaponAction` from `new` to `complete` on both sides, and compares after each
one 12 character stats, the nutrition, what food does to the body, the animation variables and the whole inventory. Foods covered: raw,
cooked, burnt and rotten steak, egg, lemon grass, millipede (poison), two berries (one poisonous), cigarette with a lighter,
orange, apple; whole, half, the rest with a utensil, and an action stopped half way.

- `lua/timed_action.rs`: LuaTimedActionNew with BaseAction, the character's action queue, animation variables, attached items and
  the emitter of a client without sound (`-nosound`, on both sides of the comparison). `lua/eat.rs`: `Eat`, `JustAteFood` and
  `RecipeCodeOnEat`.
- The loop that runs the action (`IsoGameCharacter.update`, in `IsoWorld.update`) and what walking stops are not in the comparison:
  `tests/menu_session.rs` checks that an action ends in the game's loop.
- The simulated player gets the stats, the nutrition and the food's effects on the body back as differences (`PlayerChanges`). Checked in
  the game window by the comparison below.
- Both games side by side (2026-12-22, one save prepared by the original, the same ten menu actions, one run of each): see the
  transfers section below for the result after its fixes. First run, before them: every action ended about 2.7 times too early, smoking
  and eating from the bag failed, calories and carbohydrates did not move with time.
- NOT PORTED: finishing a food that leaves an item behind (`replaceOnUse`: refused, nothing is eaten), sounds, the progress bar over the
  character, the model and its animation, `triggerCough`'s voice and noise, `RecipeCodeOnEat` of drainables, a weapon's light part,
  `Clothing.setUsedDelta`, `reduceInfectionPower` on the simulated player, aiming's interruption.
- In the comparison `hasOpenFlame` is stubbed (the saved player stands in no world).

### Moving items between the player's containers, action speed and calories over time (2026-12-22, Windows, game 42.23)

`sh tools/oracle.sh luaitems` → `OK   luaitems: 8421 lines identical`: the script now also runs `ISInventoryTransferAction` from `new` to
`complete`: a bat too big for the bag, a pencil in and out, food in and out, a worn belt, a bag into itself, the same place, an item that
is not there; with the durations, the 12 stats, the hands, the worn items and both containers after each one.

- `lua/transfer.rs`: the Java functions that action calls. An item in a hand or worn that leaves the inventory stays referenced by the
  character, as in the original (`AwayItems` in `lua/item_place.rs`).
- `FPSTracking.frameStep` (`exposed_game_time.rs::frame_step`) drives the session's `GameTime` in the game loop; the main menu's own loop
  does not call it. `Nutrition.update` runs for the simulated player (NOT PORTED there: the damage of a weight below 35).
- Both games side by side, the same save and ten menu actions, one run of each. The inventory, hands, hat, back, animation names, hunger,
  unhappiness and stress are the same on all ten lines; thirst differs by at most 0.001. The port's actions measure 0.3 s shorter
  each (orange 5.0 s against 5.3 s, cap 1.2 against 1.5, smoke 9.8 against 10.1): a constant, cause UNKNOWN. Calories and carbohydrates
  fall at a near rate and end 0.8 and 0.2 apart (992.9 against 992.1, 51.4 against 51.2) after about 34 s of actions.
- Still different in the picture: no avatar in the Info panel, a roof missing at the right edge. The port loads no mods. The run logged
  2 distinct Lua errors, both in OnGameStart (`IsoSpriteManager`, `ErosionMain`): written on 2026-12-22, see the next section; the
  same run then logs none.
- NOT PORTED: containers of the map, the floor, vehicles and dead bodies; a bag's blood level; `CharacterActionAnims` for them. The constants
  that 42.23 added to the exposed classes are missing in `exposed_table.rs` (68 names, mostly constants).

### Tile sprites and erosion for Lua (2026-12-22)

`sh tools/oracle.sh luasprites` -> `OK   luasprites: 7592 lines identical`: the same Lua script on the same save in the original and in a
client session. It covers `IsoSpriteManager` (getSprite, AddSprite), `IsoSprite` and `PropertyContainer` reads and changes, `IsoPropertyType`,
`CustomTileProps.lua`'s own loops, `ErosionMain`, `ErosionConfig` and `ErosionSeason` (every getter, on six dates). In the window: 0 Lua errors
at OnGameStart, the action table unchanged.

- Found by it and fixed for the session and the world scene: `media/tileGeometry.txt` replaces the `Surface` and `ItemHeight` of the tiles it
  names (`TileGeometryManager.loadedTileDefinitions`; a long table is 28 high, not 30), so an object on such furniture was drawn too high.
  No picture compared yet. The mods' own `tileGeometry.txt`, its geometries and `CurtainOffset` are NOT PORTED there.
- Not in the case: `fixtures_windows_01` (each IsoWindow of a loaded map changes its sprite; the probe has no map) and the translated text of
  a season (the two sides run in different languages; both equal their own `getText`).
- NOT PORTED: `ErosionMain.mainTimer` (the season stays that of the loaded day), `LoadGridsquare`, `ChunkLoaded`, `getWinterStartDay`,
  `getNamedMap`, `getOrAddSpriteCache`, `PropertyContainer.has(array)`. The world scene has its own copy of the sprites: what Lua changes in a
  sprite does not reach it.

### Doors, curtains, facing and walking for Lua (2026-12-22, Windows, game 42.23)

`sh tools/oracle.sh luadoors` -> `OK   luadoors: 371 lines identical to the captured answer`: `tests/luadoors_script.lua` around a saved
player: the edges, room and distance of each square within 7, every door, window, curtain and light switch, where the character stands and
faces for it, and each door opened, closed, locked and tried. No probe runs the original here: its answer was captured in its own window and only
the sha256 is kept, so the case needs the same save (`PZ_DOORS_SAVE`) and skips without it.

- `lua/exposed_doors.rs`. The session changes its own squares and sends a `WorldRequest` to the world scene (`Scene::set_object`), which draws
  the door, collides with it and refuses to move it in front of a vehicle.
- Both games side by side, the same save, eight steps run by the game's own actions (`ISWalkToTimedAction`, `ISOpenCloseDoor`, `ISLockDoor`,
  `ISOpenCloseCurtain`): walk to a door, open, close, lock, unlock, walk to a second door through the first, open and close it, and a curtain
  twice. One run of each: the same door, lock and curtain states, squares and directions on all lines.
- A walk opens the closed door in its way and leaves it open (`checkDoorHoppableWindow`). A door the scene opens itself (that, the E key)
  comes back to the scripts' world (`MenuSession::follow_doors`).
- PLACEHOLDER: walking. The original asks `PolygonalMap2`; here the world scene walks its own square path, at most 12 squares away,
  and takes a locked door for a wall, where the original walks up to it and stops.
- NOT PORTED: opening a door of several squares (double, garage: found, not moved), vehicles in the session's own answer, zones
  without power, switching a light, a door's own curtain, opening a window, the shake and the note of a blocked door, the doors of
  IsoThumpable, the states `isDoingActionThatCanBeCancelled` asks. The game's right-click menu of the world is not ported either:
  the port still opens doors with its own menu and the E key, so these actions are reached only from scripts.

## Options that act on the world window: zoom, camera, frame rate, keys (2026-12-22)

Until now `core_option_*` read an object that was not the scripts' `Core`, so every option the window asked for came back
false or 0 (24 h clock, clock size and format, Celsius, cursor lock included). It now reads the scripts' `Core`.

| Case | Original | Lines |
|---|---|---|
| `zoom` | `MultiTextureFBO2`: levels, wheel, automatic zoom | 594 identical |
| `playercamera` | `PlayerCamera` on foot: offset, pan by key and while aiming, screen to world and back | 1008 identical |
| `characterinput` | `CharacterInputComponent.updateToggleButtons`, `IsoPlayer.UpdateInputState`: aim, run, sprint held, toggled, double tap | 1600 identical |

- **Live, both games on the same save** (one run each, 1280 wide window, standing on the street). Zoom, 13 steps (levels
  25-250 %, limits, off and on, automatic, 30/45/60 fps): the same, but for 1 pixel of `isoToScreen` in 4 lines
  (`fixJigglyModels*` is NOT PORTED). Keys, 22 states ("Forward" moved to another key; run, sprint and aim as toggles;
  the zoom keys): the same.
- A toggled run or sprint ends as soon as the player has no move direction, as in the original.
- `IsoPlayer.isAiming` never told the scripts that the player aims; it does now.
- Without a menu session (`--save` runs) the window uses the game's default keys, with the arrows too.
- NOT PORTED: the driving pan, the controller, the automatic zoom's zombie rule, `isAllowRun`/`isAllowSprint` in the
  input state, BumpFallType there. Still fixed keys: inventory, map, health and vehicle shortcuts of the window.
- UNKNOWN: the pan and the double tap live, vsync live (the port ran with Fifo), a display larger than the start size.

## Character window (2026-12-22)

The Info, Skills, Health, Protection and Temperature tabs run the game's own Lua over ported getters
(`exposed_body.rs`: IsoGameCharacter.XP, BodyPart, BodyDamage, Thermoregulator and its nodes, getBodyPartClothingDefense).

- Measured: `sh tools/oracle.sh luabody`, 903 lines identical to the original on a player with a different wound on each
  body part, six garments (one with patches and a hole, one broken), XP, multipliers and boosts, and random temperatures.
- Measured live, one run of each game on the same save at 1280x720 (`target/compare/shots`, by eye): the window has the
  same size on every tab, and Skills, Health and Protection look the same.
- CORRECTED: a save whose player had an open cut, scratch, bite or bullet wound did not load (`BodyDamage.load`'s setters
  draw from `Rand`; they answered "not ported", and the session went on without a player). They now draw as the original.
  The bleeding time of a saved bullet wound is random after a load in the original too, so it is not compared.
- A failed Lua call of the interface is now printed once on stderr; before it was silent without ZRS_LUA_ERRORS.
- The Info tab's 3D figure (`UI3DModel.setCharacter`) has the player's skin, hair, beard and worn clothes, drawn by the
  character creation's preview renderer; same looks and place as the original's by eye, on a player in underwear only.
  It shows the blood, dirt and holes of the save, the wounds and bandages of now (`BodyDamage::wound_models`, after
  `IsoGameCharacter.Bandages.update`), and runs `player-avatar/idle` at `optionUiRenderFps`. NOT PORTED in it: held and
  attached items, the random `Ext` gestures, blood and dirt gained after the load, and the bandage and wound models as
  items of the inventory (the original keeps them there; here they are only worn by the figure).
- NOT PORTED: `LevelPerk`; the treatment menu of the Health tab (its actions also need the items' FluidContainer);
  `UIElement.DrawTexture` with four corners; the radio and halo texts.
- The world window runs the Thermoregulator and `UpdateTemperatureState` each tick (`PlayerController::set_air`): the air
  from the live ClimateManager at the player's square, the clothes from what the session's player wears
  (`updateClothing`, `PlayerChanges::clothing`). The numbers of the update are the oracle `body`'s, whose sample does not
  attack: the `WeaponType` targets of `updateMetabolicRate` are read from the source, not compared.
- NOT PORTED in the world window: the rest of `BodyDamage.Update` but its wound part. Wetness and colds stay as saved.

## Mouse wheel, items on the ground and game modes for Lua (2026-12-22)

- The wheel goes to the element under the mouse that takes it (`UIManager.update`'s `onConsumeMouseWheel` order), else to
  the camera's zoom (`Core.doZoomScroll`). Test: `inventory_windows_draw_and_the_pause_menu_dims_the_world`.
- `AddWorldInventoryItem`, `transmitRemoveItemFromSquare` and `removeWorldObject` move an item between the inventory and
  the ground through the game's own `ISTransferAction`; the world scene draws and saves the same change. NOT PORTED:
  corpses, animals, radios and items with entity components (fluid containers); such an item goes back to the
  player's inventory, with an error. An item whose class has no writer yet (food, weapons, ...) keeps the bytes it was
  loaded from, and is written only while its class's own state is unchanged (`InventoryItem::save_changed`).
- `IsoWorld.getGameMode` and `Core.getGameMode` answer the GameMode object, so Lua's comparisons with `GameMode.X` hold.
- `IsoGridSquare.isFree` counts no moving objects: the session keeps none.
- `isRecipeActuallyKnown(String)`, `InventoryItem.getDisplayName` and `setName`: without them an unidentified berry or
  mushroom in the inventory stopped `OnCreatePlayer`, and the inventory and character windows never appeared.
  Their CraftRecipe forms: see "The crafting window".

## The tooltip and the icon of an item (2026-12-22)

`ObjectTooltip` with its layout, `InventoryItem.DoTooltip` and its overrides (`object_tooltip.rs`, `item_tooltip.rs`), and
`UIElement.DrawItemIcon` with the colour and fluid masks.

- Measured: `sh tools/oracle.sh itemtooltip`, 22350 lines identical to the original: one item of every script type but 20 (animals,
  corpses and what `AddItem` refuses) and a list of changed ones (worn, broken, cooked, wet, bloody, mixed fluids, weapon parts, media,
  maps...), saved and loaded again. Compared: the size measured and drawn and every queued quad (as a count and a hash; whole for
  three items), in the small font for all and in the medium and large ones for the changed items, with and without a character, with
  the save's skills and with every skill at 7, and two icon sizes. English texts, normal sandbox of one save.
- Kept from the original: `PZMath.ceil` of a whole number gives the next one; a moveable whose tile is not `IsMoveAble` weighs 1.0
  whatever its script says (an anvil too); after a load a moveable without a `CustomItem` takes its tile's name and type.
- CORRECTED: an item's name now says blunt, dull, dirty or bloody from the loaded look, and a mix of fluids is named as in
  `FluidContainer.getUiName`; the weight counts weapon parts and a meal's extra ingredients; a fluid's saved colour was read 128 off.
- Vineflower leaves out `height = h` in `UIElement.DrawTextureIconMask`: the bytecode draws the mask's lower part that high.
- NOT PORTED: the favourite recipe row (`isFavouriteRecipeInput`), `Food.setTainted` (the flag is not saved, so a loaded item is never tainted), the poison skull of the inventory list on bleach and tainted water (`getFluidContainer`), a fertilized egg's row, spent rounds, an attached
  part's own battery (shown as new), a towel dried by hand, the fluid container of an item lying on the ground, the too-dark-to-read
  row, and what a tooltip writes to an item's `modData`. A flatpack's colour is the saved one (the original draws a new one at each load).

## Loading steps a new game printed as "not ported" (2026-12-22)

- Measured: `sh tools/oracle.sh loadingsteps`, 2753 lines identical to the original classes: `VehiclesDB2.init` over a
  missing save folder and six synthetic `vehicles.db` (`tests/loading_steps_dbs.sql`: wrong chunks, NULL, text and infinite
  positions, an older table, a missing column or table, a WAL file), each opened twice; `LosUtil.init`; the fields of
  `new TutorialManager()`; `Core.initFBOs` with a forced safe mode and `supportsFBO`'s 8 states; `IsoWater`, `IsoPuddles` (every
  quality) and `SkyBox` as constructed; the textures `BaseVehicle.LoadVehicleTextures` asks for and gives each skin of the
  241 vehicle scripts.
- Connected, no oracle of their own: `GameTime` and `ClimateManager` are made new by the loading state (the climate draws from
  the session's `Rand`), then `GameTime.load` fills those same objects; `new IsoWorld()` resets the session's world;
  `ScriptManager.LoadedAfterLua` (vanilla scripts hold nothing it acts on); `WorldDictionary.setIsNewGame`;
  `suppressLuaCallbacks`; `OnPreDistributionMerge`, `OnDistributionMerge`, `OnPostDistributionMerge`, `OnLoadedMapZones` and
  `OnLoadedTileDefinitions` now run the game's Lua handlers.
- CORRECTED: `forageSystem.init`, the one vanilla handler of `OnLoadedMapZones`, stopped here at `getSplitCSVList`; it now runs
  to its end ("Foraging definitions" below).
- CORRECTED: after a load, Lua's `getGameTime()` kept a new game's clock; it now has the save's (`map_t.bin`). `luabody` did not
  see it, as its probe left that file out too; the probe now loads it (`hours 2.04550` on both sides, was 2.0).
- No effect in single player, checked in the Java: `NetChecksum.comparer.beginCompare` (`LuaManager.finishChecksum` returns before it),
  `BodyDamageSync.instance = null` (its `update` works only under `GameServer.server`), `SoundManager.purge` (empty body).
- `VehiclesDB2.init` writes the save's `vehicles.db` as the original does. Difference: the added `inMeta` column is committed
  at once, by the original with its next write.
- NOT PORTED, the message now names only this: the GL programs of `Core.initShaders`, `SkyBoxShader`, `PuddlesShader` and
  `WaterShader`; the per-frame `SkyBox`, water and puddles parameters.
- UNKNOWN: which shader name each quality takes (read from the Java, the probe drops the GL queue), `Core.initFBOs` with a
  real GL context, and how sky, water and puddles look next to the original.
- NOT PORTED: `OnClimateManagerInit` is not fired in Lua (ClimateColorInfo and WeatherPeriod are not exposed); its one vanilla
  handler, ClimateMain.lua's, is replayed from the player's file, a mod's handler is not run.
- `OnNewGame` and `OnLoadMapZones` were left out here; both now run (sections below).
- Checks: loadingsteps, gameloading, gamestates, luaboot, worldinit, vehicles, vehload, gametime, climate, newgamesave, luagame, luaitems,
  luabody, luasprites, luadoors and msstartup identical; engine tests pass but the path-dependent golden `msstartup` in a worktree. The new-game
  test asserts that none of these steps is still reported.

### Foraging definitions (2026-12-22, Windows)

- In the world window the search mode's manager is made for the player (`CharacterTrait.get`). The search window
  opened from it draws too (see "The rules of a new game" below).
- `Foraging/forageSystem.lua`'s `init` runs to its end when a game loads; `menu_session`'s new-game test asserts no Lua error on
  the way and a filled loot table.
- Measured: `sh tools/oracle.sh forageinit`, 160635 lines identical to the original game's Java and Lua on one save, both
  generators on the same seeds: `skillDefs`, `catDefs`, `zoneDefs`, `itemDefs` and `lootTable` in `pairs` order, the time values,
  the meta grid's bounds, then for each foraged type its script's getters, `instanceItem`'s full type and texture, and after each
  item the next numbers of RandStandard and RandLua (so the draws of every one of these items, OnCreate included).
- Ported for it: `StringSandboxOption.getSplitCSVList`; `HashSet.contains/size/isEmpty`; `Item.getObsolete/getIcon/
  getIconsForTexture/getActualWeight` and the foraging fields; `ScriptManager.getItem`; `instanceItem(String)` of any script with
  `InventoryItem.getTexture`; `getWorld():getMetaGrid()`'s bounds; `getPuddlesManager():getPuddlesSize()`; `GameTime.getMonth/
  getTimeOfDay`; `ClimateManager.getSeason`; `Texture.getName`.
- CORRECTED: a radio's creation drew a flatpack colour for a sprite-grid `WorldObjectSprite`; `Radio.ReadFromWorldSprite` draws
  nothing. The menu's `instanceItem` skipped the draws of palette, colour, OnCreate and id; a garment now makes them all.
- NOT PORTED: the rest of such an item (condition, uses, name, what OnCreate writes besides the texture): a method that reads it
  says so in the Lua error. `instanceItem` of a `Moveables.<sprite>` type, of an ItemKey, and of a script with an `ItemConfig`.
  (`ClimateManager.getSeason` with a climate day was in this list; ported on 2026-12-25.)
- NOT WIRED: ZomboidRadio's channels (neither side registers any in the case): in a real load a radio draws one more number for
  each channel in its range.
- UNKNOWN: the iteration order and text of a Java `HashSet` handed to Lua (vanilla Lua only asks `contains`); other saves,
  sandbox options, mods. Foraging in play: see "Traps, fishing and foraging" (2026-12-25).
- Checks: forageinit, itemcreate, chunkload, chunkloot, loot, worldinit, loadingsteps, gametime, luagame, luaboot, luaitems, luabody,
  luasprites, menuscreens, msstartup and newgamesave identical; `luadoors` skipped (its save is not here). Engine tests pass but the
  goldens that print the repo path (`luagame`, `msstartup`) in a worktree. Not checked: the client window, `zomboid-client`'s build.

## The map's zones from `OnLoadMapZones` (2026-12-22)

- Measured: `sh tools/oracle.sh mapzones`, 146475 lines identical to the original client on "Muldraugh, KY" with every vanilla map
  folder. `IsoWorld.init` now fires the event for real and its three vanilla handlers (metazoneHandler.lua) and
  basements.lua's run without a Lua error. Compared: 5341 zones (2703 of them "Nav" zones from `streets.xml`) and the zones of
  every meta chunk (hashed per cell), 9683 vehicle zones with direction and flags, mannequin, animal and world generator zones and
  room tones per cell, the water flow points with their search tree and the water zones, spawn origins, and the basement
  definitions and spawn locations.
- The case fires the event twice, so the second run cuts the map's cells out of the registered zones (`removeZonesForLotDirectory`,
  `Zone.difference`), then runs `tests/mapzones_script.lua`: rectangles, polygons and lines over the map's edges, and wrong
  arguments. This also covers the native `Clipper.clipAABB`.
- Kept from the original: a second run leaves most vehicle, mannequin and world generator zones in place (they are looked up in
  the 256 cell with the 300 cell's number) and removes no animal zone, room tone, water or basement.
- No zone is registered twice: a saved game's `map_zone.bin` replaces the event's zones, as in the original, and its basements now
  come from what the handlers registered instead of a second reading of the map folders. The renderer (`zomboid-scene`,
  `zomboid-content`) still reads its own copy of the zones and never sees these.
- Not compared: the zones' ids (random in the original), which the port leaves empty, and the log lines.
- NOT PORTED: `IsoWaterFlow.getFlow` (the water shader's input), a reader of the spawn origins and room tones, the methods of the Zone
  objects Lua gets back, and `getWorld():getMetaGrid()`'s methods outside this event but its bounds (Lua gets a "not ported" error). A new
  world's `Basements.beforeLoadMetaGrid` and `IsoMetaGrid.processZones` run since "The state of a new world" below.
- Checks: mapzones, worldinit, metagrid, mapzone, zoneoutlines, zonetriangles, animalzones, basements, mapmeta, chunkload, luaboot,
  luagame, luaclient, gameloading, loadingsteps, luaitems, luasprites, luadoors, luabody, wgspecialzones, playerstart, menuscreens,
  newgamesave and msstartup identical. Engine tests pass but the path-dependent goldens `luagame` and `msstartup` in a worktree. Not
  checked: the client window, the `zomboid-client` / `zomboid-scene` build, and mod maps (only the vanilla folders are installed).
  The event adds the registrations' cost to every load; its time was not measured.

### The three loading branches together (2026-12-22)

- `feat/loading-steps`, `feat/forage-init` and `feat/map-zones` merged: 33 oracle cases identical (`luagame` on a repeat: the Java
  side's 1-ulp variation in 9 values of BootstrapConnectPopup), the new-game test loads without a Lua error. Engine tests pass but
  the path-dependent goldens `luagame` and `msstartup` in a worktree. Not checked: the client window, the `zomboid-client` /
  `zomboid-scene` build.

## The rules of a new game (2026-12-22)

- CORRECTED: a new game lost the player's sandbox choices. `SandboxOptions.updateFromLua` now reads `SandboxVars` back and
  `applySettings` gives `GameTime` its start date, day length and start time.
- Measured: `sh tools/oracle.sh newgamerules`, 64126 lines identical to the original classes on one save. Compared:
  `ItemConfigurator.Preprocess`'s ids of every string and tile; the poisonous berry and mushroom for 16 seeds; every option after
  `updateFromLua`, with `GameTime.init` (helicopter draws included) for each start time, day length, month and helicopter setting;
  a new character of every profession, of every trait, and two mixes: `applyTraits` (levels, XP, boosts, weight, traits), granted,
  auto-learned and meta recipes, `Fitness.init`, HaloTextHelper's queue; then `tests/newgamerules_script.lua`: `Perks.FromString`,
  `learnRecipe` with every MetaRecipe, `LevelPerk` up to 10 with xpUpdate's handler, `Translator.getText`, `AddItem(String)`,
  `nameAfterDescriptor`, `monogramAfterDescriptor` and `createKeyRing`.
- Printed sorted, so NOT compared: the order of recipes and halo lines (a Java `HashMap` keyed by perk follows identity hashes).
- Found by it and fixed: "very underweight" did not set the weight; `Translator.getText` from Lua was missing, which cut the
  LevelPerk handler short after a learned recipe.
- Wired in `IsoWorld.init`, no oracle of their own: `ItemPickerJava.Parse` and `InitSandboxLootSettings` (their code has the `loot`
  cases), `WorldDictionary.init` (a new game writes `WorldDictionary.bin`; the format has `dictionaryscripts`), `onWorldLoaded`, the script
  load errors, `handleOldZombiesFile2`, `getLuaTraits`, `OnPostMapLoad`. `menu_session`'s new-game test runs them, `OnNewGame` included,
  asserts that none is reported as not ported and that no Lua error is raised, and opens and draws the foraging window.
- PLACEHOLDER: the random values of an item made by `AddItem(String)` or `createKeyRing` come from a generator seeded by one draw, not
  from the game's stream; `getKnownRecipes()` hands Lua a copy; the new player wears nothing in the session (`Dressup`).
- NOT PORTED, each message names only this: `AddItem(String)` of an item with entity components (`Base.WaterBottle`, `Base.Axe`) or
  another OnCreate than the ID cards' (`Base.Locket`); a dictionary whose scripts differ from the save's; `ItemConfig.BuildBuckets`;
  `ZombiePopulationManager.playerSpawnedAt`; `HaloTextHelper.update` and its drawing; `addTextWithArrow` from Lua; the seen hour of
  the start building's squares; `FluidFilterScript` and `ItemFilterScript` in `PostWorldDictionaryInit`; `SearchMode.update`.
- Not in the client yet: `zomboid-client` writes `map_t.bin` without the poisonous names, does not save the new player's recipes, and
  replaces the session's starting items with its own.
- The forced `--loading` preview has no chosen character: the steps on the player are reported as not ported there.
- Checks: newgamerules, loadingsteps, forageinit, mapzones, gameloading, gamestates, worldinit, luaboot, luagame, msstartup, luaitems,
  newgamesave, dictionaryscripts, worlddictionary, gametime, sandbox, luabody, luaclient, ingame, itemcreate, loot, newgamedress,
  playerstart, menuscreens, luadoors, luasprites, clothingitems and saveplayer identical. Engine tests pass but the path-dependent
  goldens `luagame` and `msstartup` in a worktree. Not checked: the client window, the `zomboid-client` / `zomboid-scene` build.

## The state of a new world (2026-12-22)

- Measured: `sh tools/oracle.sh newworldstate`, 12494 lines identical to the original classes on one save. Compared: the basements drawn
  over the vanilla map's zones for the seed string `newworldstate` (785 placements, every building with its underground rooms, the bytes
  of `map_basements.bin`); `processZones`'s number; the missing-ThumpSound lines of `BrokenFences.onTileDefinitionsLoaded` (none in the
  vanilla tables; two added tiles are reported); every field of the 125 stashes; `PersistentOutfits.init` on a fixed seed with the
  75 zones of `ZombiesZoneDefinition` and the bytes of `z_outfits.bin`; `VehicleIDMap` allocation, reuse, growth and exhaustion;
  then `tests/newworldstate_script.lua`: `ModData` over the save's tables, `TemplateText` and `StashSystem`.
- Found by it and fixed: a template that fails while building gives Lua nil, not an error.
- CORRECTED: the world seed is one object, as in the original: the seed the map selection sets from Lua is the one the basements use.
- Wired in `IsoWorld.init`; `menu_session`'s new-game test asserts that none of these is reported as not ported, that both files are
  in the new save and that Lua sees the tables, stashes and templates. No oracle of their own here: `InstanceTracker.load`,
  `MetaTracker.load`, `StatisticsManager.load` (their formats have the `savemeta` case), `PlayerDB.setAllow` and the resets on leaving the
  game. `BentFences.init` is empty in the original.
- PORTED BUT NOT READ YET: the outfits (no zombie is dressed from them), the vehicle ids (no `BaseVehicle`), the instance groups, the
  helicopter, the alarms and the statistics.
- PLACEHOLDER: `ModData` refuses a nil name and a nil table, which the original's HashMap takes; a stash description that fails to load
  leaves both stash lists empty, where the original keeps those before it.
- NOT PORTED: applying the buildings of `player_buildings.bin`; `TemplateText.CreateBlanc`, `CreateCopy`, `RandNext` and building with a Java
  replace provider; `StashSystem.checkStashItem`, `doStashItem`, `prepareBuildingStash`, `doBuildingStash`, `visitedBuilding`;
  `Stash.applyAnnotations`; `ZombiesZoneDefinition`'s picking and dressing.
- The 500 outfit seeds are now drawn from the game's `Rand` while loading, as in the original: later draws of a session differ from before.
- `map_worldgen.bin` is written by the session's `GameWindow.save` since 2026-12-23, so the chosen seed is in the save; the comment in `zomboid-scene` about the menu's load not placing basements is out of date.
- Checks: newworldstate, newgamerules, forageinit, mapzones, luaitems, luasprites, luadoors, luabody, luaclient, newgamesave,
  playerstart, basements, mapmeta, metagrid, moddata, outfits, savemeta, worldinit, loadingsteps, gameloading, gamestates, ingame,
  storyselect, luaboot, luagame, msstartup, menuscreens, mapzone, animalzones and chunkload identical. Engine tests pass but the
  path-dependent goldens `luagame` and `msstartup` in a worktree. Not checked: the client window, the `zomboid-client` /
  `zomboid-scene` build.

## The treatment menu of the Health tab (2026-12-23)

- Measured: `sh tools/oracle.sh luatreatment`, 3757 lines identical to the original on one saved player with fixed generators:
  `tests/luatreatment_script.lua` wounds the 17 body parts, opens `ISHealthPanel:doBodyPartContextMenu` on each, runs 33 treatments
  (bandage, sterilised and dirty bandages, disinfectants, stitches with needle and suture needle, glass, bullet, burn, splints, the three
  poultices) through their timed actions, and prints the part, the items, the experience and the panic after each one. It also covers
  every wound setter by `InjurySeverity` and by the healer traits, and `addXp` / `AddXP` by trait, sandbox multiplier and book multiplier.
- Fluids: the FluidContainer of an item is the bytes of its component 2; every call reads them and a change writes them back
  (`zombie/lua/fluid_container.rs`). The case compares three filled containers, 35 fluids alone (15 properties, colour, poison, names),
  which of them blend with which, eleven mixed in one bottle, and `adjustAmount`, `adjustSpecificFluidAmount`, `removeFluid`,
  `addFluid`, `copyFluidsFrom`, `Empty` and `setInputLocked`.
- `InventoryItem.save` now writes the components of an item (it refused such an item before).
- `instanceItem` in a loaded world gives an item of the session. PLACEHOLDER: its random state comes from a generator of its own seeded
  with its id; a garment is still the menu's.
- In the window, wounds, experience and traits changed by Lua go back to the simulated player (`PlayerChanges`): a field changed by both
  in the same frame takes the Lua's value.
- Checked in the window (one save, 1280x720, muted): a deep wound stitched and bandaged and a cut disinfected through the menu; the panel,
  the figure, the items used and the Doctor experience follow. It showed what the case had not: `ItemTag.get` was missing (now compared,
  with the menu without a plain needle), `AddItem` refused `ItemCodeOnCreate.onCreateRandomColor` (thread), and an item made by Lua
  rebuilt every script lookup, so that the foraging start-up took minutes (`ChunkTables.item_scripts`, `item_factory` are kept now).
- The timed actions call `rawget("update")` and the like without a test, as `LuaTimedActionNew` does: an action without one logs
  "tried to call nil", as in the original.
- NOT PORTED: `FluidInstance.mixColor`, `FluidConsume`, `FluidSample`, transfers between containers, `isMultiTileMoveable` of a Moveable;
  `copyConditionStatesFrom` of an item with a head condition or a sharpness; using a drainable that lies on the floor;
  `playerVoiceSound` is silent; the cheat submenu.
- Checks: luatreatment, itemtooltip, luaitems, luabody, luasprites, saveplayer, forageinit, newgamerules, newworldstate, luagame, items,
  itemcreate, inventory, invbytes, recipes, worlditem, body, savemeta, newgamedress, playerstart, climate, gametime, vehicles,
  chunkload, zombiehit, zombieattack, luaboot, luadoors, luaclient, newgamesave, worldinit, gameloading, ingame, luasupers,
  loadingsteps and msstartup identical; the engine, scene and client tests pass. `menucharacter` still differs in its last two
  frames, as before. Not checked: `tests/lua_require_parity.sh`, the browser build.

## The crafting window (2026-12-23)

The game's own `ISHandcraftWindow` runs over `lua/crafting/`: `CraftRecipe` with its input and output scripts, `CraftRecipeManager`,
`HandcraftLogic`, `CraftRecipeData`, the recipe list and its nodes, `TimedActionScript`, the skin's elements, the player's recipes
and `PlayerCraftHistory`, and the recipes' Lua-named Java functions (`recipe_code.rs`, `item_on_create.rs`).

- Measured: `sh tools/oracle.sh luacraft`, 7852 lines identical to the original on one saved player who is given materials: every
  recipe with its lines and what the player's things satisfy; categories, filters, search and sorting; inputs chosen by hand;
  recipes crafted (items spent, kept, worn and made, experience, fluids); muscle strain; the history; the numbers the window asks
  for; 35 new items of the `OnCreate` functions. The random generators start from the same seeds on both sides.
- Seen in the port's window (1280x720, one save): the window opens, lists, filters and shows the icon grid; sawing a log runs its
  progress bar, spends 1 log, gives 3 planks and Carpentry experience. The picture was not compared with the original's.
- `TimedActionScript.applyMuscleStrain` keeps the original's sign: a skill over 2 takes stiffness away.
- CORRECTED: `UIManager.render` sets `UIElement.stencilLevel` back to 0. It was left out as unread; closing the crafting window calls
  its own `prerender`, and every other window stayed cut off afterwards. Test: `the_character_window_draws_every_tab`.
- The icon `ItemCodeOnCreate` draws for a paper, a stock certificate or a nudie magazine is the item's (`forageinit`: the probe now
  runs `OnCreate` as the game does) and is written with it (`InventoryItem.save`'s texture; tested by a drop and a pick-up).
- CORRECTED: an item picked up from the ground lost its map object as soon as the square let go of it, and `transferItem` stopped with
  an error when nothing else held it. The item keeps it until `setWorldItem(nil)`, as in the original.
- Workbenches: see "Workbenches (2026-12-26)". Drying racks: "Drying racks (2026-12-27)". NOT PORTED: the other
  `CraftLogic` (furnaces, the masher); live animals as items;
  `setKnowAllRecipes`, `isFavouriteRecipe`, `makeCoffee`, `shotgunSawnoff`, the cut from a can, sitting on the ground; the titles,
  authors and recipes most `ItemCodeOnCreate` functions write (books, magazines, photos). PLACEHOLDER: it is never too dark to
  read, and no open fire is near.
- UNKNOWN: the presets of a new radio (the probe has no radio channels), the icon of a recipe group.

## The tile definitions and the climate of a loading world (2026-12-23)

- Measured: `sh tools/oracle.sh worldstart`, 903 lines identical to the original classes on one save. Compared: the three window sprite
  maps of `IsoWorld.loadedTileDefinitions` (244, 24 and 244 sprites); a new `ClimateManager` whose `OnClimateManagerInit` handler is the
  game's own `ClimateMain.lua`, after `GameTime.load` and `init` (offsets, every colour the handler sets, the 40 forecasts, the 13 float
  channels); `postCellLoadSetSnow` with the save's state replaced by 20 combinations of snow, winter sprites and the sandbox option
  (the cell's target, `ErosionIceQueen`, the sprites with a snow sprite); `ImprovedFog.init` for four fog values; `WeatherFxMask.init`'s
  sprites and flags; `ObjectRenderEffects`: 600 frames of the wind, rustle, door and tree-hit effects with fixed wind and seed.
- `IsoWorld.init` now makes the tile definitions one step at a time, in the original's order (`TileDefinitionLoad`), and the session has one
  `ClimateManager` from `GameLoadingState` on. `menu_session`'s new-game test asserts that none of these calls is reported.
- `ZomboidFileSystem.loadModTileDefs` and its property strings read the active mods' files; the session never loads mods and no oracle covers it.
- PLACEHOLDER: `zomboid-client`'s live climate still reads `ClimateMain.lua` as text (`climate_main_lua`), not through the event.
- NOT PORTED: `HasLightOnSprite` (no texture is looked up here), the sprite model, tile depth and attached-animation parts of
  `loadedTileDefinitions`; drawing the weather masks and the fog, `WeatherFxMask`'s 30,000 preallocated masks and GL texture ids; the
  other getters of `ClimateColorInfo` and `WeatherPeriod`.
- PORTED BUT NOT READ YET: the wind effects, the fog and the masks (the client draws its own).
- Checks: worldstart, climate, tiledefs, newworldstate, forageinit, newgamerules, luasprites, worldinit and gameloading identical. Engine
  tests pass but the path-dependent goldens `luagame` and `msstartup` in a worktree. Not checked: the client window, the
  `zomboid-client` / `zomboid-scene` build.

## The systems of a loading world: global objects, fish, spawn points, chunks (2026-12-23)

- Measured: `sh tools/oracle.sh worldsystems`, 402 lines identical to the original classes on one save (22 crops). Compared: the campfire,
  farming, trough, trap and rain barrel systems with the game's own Lua on both sides (load of `gos_*.bin`, the client's initial state, new,
  changed and removed objects, the chunk and neighbour lookups, the commands each side gets through `SinglePlayerServer/Client.update`, the
  saved bytes); `SpawnPoints.initSinglePlayer` (points, and the south east corner of each building); `FishSchoolManager` with and without
  `fishingData.bin` (seeds, fish and trash of 225 squares, noise, chum, nine catches, four times of day, the saved bytes and zone).
- Trap: Vineflower also prints a double constant that fits a float as one: `5.368709E8F` in `procedureRandomFloat` is the double
  536870912.0. Check `javap -c` for a constant with `E..F` inside double arithmetic.
- `SGlobalObjects`, `CGlobalObjects`, their systems and objects are real for Lua now; the messages run each frame. `GameTime.getModData` is live.
- A new game's chunks are made by `IsoChunk.LoadChunk` as Continue's are: the tables take the dictionary `WorldDictionary.init` made. The new
  player's square is asked to the cell (it was assumed). `IsoRoom.getFreeTile` is always null: nothing in the original fills `tileList`.
- Wired without a new measurement: `IsoRegions.init` (the reader has the `isoregion` oracle), `MapItem.LoadWorldMap`, `PolygonalMap2.init`,
  `PlayerSpawns.addSpawn`, `RecordedMedia.handleLegacyListenedLines`, `SafeHouse.init`, `WorldConverter.convert` (backup copy; one unit test).
- Calls that leave nothing to port in a single player session answer with a comment that says why (`world_systems.rs`): the world streamer's and
  the light's threads, `MapCollisionData.start`, `WorldMarkers.init`, `VehicleManager`, `PopulateCellWithSurvivors`.
- NOT PORTED: `WorldConverter.convertchunks` (saves below version 14); zombies of `reanimated.bin`; `PlayerSpawns.update`; the regions built from
  the isoregion flags; fishing splashes (the Lua side of `FishSchoolManager` came on 2026-12-25); `OnIsoObjectChangedItself`, `OnModDataChangeItself` and
  `chunkLoaded` of the global systems; saving the time's mod data (`GameWindow.save`), so what the crops'
  Lua changes in a session is lost when it ends.

## The radio and the recorded media of a loading world (2026-12-23)

- Measured: `sh tools/oracle.sh radioinit`, 6856 lines identical to the original classes on one save: `ZomboidRadio.Init` for the save, for a new
  game and for a new game with "time since the apocalypse" 3 months, each with the game's Lua handlers (`OnInitRecordedMedia`: 352 media;
  `OnLoadRadioScripts`: the emergency channel at its random frequency). Compared: every channel, every medium's texts, the retail tapes' lines,
  `recorded_media.bin`, the lines of `RADIO_SAVE.txt`, `getRandomFromCategory`, and the Lua API of channels, broadcasts and lines.
- `RecordedMedia.getMediaDataFromIndex` always fails from Lua in the original ("expected argument of type short, got Double"); so does the port.
- Items a chunk load creates now draw for the radio presets (`DeviceData.generatePresets`) with the session's channels.
- The load writes no file: `recorded_media.bin` stays in `RadioState::media_file` until the session's `GameWindow.save`.
- NOT PORTED: `RadioScript` and `RadioData` as Lua objects, `GetChannelList` as a Lua map. The devices and the per-frame `ZomboidRadio.update`: see
  "Radios and televisions that play". NOT WIRED: `instanceItem` still draws as with no channel registered (`instance_item.rs`).

## The chat, the animal definitions, the save and the world's shaders of a loading game (2026-12-23)

- `sh tools/oracle.sh chatinit`, 70 lines identical: the icons the chat allows (`ChatUtility.InitAllowedChatIcons`) and `ChatManager.init` in
  single player. NOT PORTED: the chat's logger file, sending and showing messages, the server, faction, safehouse and whisper chats, the icons
  after `Core.ResetLua`.
- `sh tools/oracle.sh loaddefs`, 11808 lines identical: `AnimalDefinitions.getAnimalDefs` with the breeds, stages and genomes of the game's Lua,
  `VirtualZombieManager.init` (its one reusable zombie), `GameEntityManager.Init`/`Save` over hand-made `entity_data.bin` files, and the trigger
  file of `AnimationPlayerRecorder`. NOT PORTED: the animals' models, `getAnimalDefs` and the stages as Lua objects, taking and returning reusable
  zombies, the ticks and the component state of the entity systems.
- `sh tools/oracle.sh gamesave`, 2992 lines identical on one save, written back as loaded and again after changes: `map_zone.bin`,
  `map_worldgen.bin`, `iTrack.bin` (Trove's order), `ItemTracker.log`, `metadata.bin`, `statistics.bin`, `reanimated.bin` without zombies,
  `global_mod_data.bin`, `map_symbols.bin`. `GameWindow.save` of the session also writes, from writers measured by other cases (`worldsystems`,
  `radioinit`, `loaddefs`) or by unit tests: `gos_*.bin`, `RADIO_SAVE.txt`, `recorded_media.bin`, `fishingData.bin`, `entity_data.bin`;
  and `map.bin` (three constants of the cell, no oracle).
- `map_zone.bin` is written only for a save without one. The world scene and the client keep `map_meta.bin`, `map_t.bin`, `map_sand.bin`,
  `map_ver.bin`, the chunks and `players.db`. A zone made in a session gets a random id when it is saved, as `UUID.randomUUID` gives.
- `map_visited.bin` is written only once a session has made `WorldMapVisited`, which nothing does yet.
- NOT PORTED in the save: the thumbnail, `map_animals.bin` and `metagrid/`, zombies in `reanimated.bin` (a file that has some is left alone),
  virtual vehicles, the statistics' setters (`computeIfAbsent` orders the map differently), and the native `AnimalPopulationManager` and `MapCollisionData`.
- `sh tools/oracle.sh worldshaders`, 4995 lines identical: the GLSL text of every unit, the uniforms looked up and the texture units set, for
  `SceneShaderStore.initShaders`, the default, water, puddles and sky shaders at every quality. The original ran against a `GL20` that only writes
  down what it is given (tests/original_probe/glsource). NOT PORTED: compiling them (the client draws with its own WGSL, and has no shader for the
  water, the puddles or the sky), the uniforms' values of each frame, the rewriting for a driver without OpenGL 3.3.
- Still reported by a loading game because they are native: `MapCollisionData.init`, `ZombiePopulationManager.init`,
  `AnimalPopulationManager.init`, `WorldSimulation.create`, `Bullet.startLoadingPhysicsMeshes`.

## Sound effects, zombies, music tension and ambience (2026-12-23, 42.23)

Everything goes through the game's own FMOD and banks; ported is what decides which event starts, where and with which parameters.
A Lua session without audio attached is the original's `-nosound` client (the dummy classes); the oracles run that way.

- Measured: `sh tools/oracle.sh soundemitter`, 28224 lines: the native FMOD calls the original SoundManager and FMODSoundEmitter make, in
  order, against the port's, over a recording stand-in for the native library (no FMOD runs in it).
- Measured: `sh tools/oracle.sh ambience`, 3368 lines: the wall, room, zone and water parameters on every square of 8016..8066 x
  11540..11580, floors 0 and 1, with seven registered zones; then the music intensity and threat over random events.
- Measured: `sh tools/oracle.sh metasounds`, 11138 lines, 8000 random commands with the count of random draws on each line: random dogs,
  screams, owls and wolves, the day's gunfire, thunder, house alarms, the power cut and the building it sounds from, and the noise each
  makes for the zombies. The probe takes out the draws loaded objects make when the power comes back.
- Heard in FMOD's own mix (`--sound-wav`, no window, no speakers): the menu; with musicVolume=0, the ambience of the player trace and the
  blows and zombies of the melee trace. The menu's `Music/Main` holds two parts: with musicVolume=0 its effects still sound, with
  soundVolume=0 its music does, with both at 0 the file is silent.
- Started, by `--sound-log` with `--mute`: button hover and click; footsteps; fence and window climbing, light landing; window
  open and close; curtain add and remove, hammering, removing a barricade and broken glass; shove, stomp, swings of machete, knife, cleaver,
  bat and hammer, bare-hand hit, blood, body fall; zombie voices, footsteps, head smash; doors, windows, light bulbs, ventilation
  and a hot-dog machine as ambient objects; `World/Ambiance` and `Music/Main` with their global parameters.
- Started in `--sound-trace` (new, headless; the trace itself sets off alarm, thunder and power cut): `WoodDoor/Open` and `Close`,
  `HouseAlarm`, `Thunder` (strike and rumble), `ElectricityShutdown`, after which alarm, fridges and light bulbs stop.
- Ported, not seen in any run: distant gunshots and animals in the client, an alarm set off by really opening a window or walking in,
  the sounds of Lua timed actions (eating, drinking, equipping, crafting: the `--food-trace`, `--drink-trace`
  and `--equipment-trace` runs stopped at `IsoPlayer.getRole`, ported 2026-12-24; not run again since), doors opened with the E key (`--door-trace` stops at an
  "unexpected E target" before the end, on main too), pain, breathing, heavy falls, zombies thumping and eating, trees, taps, fridges.
- Event sample data is loaded at an event's first use, not all at start as the original does: less memory, and a first sound can come late.
- `not ported` lines that are gone: `playUISound`, `StopMusic`, `setMusicState`, `fix3DListenerPosition`, `AmbientStreamManager.init`,
  `FMODAmbientWalls.update`, `ObjectAmbientEmitters.update`, `LoopedRangedWeaponSounds.update` (ported, no firearm loop seen in a run).
  Still there: `checkHaveElectricity`, `FliesSound.update`, `CorpseFlies.update`, `ItemSoundManager.update`.
- PLACEHOLDER: the distant sounds draw from a generator of their own; the power goes off as the shutdown sound starts, not at its timeline
  marker; the client's lighting keeps its own power state; alarms are not saved; a zombie's window sets no alarm off; which trees, taps and fridges have a sound is drawn from the ambience's own generator, not the world's; grid power ignores
  generators and derelict places; `SinkType`; a zombie is "seen" on a free line between squares, without view cone or light; snow
  and puddles 0; `DragMaterial` Concrete; the file position and 3D reverb of `file =` sounds.
- NOT PORTED: vehicles (none in the port), generators, lightning, the helicopter, cooking and alarm clocks
  (`ItemSoundManager`), corpse flies (the client has no corpses in the world), light switches and curtains in the client's own context menu, key locks and padlocks there,
  `ZombieRipClothing`, `playDropItemSound`, `playGainExperienceLevelSound`, `playBloodSplatterSound`, `startAttackLoopSound`, the music
  events of unexplored rooms, weapons, vehicles and a zombie entering the player's building.
- UNKNOWN: any comparison by ear or by recording with the original; the orientation the native shim gives an event. No oracle covers
  the zombies' sounds, the player's cues, the ambient objects' emitters or the weather and clock parameters. Memory with FMOD loaded: 551 MB
  peak in the headless menu (one run); the world was not measured.

## The three branches together, and the progress measured again (2026-12-23)

- `519a43ff` joins the treatment menu, the loading items and the audio. Measured on that code: the cases of the three branches, the zombies',
  the chunks', the climate's, the saves' and the client Lua's, every ui and audio item and 15 of the 16 format families, all identical;
  the engine, scene and client tests pass; `tests/lua_require_parity.sh` identical (22 kinds); Lua files executed 1396 of 1398, as before.
- The audio area is measured now (`AREA=audio sh tools/measure_ui.sh`, `docs/audio_measure.json`): 7368 of 15352 lines of the original's sound
  classes, 48.0%. Methods no Rust comment cites are taken out of the proven classes. It does not say how the game sounds.
- Not checked: the family of 3D models (last run 2026-12-22, its importers have not changed since), the client window, the sound by ear,
  the browser build, Linux.

## Mannequins and jukeboxes in a new world's chunks (2026-12-23)

A new game whose start area had a mannequin closed the client: `write_object` had no writer for `IsoMannequin` ("cannot persist
unsupported object IsoMannequin") and a chunk that cannot be saved stops the world. `IsoMannequin.save` (class id 24) and
`IsoJukebox` (7, no fields of its own; its load was missing too) are ported, and the match over the object kinds has no default arm any
more, so a new kind without its class id does not compile.

- Measured: `sh tools/oracle.sh mannequin`, the bytes of `IsoObject.save` for the 12 mannequin sprites and a jukebox, new, and for the 3
  dressed mannequins of the isolated profile's save, loaded and saved again by the original and by the port, but for their container's
  bytes: the original writes that 42.21 save's items again in the present format, the port keeps the bytes it read. From the mannequin's
  own part to the end the port's bytes are the ones in the game's file (532, 714 and 556 bytes, checked once by hand).
- The case found `HumanVisual.save` leaving out the skin colour when it is the default white; the original always writes it.
- NOT PORTED: `IsoMannequin.addToWorld` → `initOutfit` (script, pose, clothes from the sprite, the zone or a random outfit) and drawing
  the dressed body. The port writes a new mannequin as the original does before `addToWorld` (`init` false), so its container stays empty here.
- A silent client on Windows can be the system's volume mixer: Windows remembers "muted" per program and output, whatever the game's own
  options say (`--sound-wav` proves that the port's mix is not silent).

## The mouse in the world, dragged items and the exercises (2026-12-23)

The world of a session answers the mouse now, by the original's way in: `IsoObjectPicker` finds what is under the pointer (the sprite's own
mask, front to back), `UIManager`/`IngameState` give the click to Lua (`OnObjectLeftMouseButtonDown/Up`, `OnMouseDown/Up`) and the object.

- Works: a click opens and closes a door or a window in reach; items dragged between the inventory, containers and the ground, by
  `ISInventoryTransferAction` as the game's Lua makes them, and kept in the save (a changed container is written into its chunk); a bottle
  on the ground keeps its fluid; the exercises of the health panel (`ISFitnessAction` → `FitnessState`), with their animations, tiredness,
  experience, regularity and stiffness.
- Measured: `sh tools/oracle.sh luaexercise`, one script on the same saved player in the original and in a session: regularity, stiffness by part,
  experience, endurance, the exercise's speed and the calendar's differences, identical. The test `the_mouse_opens_doors_and_drags_items`
  does the door, the drags both ways, the bottle and push-ups in a real save, without a window.
- PLACEHOLDER: the calendar is in UTC, the original's is in the computer's time zone, so a saved exercise timer is off by the zone's hours.
- NOT PORTED: the menu of a right click in the world (`ISWorldObjectContextMenuLogic`): it does not open; the 0.15 s delay of the right
  button; a click on a jukebox; `IsoDoor.toggleCurtain`. (The animation of a timed action on the character came on 2026-12-24, below.)
  A container whose chunk is read again while several items are being moved can go stale.
- Seen in the real window (1280x720, zoom 1, a kitchen of an isolated save, 2026-12-23): a click on the door opens it, an item goes from the
  inventory to the ground, back and to the ground again, the crafting and building windows open.
- UNKNOWN: which object the original's picker takes where several overlap: compared only by reading, no oracle. By its scores a container
  beats a door, so a click where a faded door covers a fridge goes to the fridge. A left click on a light switch does nothing, as in
  `IsoLightSwitch.onMouseLeftClick`.

## The building window (2026-12-23)

`ISBuildWindow` opens: the recipes come from the entities' scripts (`CraftRecipeComponentScript`, named and with the icon of their
`UiConfig` style), `BuildLogic` says what can be built with what is at hand, and `SpriteConfigManager` describes the object face by face.

- Measured: `sh tools/oracle.sh luabuild`, one script on the same saved player in the original and in a session, 2016 lines identical: the
  210 objects with every face and tile, the 202 recipes and their inputs, filters, sorting, 12 constructions as `BuildLogic` does them (items used,
  destroyed, kept), and the window with its panels. The probe loads no tile definitions: it registers the sprites by name.
- The paint colour of `getWallCoveringParams` is a Lua number here and a `java.lang.Float` in the original; its blue repeats the green, as there.
- NOT PORTED: placing the object. `IsoCell.DoBuilding` does not send `OnDoTileBuilding_Keyboard`, so there is no ghost under the pointer
  and a click builds nothing (`RenderGhostTileColor`, `ISBuildAction`, `IsoThumpable.new`, `GameEntityFactory`); workbenches (`CraftBench`).

## Zombies in a normal game on Windows (2026-12-23, 42.23)

A new game and Continue have the original's zombies on Windows, as on Linux. `native/population_bridge.rs` runs the game's own `PZPopMan64.dll` in the
game's own `jre64/bin/java.exe`, from classes built ahead and embedded (no JDK on the player's machine), without a console window, over the
world's own `zpop/` and `chunkdata/`.

- By oracle: the zombie, path and mannequin cases that existed stay identical (all of `oracle_hashes`: 179 of 181 in the worktree; `luagame` and
  `msstartup` print the folder's path, and `sh tools/oracle.sh` gives OK for both there). New: `corpsesave` (`PZ_CORPSE_SAVE=<save>`, no golden hash because
  the zombies are random). The ORIGINAL loads a save whose chunks the port wrote after 24 killed zombies, and its state is the port's, 20273 lines:
  corpses, descriptors, visuals, clothes, worn order, and the bytes of `IsoDeadBody.save` without the container. It found that the port wrote
  corpses without a profession, which made the original refuse the whole chunk.
- After the merge with the mouse and performance work (2026-12-23), `corpsesave` on a fresh save with 24 killed zombies: every corpse line identical; 4 lines
  differ, all shop mannequins (`HumanVisual.skinTexture`: the original draws it at random when it loads one, the port keeps -1).
- UNKNOWN: a client opened straight on a save (`--save --player 11900 6900`, not by the menu) showed the characters over a black world; not compared
  with a build from before the merge. The same build entered by the menu's Continue draws the world (a kitchen of another save).
- In the window (West Point 11900,6900; 1280x720, Radeon RX 9070 XT, a build without LTO): a fresh world took 56 native records and 55 actors; closed and
  continued, 55 and 55. A zombie walked to the player and bit. The window closes in about 1 s and leaves no `java.exe`, which takes 240 MB of
  private memory while it runs. Frame rates: PERFORMANCE.md.
- By test (`population_soak`, one zombie clubbed to death every 60 ticks): Muldraugh, West Point and Rosewood, 1800 ticks each, no zombie frozen, 83
  corpses saved and read back with the same bytes, at most 19.1 ms a tick.
- A world with no saved device data gives a radio the original's `new DeviceData()` (found by the same case).
- UNKNOWN: the buttons of the menu itself were not clicked. The new game was made by `--new-game-trace` (the menu's own Lua) and opened with the
  arguments the menu passes. The sub state of crawlers (`CrawlingTurn`), zombies on stairs and the drawing of corpses have no oracle.
- NOT PORTED: a
  crawler going under a vehicle; the lunge through a window at the player; sprinters vaulting; falling in a climb; double and garage doors, bent
  fences and metal barricades under attack; the house alarm; the sound of a hit heard by other zombies; the change of activity by day and
  night; a zombie that dies without being hit; `reanimated.bin`; fake dead and grappled zombies.
- NOT PORTED, corpses: attached items, `itemsToSpawnAtDeath`, the owner's name on items, exclusive body locations, garments with a fluid
  container (`Base.Bag_HydrationBackpack`, left out with a warning), the corpse atlas and shadow, skeletons and later rot stages, flies, eating
  a corpse, looting it from the UI.

## Animation faults in a fight, the exercises and the timed actions (2026-12-24, Windows, 42.23)

What froze in a fight. The client stops the player for good when their tick gives an error, and stops a zombie for good (`suspended`) when
its tick or its contact with the player gives one. The port gave errors where the original goes on:

- A bite was refused unless the player stood, walked or aimed; the zombie that bit then never moved again. In the original
  `setHitReaction` only sets a variable and the player's action graph decides: `to_hitreaction.xml` is in the exercise, bump, get-up, window
  and collision states too, and a climb is finished first.
- The player stopped on an animation event or variable with no field in the port (the original ignores an event no state listens to), on a
  hit on a zombie climbing a fence or window, on a bump while climbing, getting up or at a window, on dying in one of those states, and on
  being pushed to another square while turning to a fence or window.
- An attack stopped the player too: a shove or a pistol whip as a sub-state, `melee` or `shoveAim` as the root state (a click before the aim
  began), a sprint into a wall or a tree together with another action, and `PlaySoundNoBlend` (the clapping).
- Ported for it: `IsoZombie.checkClimbOverFenceHit`, `checkClimbThroughWindowHit` and `climbFenceWindowHit` (the zombie falls on the far side),
  `attackFromWindowsLunge` on the real player (the bump, `BumpFallType`, `lungeFallTimer`), `forceStop` of the first timed action in
  `PlayerHitReactionState.enter` (a bite ends an exercise or a meal).
- Measured: `sh tools/oracle.sh zombieclimbhit` (eight hits on climbing zombies: before the climb, during it, after the fall, four
  directions, fence and window), identical. `real_player_asset_fight_never_stops` (120 random fights of 900 ticks on the player's graph) gave
  13 kinds of errors before and none now; `real_live_fight_never_freezes_anyone` (12 fights with six zombies in the client's own tick) left
  zombies suspended in `Attack` with the old rule and none now; the same fight over a fence passes too. All need the installed game.

The burpee that breaks the spine is the ORIGINAL's. A torso twist of up to 15 degrees stays after aiming (`IsoPlayer.allowsTwist`, `maxTwist`
of the state), and `Bob_Burpees` takes the head past the vertical: the twist of the spine then turns over for two frames. Measured:
`sh tools/oracle.sh exercisepose` (the bones of every exercise clip, with a twist of 0 and 10 degrees): identical; with 10 degrees the spine
bones turn 34, 68, 101, 135 and 169 degrees in one frame in both, with 0 the largest step is about 14. `LeftoverTwistProbe` ran the original
`IsoPlayer`: after aiming at 5, 10 or 15 degrees and letting go the twist stays, after 20 or 40 it goes to 0. The port keeps it so.

The character stood still while eating, drinking, reading, dressing, crafting or searching: the variables the timed actions set
(`PerformingAction`, `IsPerformingAnAction`, `LootPosition`, `FoodType`...) did not reach the simulated player. They do now
(`ExerciseRequest::others`), the animation's events go back to the action (`IsoPlayer.OnAnimEvent`), and aiming ends an action that says so
(`StopAllActionQueueAiming`). Checks: `real_player_asset_timed_actions` plays the `actions` nodes of the installed game whose conditions are
plain values (121 of 121, none still), and `the_mouse_opens_doors_and_drags_items` eats an apple in a session and is bitten out of push-ups.

Also new in the played game, each from its Java class:

- The item an action puts in the hands (`overrideHandModels`: the food, the book, the dumbbell; the `_Fluid` model of a vessel over half
  full), and the items attached to the body (`ModelManager.DoCharacterModelEquipped`: the weapon on the back, the tool on the belt), hidden
  under a jacket as the original does. `actual_static_models_in_the_hand`: 960 models of the game's items load, 54 of 54 places are on the body.
- Climbing through a window can go wrong (`ClimbThroughWindowState`): pushed back or down by a zombie on the other side, or a fall.
- Sitting on the ground (`PlayerSitOnGroundState`, `updateEnduranceWhileSitting`: `sh tools/oracle.sh playerendurance`), the gestures of the
  emote menu (`PlayerEmoteState`; the looped ones end with the cancel key) and the fidgets of who stands still (`IsoPlayer.updateExt`,
  `onIdlePerformFidgets`: `sh tools/oracle.sh idlefidget`, 25,200 cases). Which state follows which is checked by tests on the game's graph
  and clips (`real_player_asset_sitting_and_emotes`, `real_player_asset_idle_fidgets`), not by an oracle.

Seen in the window (a copy of a save, 1280x720, `--menu --menu-save anim --menu-lua <script> --capture-frames`, 1100 frames): sitting down,
getting up, clapping, burpees and an apple in the hand, no error of the player. The fights were run in the client's tick, not in the window.

- NOT PORTED: the mask of an
  `ItemReplacement` and the smart textures of a held or attached item (a dish's colour, blood, dirt), the weapon parts on an attached gun; the
  items attached to zombies; warming the hands at a fire (`PlayerSitOnGroundState.checkFire`); sitting on furniture and lying on a bed; sneezing
  and coughing with a cold (`DoSneezeText`); zombies in sight do not keep the hands still in `updateExt`; the looping sound of an emote
  (`PlayLoopingSound`: whistle, harmonica); `BlockTurn` in the knife's close kill; the climb out of a window with no floor behind it (`fall`);
  dragging corpses, forcing a door, fishing and petting, milking or shearing an animal (the player does the action standing: `request_exercise`
  leaves out the events and variables that would enter a state with no port); `SharedSkeleAnimationTrack` (far zombies share a pose); the clothing's defence of the
  live player's starting outfit; a lunge onto the headless stand-in; the `DoDeath`, `PlayDeathSound` and `SplatBlood` events, only in the
  close-kill and chainsaw deaths the port never starts; `ModelManager.execRuntimeAnimationScripts` (the game's only script makes two test
  clips no animation uses); the live reload of `AdvancedAnimator.checkModifiedFiles`; the vehicle lights of `ModelManager.update`.
- UNKNOWN: whether the original player's bone poses during a timed action's sub-layer equal the port's (each clip and the masked blend have
  their own oracles, `bonepose` and `maskedpose`; the whole is not compared); the prop bones turn 50 to 174 degrees in a tick when push-ups,
  sit-ups and barbell curls end, not compared with the original; the getting-up details
  `getUpQuick` and `SurfaceStandUp`; the animated objects of the world (trees in the wind, doors), not examined here.

## The `not ported:` lines of a normal game (feat/not-ported, 2026-12-24, 42.23, Windows)

The game's own clock now runs in a session (before, the loop called it and nothing happened), and what the ported states ask for is
answered or listed. `lua/ingame_members.rs` holds the members that need nothing, each with the reason read in the original's body (it is empty,
it is a debug option, or the window client does it, with the file); only the others are printed.

- By oracle, original against port, identical: `gametimeupdate` (`GameTime.update`, 16000 lines: the hour, day, month, year, the moon, the multipliers,
  the events' moments), `overheadtext` (`TextDrawObject`, `ChatElement`, `ActionProgressBar`: 9452 lines of sizes, clocks and queued draws),
  `moodlesui` (`MoodlesUI` in four sizes: slots, shaking, colours, the text under the pointer, 7862 lines), `visited` (now with the player's
  `WorldMapVisited.update` and `forget`, 97 lines).
- New in the game: the climate and the erosion follow that clock, and the clock and climate the world scene draws are the session's; the time
  is kept by the save; speech over the head, halo notes and the bar of a timed action; the mood icons at the right; the fades and the
  "game paused" text; the pause when the window loses the focus (option); the map's visited squares, in the save; the search mode's update;
  `UIManager.getSpeedControls`, `getMoodleUI`, `MoodlesUI.wiggle`, `IsoPlayer.getUsername`, `IsoGridSquare.isCanSee`, `isCouldSee` and `HasTree`,
  `RainManager.isRaining` (the rain barrels), `getOnlinePlayers`, `IsoObject.getAttachedAnimSprite` (a copy).
- Played on a save copy (muted, isolated profile): entering at 09:03, playing, leaving and continuing starts at 09:10; the paused text, the mood icons'
  object and the speech were seen or answered; of the 118 lines of the log before, 34 are left: 30 seen again
  with Continue, 2 for a save with `id_manager_data.bin` (`ObjectIDManager`; the save played had none) and 2 only a new game asks for (`generateChunks`, `SpawnBasementInChunk`; seen in the `new_game_enters` test, no new game was played in
  the window). Of the other 84, 48 are answered by the table and 36 by code or a corrected log. 5 more come only in a longer game; all are listed below or are another session's.
- Checks (2026-12-24, Windows): 24 oracle cases identical, `luagame` among them (one earlier run differed in the last bit of a menu size, on the
  original's side: its Java gave another value than in the main checkout and in the next run). Tests of engine, scene and client pass but the
  path-dependent goldens `luagame` and `msstartup` in a worktree. Clippy: nothing in this work's files, 8 older findings. Linux not run.
- The order of the mood icons is the registry's; the original's is that of a map keyed by identity hash, which changes from run to run.
- No oracle, by test or reading only: the fades and the paused text (`screen_fades.rs`, 2 tests), the pause on focus loss, the squares' visibility
  given to Lua (it is the lighting library's own answer, the one the world is drawn with).
- PLACEHOLDER: at the fast speeds the scene makes more steps of 1/30 s, at most a quarter of a second's worth a frame, so at 20x and 40x
  the zombies and the player can lag behind the session's clock.

Still printed, or a gap without a line of its own:

- Time and weather: in `GameTime.update` the helicopter's target, falling asleep and waking (`asleepTime`, `SleepingEvent`), the radio's
  transmissions and two-way speech; `checkHaveElectricity` (which sound a powered object makes); `LootRespawn.update` when the option is on.
- `IsoWorld.update` no longer prints as a whole; not done in it: `WorldSimulation.update`, `HutchManager`, `ImprovedFog`, the helicopter, the world
  emitters, `checkTriggers`, `ZombieGroupManager.preupdate`.
- World: items that age or run by themselves (`ItemContainer.addItemsToProcessItems`); `Meta.update` (hours since a zone was seen);
  `WorldSoundManager.update`; `GameEntityManager.Update`; `ObjectIDManager` (its file is not read);
  `WorldGenChunk.generateChunks`, `ZoneGenerator.genForaging`, `RDSTableStory.init`; `map_animals.bin` and `metagrid`
  are not written (what a save holds: last section); `FliesSound` and `CorpseFlies`.
- Losing strength and fitness by laziness: see "Experience and levels" (2026-12-26); not run.
- Vehicles and physics: `Bullet` (meshes and `WorldSimulation.create`), `VehiclesDB2.loadVehiclesInMeta`, `IsoCell.putInVehicle`: no driving.
- Animals: `AnimalPopulationManager.init` and `save`.
- Moods: the icons draw every mood, but only endurance, tiredness, hunger, thirst, load, food, bleeding, injury and pain change in the live player.
  Panic, stress, sickness, boredom, sadness, wet, cold and heat stay at zero there, so their icons never come.
- Drawing: the visited squares on the world map; `WorldMarkers` (arrows, homing points); `ModelOutlines`, `FBORenderOcclusion`,
  `FBORenderObjectHighlight`; the FPS graph; elements that follow the world in the UI list; blinking moods (the tutorial).
- Paths: `PathfindNative`: the client has its own path finder (`desktop_zombie_paths.rs`).
- Another session's: `ModelManager.update`, `execRuntimeAnimationScripts`, `AdvancedAnimator.checkModifiedFiles`.

## The right-click menu, building on the ground and looting corpses (feat/world-actions, 2026-12-24, 42.23, Windows)

- By oracle: `luamenu` (2280), the game's own `ISWorldObjectContextMenu` on every square around the player of a saved game: the options, submenus,
  their targets and tooltips, 1421 lines equal to the answer captured in the original's window. One save, one place, ground floor.
- Menu in the window: it opens 0.1 s after the click; an option and a submenu's option were clicked. A right click sets the speed back to 1
  (`UIManager.updateMouseButtons`). NOT PORTED: `setDragObject` of a moving object under the pointer.
- Building: `lua/building.rs` runs the game's `ISBuildIsoEntity` cursor, action and recipe. A wooden crate was built in the window: the ghost and its
  square, the hammering, 4 planks used, the crate drawn, with its container; then taken apart with the menu's Disassemble, its materials on the
  ground. By test: `build_a_crate` (mouse and Lua, both ways) and `a_built_object_is_saved`. No oracle compares the built object with the original's.
- NOT PORTED in building: props (`isProp`) and entities with components other than those `not_buildable` lets through are refused before the
  materials are used; an object on several squares is not taken apart (`IsoObjectUtils`); the ghost is drawn over the world, never behind a wall, and
  without a 3D model; the noise for zombies (`addSound`); `RecalcAllWithNeighbours` does the own square only; sheet ropes; regions (a closed
  player-built room is no room); breaking what was built; moving and rotating furniture. The build button is the left mouse button only.
- Corpses: they are in the loot window, their loot is rolled at the first look with the game's tables, and items were dragged from one to the
  inventory in the window (a corpse put there for the check). A continued game gave them nothing until now: its worker had no tables; it makes them at
  the first corpse (4 s in a slow build, on the worker's thread). By test: `loot_a_corpse`, `a_looted_corpse_is_saved`,
  `a_continued_game_gives_a_corpse_its_loot`. Not seen in the window: a zombie killed in play and then looted. NOT PORTED: grabbing and dragging a
  corpse, `OnCreate` of its items (the ID card has no name on it).
- Items on the ground were in the world, the loot window and the save but not drawn; since `feat/player-body` they are (see "Survival with the clock").
- A continued game changed its chunks in memory only; since `feat/chunk-save` they are written (see "The chunks of a continued game").

Checks of the three merged branches and of this one: the 224 oracle cases ran on `b5f5c8e8`, 218 identical (`metasounds` did not run then, and 3 compare nothing; corrected later); `fdlibm` (a HotSpot
difference) and `luagame` (the Java's last digit, line 11) are the known two (`luagame` was identical in the next run, on the merged code). Tests of engine, scene, client and content pass, clippy has no finding;
`zomboid-lua` has its 2 known failures (42.21 text). The ignored tests, run by hand: engine 40 passed and 6 failed, client 28 and 17, scene 24 and
8, content 1 and 3. Most failures lack a fixture or an environment variable; UNKNOWN for `actual_detachable_semiauto_families_and_native_roundtrip`,
`actual_pistol_rounds_and_magazine_conservation`, `real_window_material_factory` and `real_reported_door_interactions` (written for 42.21, the cause was
not looked for).

On the merged code 65 cases the work can affect ran again: 64 identical. `luabuild` depends on the run: in four runs in a row the ORIGINAL gave three
different answers (which of twine, rags and dirty rags it takes for a wall or a table), one of them the recorded golden, which the port gives every
time. UNKNOWN: what the original's choice depends on. A `FAIL` of this case with the golden unchanged is that, not the port.

## What a save holds, and what the port writes back (feat/saves, 2026-12-24, 42.23, Windows)

Read in `decompiled/` (`GameWindow.save`, `IsoWorld.init`, each class named) and in the port. "Kept" means the port leaves a file it does not
understand as it found it.

| File | The original | The port |
|---|---|---|
| `map_meta.bin` | every save: rooms (explored, lights, spawned), buildings (alarm, key, visited), safehouses, non-PvP zones, factions, animal pens, treasure maps, unique stories | now every save, all of it; before, a new game wrote a file the original could not read to its end, and a continued game never wrote it |
| `WorldDictionary.bin`, `...Readable.lua`, `...Log.lua` | every load: brought up to the loaded scripts, backed up and rewritten | now the same; before, a dictionary of other scripts was kept as it was and new types had no id |
| `id_manager_data.bin` | written only by a server; read when there (last id + 100) | not read (nothing ported takes ids from it), kept; a new game no longer makes one |
| `map_animals.bin`, `metagrid/metacell_*` | every save | read, not written: kept. The zones' junctions (`AnimalZones`) are not ported, so a rewrite would lose them |
| `reanimated.bin` | every save | written when empty; one with bodies is kept unread |
| `vehicles.db` | as vehicles change | kept; `VehiclesDB2.loadVehiclesInMeta` not ported |
| `zpop/`, `chunkdata/` | the native libraries | written when the game closes (seen in the run below); `apop/` kept |
| `player_buildings.bin` | the buildings players defined | read, not applied, kept |
| `important_area_data.bin` | server only | not applicable |
| `thumb.png`, `InGameMap.ini` | the picture of the save, the map screen's options | not written, kept |
| `mods.txt`, `z_outfits.bin`, `erosion.ini`, `isoregiondata/` | read and written | `mods.txt`, `z_outfits.bin` and `erosion.ini` read and written; `isoregiondata` read (its folder is made), not written |
| chunks (`map/<x>/<y>.bin`) | every chunk that leaves the map, and all on exit | the changed ones, but those the port cannot write back whole: kept (`chunkresave`, `continuedsave`) |
| `map_t.bin`, `map.bin`, `gos_*`, `radio`, `global_mod_data`, `map_symbols`, `map_visited`, `players.db` and the rest of `GameWindow.save` | every save | written (cases `gamesave`, `newgamesave`, `newworldstate`) |

- `map_meta.bin` (`IsoMetaGrid.savePart`, both parts). Case `mapmetasave` (35 lines identical): the whole file of an original save loaded and written back by both
  gives the same bytes, and so do made lists (safehouse, zones, factions, pens, treasure maps) read in versions 253, 223, 222 and 215.
  In a session (`tests/save_map_meta.rs`): a copy of the original's save, continued and saved, keeps its world lists byte for byte, and
  continued once more keeps the whole file. (That save is of an older map: the first rewrite changes rooms and buildings, in the original too;
  131 rooms and one building it does not know differ between the two in what they drew.)
- A file the port wrote before today ends without the treasure map block (20 zero bytes). It is recognised by that and gets the maps `StashSystem.init` gives a new world.
  If a file's lists cannot be read, the session leaves the file alone rather than write it without them.
- `Faction.load` and `DesignationZone.load` draw from `Rand` (a faction without a tag colour, a pen without an id): the port draws at the same places.
- The worker that streams chunks replaced the room and building tables of the live grid with its own copy, which undid what play had changed in them;
  it now keeps the live flags (`IsoTables::keep_live_state`, a unit test).
- `WorldDictionary.init`. Case `dictionarysaved` (402 lines identical: the bin, the readable text, the log, the error folder): the save's own
  dictionary; one that lacks items, entities, an object name and scripts and has other script versions; one with unknown, removed, obsolete and
  modded types; one with two types of one script (`GameEntityScript.setRegistry_id` takes one id: the original refuses the world, so does the
  port); no ids left; a file cut short.
- In both, an item the scripts no longer have keeps its id and is marked removed; it is reinstated when a later load has it. The port loads no mods, so
  a modded save played in the port has the mods' items marked removed, as in the original with the mods off.
- NOT PORTED: the original refuses to load an old world without a `WorldDictionary.bin`; the port makes a new one.
- Not modelled: the replacements `SafeHouse.load` makes for a zero creation date or an empty location (multiplayer). The animal pens of a save are
  kept and written back but the Lua zone panel does not list them. The port never starts a unique story, so that list only comes from the file.
- A building is marked visited when the player stands in it (`IsoPlayer.updateInternal2`), and the treasure maps' stashes inside it leave the list
  (`StashSystem.visitedBuilding`; case `mapmetasave`, every second building visited). Before, the port never marked one. The list is brought up to date
  when the game is saved, so a running session could still offer such a stash; nothing in the port chooses one yet.
- One game carried through both (2026-12-24, no mods, original 42.23 with `-nosound`, a Rosewood house, windows): a new game made by the port
  (`--new-game-trace`), continued and closed in the port, then continued by the ORIGINAL, played about a minute and closed, then continued and closed by the
  port. The original reached the world and saved with no error but the four `invalid room metaID` lines it also prints for its own saves; the
  character, house, inventory and clothes were there, and `WorldDictionary.bin`, `map_sand.bin`, `map_ver.bin`, `map_basements.bin`, `map_visited.bin`,
  `global_mod_data.bin` and the object id files came back byte-identical. The port read the original's save back: all 9976 buildings, all 91707
  rooms but three (an id twice in cell 25,33, which the original flips too), the lists, the time, and the character's hunger, thirst, fatigue and infection.
  Not compared: the chunk files, vehicles and animals object by object. `metadata.bin` was 2 bytes shorter from the original only because of `-nosound`.
- In that run zombies stood in the character's own house: only the trace does that. The session marks the start's rooms explored
  (`IsoBuilding.setAllExplored`; `tests/menu_session.rs`; 147 rooms in the file), but the headless scene of the traces is built without the menu's grid, reads only the
  building keys and writes the rooms back blank. The same save opened through `--menu` and closed keeps them (150 afterwards). A new game clicked
  through the menu's window was not taken to the original.
- Of the character the original had saved, the port drops modData `customName` of items with their script's own name (`InventoryItem::custom_name_entry`);
  the original makes it again at every load (`setCustomName`), so nothing is lost.

## The chunks of a continued game (feat/chunk-save, 2026-12-24, 42.23, Windows)

`Scene::save_changed_chunks` writes every chunk that changed, whether the session made it or read it from the save: what is built, taken apart,
looted, dropped, moved, opened or killed there is in the save. The menu starts a continued game with `--persist-worldgen`, as a new one.

- The rule for a chunk read from the save (`IsoChunk::writes_back`, at the load): it is written later only if its file is of version 249 or newer,
  undamaged (length, CRC) and read to its last byte, and the port has a writer for all it holds. Any other chunk, also one the port cannot read (vehicles
  inside the chunk file, debug saves, an unknown class, a newer version), keeps its file byte for byte, refuses changes, and the log says why
  ("its file stays as it is"). Vehicles and animals of 42.23 are not in the chunk files (`vehicles.db`, `map_animals.bin`): untouched.
- A whole save whose player the port does not write (`write_continued_player`: a version other than 253) keeps all its chunk files too, with a
  warning: what the player took would be in neither place (`new_game_save::writes_chunks`). Such a game changes its map in memory only, as before.
- Case `chunkresave`: the port reads every chunk of a save and writes it again unchanged; the original then makes the same bytes of the port's file
  as of the save's own. 361 chunks alike on the save of 2026-11-28, and again on the
  save `continued_world` went on with. The files are not equal byte for byte: the original changes them
  as well when it loads and saves (light switches follow their room, an empty list of attached sprites goes), and the port keeps the bytes of an unchanged
  item, where the original adds modData `customName` at each load. The case is about chunks of these saves; an object class none of them holds is
  covered only by `writes_back`.
- Case `continuedsave`: a copy of the original's save the port continued, with a container looted, the item dropped, two crates built (one on a
  square that did not exist) and a sofa taken away, loaded by both:
  122729 lines identical.
- Tests (`zomboid-scene/tests/continued_world.rs`): the same changes are there after a reload, every other chunk file is unchanged; a chunk of an
  older version, a damaged one and one of an unknown version keep their bytes and refuse changes while their neighbour is saved.
- Fixed on the way: the writer refused radios and televisions of the map (`DeviceData.save` is now used); a chunk keeps its last 1000
  floor blood splats, as `IsoChunk.Save` does.
- Differences from the original: it writes every chunk that leaves the map, the port only the changed ones; its hot saves
  (`ChunkSaveWorker.AddHotSave`) are NOT PORTED, so a crash loses what changed in the chunks still loaded, as it loses the player.
- NOT PORTED: `isoregiondata` is not rewritten after building. A mannequin's container cannot be changed.
- Checks: `chunkload`, `chunksave`, `corpsesave`, `gamesave`, `newworldstate`, `newgamesave`, `mannequin` identical; the tests of scene, client and engine pass
  but `luagame` and `msstartup`, whose hashes hold in the main checkout only (`msstartup` is identical to the original in the worktree;
  `luagame` differed there in the last digit of a few lines, the known difference between runs). `corpsesave` on a save that has the original's chunks too
  differs in one line: the id of a padlock saved with key id -1, which both draw anew at each load.
- Not checked: a continued game in the window, and in the running original.

### The loot at the edge of the map (feat/edge-loot, 2026-12-24)

- The original does not ask whether a chunk is new. `CellLoader` gives each object of the map its empty, unexplored container, and
  `LoadGridsquarePerformanceWorkaround.LoadGridsquare` fills, in any chunk that joins the map, the first container of the objects on squares
  without `overlayDone`, if it is not `explored`. Both flags are in the chunk file, so a chunk saved before that is filled by the next load.
- The port now does the same: chunks made from the map are saved with those empty containers, and `Scene::fill_new_chunks` looks at every chunk
  it may write, not only at those of this session. Chunks the port saved without any container before this change get theirs then too.
- Difference: the original fills a chunk when it joins the map; the port waits for its eight neighbours, so the outer ring is saved unfilled.
- Not as the original: an unexplored container that already holds something, or whose object has another container that does, is left as it is; the
  original adds loot to it.
- Test (`persist_worldgen.rs`, `a_continued_game_fills_the_edge_of_the_last_one`): a world is made and left, continued two chunks further east, and the
  containers of the old edge have loot; those filled before, one emptied by the player among them, keep their bytes; a third load finds the same.
- Checks: the tests of scene and client pass (run 2026-12-24).
- NÃO RODADO with this change: `sh tools/oracle.sh chunksave` and `sh tools/oracle.sh chunkresave` (the engine is untouched), and whether the original
  reads a save whose edge the port filled: `PZ_EDGE_OUT=<new folder> cargo test --release -p zomboid-scene --test persist_worldgen edge_of`, then
  `PZ_RESAVE_SAVE=<that folder> sh tools/oracle.sh chunkresave`.

## Java functions the Lua calls: roles, item fields, the map's styles (2026-12-24, branch `feat/lua-api`)

- `luarole` (116 lines): `zombie.characters.Role` made and changed by Lua, and a singleplayer player's role. `IsoPlayer.getRole` is nil there
  in the original too (only a server fills `Roles`), so a call on its result fails in both.
- `luaitemfields` (4371 lines): what one item of each kind answers and takes: condition, sharpness, ammunition (`AmmoType.getItemKey`), models
  (`getStaticModel`, `getWorldStaticModel`, food burnt, rotten or cooked), weapon, book and food fields, `setBreakSound`.
- `luamapstyle` (1115 lines): `UIWorldMap.getAPIv1` and `getAPIv2` beside `getAPIv3`, the bounds in cells and squares, the view after
  `addImages`, and `WorldMapStyleV1`/`V2` with their five kinds of layer, by hand and as the game's `MapUtils` makes them.
- All three on one saved player, Windows only. They have no test in `oracle_hashes.rs`, as the other cases over a save.
- `luabreak` (1641 lines): one item of each of the 100 `OnBreak` scripts the items name, broken in the hands, in a bag and on the ground: the
  pieces it leaves (type, id, condition, blood, sharpness, head), where they are, the hands, the draws. The save's copy of a piece on the ground
  follows what the script changes after the fall (`refresh_added`; a test in `menu_session.rs`).
- Found on the way: the sound of an item that breaks in a bag did not play (`InventoryItem.getPlayer` looks through the bags, `getOwner` does not).
- PLACEHOLDER: `IsoPlayer.isAttacking` is always false: the swing lives in the client's controller, which does not tell the session. So a weapon
  broken by a hit drops its pieces at the player's feet, not at the zombie's, and none stays in the zombie (`getLastHitCharacter` is not ported).
  The client's own fight breaks weapons on another path (`desktop_firearm.rs`, `player_inventory.rs`), which still runs no `OnBreak`.
- NOT PORTED there: `Food.setAutoAge` of a type put on the ground, `getBloodLevel`/`setBloodLevel` of a bag.
- The texture of a map style's stop is not compared (the probe has no renderer), nor `moveLayer`.
- NOT PORTED. Items: a weapon's active light, `spentRoundChambered`, `checkJam`, `setAmmoPerShoot`, `getColor`/`setColor`, `setID`,
  `getWeight`/`setWeight`, `getLootType`, the origin (`getOrigin*`), `setCondition(int, true)` of clothing, the drop sound of an animal's
  body, `Radio.getPlayer`, `addPage` out of order. Map: what the layers draw (the map still draws image pyramids only), symbols, markers and
  streets, `worldOriginX/Y`, `setBoundsFromWorld`/`FromData`, `getDataFileByIndex`, the renderer's options as objects.
- PLACEHOLDER: `getExtraItems` gives Lua a copy (`getModData` did too; see "Survival with the clock"); the break sound and the description stay on the Lua value and are not saved.
- Not looked at: `ItemVisual.getInventoryItem` (most calls of that name are on vehicle parts), `KeyRing` (the game never makes one),
  `ClimateFloat` (administrator and debug panels). `DeviceData`: see "Radios and televisions that play".
- `node tools/measure_lua_api.mjs`, before and after (functions the Lua calls, 4649): answered in some class 2113 -> 2292, in all 1394 -> 1490;
  call sites 45852 -> 47151 of 56259. "Answered" counts names, not proven behaviour.

## The saves and the Java functions of the Lua, merged (2026-12-24, 42.23, Windows)

`feat/saves` (`f7fe45c1`) and `feat/lua-api` (`4c923a2f`) on `1635ada4`. On the merged code (`2a6c26ba`): every oracle case of the two branches and
their neighbours is identical to the original, with two notes. `luabuild` differed because the original's answer changes between runs; the port's
answer is the recorded one. `luagame` differed in the last digit of 9 lines in one run and was identical in the next. Tests of engine, scene and
client pass, except the recorded hashes of `luagame` and `msstartup`, which hold a path of the main checkout; clippy ended without error. NOT RUN: the
ignored tests, Linux.

Afterwards, in the main checkout on `15d8bbe3`: the whole oracle suite, 231 cases: 227 identical, `fdlibm` differs (the known HotSpot difference), and 3 compare nothing
in a normal run (`luaexpose` measures, `menucharacter` is a diagnostic, `corpsesave` needs `PZ_CORPSE_SAVE`);
`luagame` differed in the last digit while another session ran the same case, and was identical alone. The Lua warnings are those of the real client (22 kinds). In the window, on
copies of saves: a crate built and taken apart from the menu; an axe that breaks leaves its handle in the hand, its head and splinters on the ground; leaving
and continuing (a save of version 253) brings back the player, the items, the broken axe and the hour. What was on the ground is lost, as said
above. A save of version 249 (42.21) could be played but not written on leaving until "Leftovers of the map and the farm" below.

## Survival with the clock: the body, sleep, weather, items on the ground, appliances (feat/player-body, 2026-12-24, 42.23, Windows)

Two kinds of claims here. RUN: an oracle compared the port with the original on the commit named. NOT RUN: written from the Java, reread against it and
compiled (`cargo check --workspace --all-targets`), never executed. By the user's decision of 2026-12-24 the tests of the later parts wait for
one battery; until then nothing marked NOT RUN is known to behave as the original.

### RUN

- The body (`8e5c6def`, `40e54075`, `787fc020`): needs, moodles, `BodyDamage.Update`, nutrition, wet clothes, sweat, colds, sneezes, eating, drinking and
  medicine. `playerday`: 24 scenes of a character with and without the traits that change the needs, over hours of game time,
  369 lines identical on `787fc020`. On `40e54075`: `body` 738, `moodlesui` 7862, `playerneeds` 95, `luabody` 903, `luatreatment` 3757,
  `luaitems` 8459, `gamesave` 2992, `luameal` 3787, `playerendurance` 98, `playerconsumption` 294, `playerdrink` 331, `zombieai` 37093, `zombieattack` 24608,
  all identical. They have not run again on the commits after those.

### NOT RUN

| Part | Code | What will check it |
|---|---|---|
| sleep and rest from the game's menu: `SleepingEvent`, the bed types, time while asleep, nightmares, waking | `ai/sadistic_ai_director/sleeping_event.rs`, `lua/` | `sleepingevent`, `playersleep`; `menu_session the_player_sleeps_and_wakes_up` |
| the needs survive leaving and continuing | | `player_resave` |
| clouds, fog, snow, rain (`IsoWeatherFX`), `ImprovedFog`, splashes, the lightning's flash | `iso/weather/fx/`, client `weather_renderer.rs` | `weatherfx`; unit tests |
| items on the ground drawn with their models (`ItemModelRenderer`) or icon | `core/skinnedmodel/model/item_model_renderer.rs`, client `ground_items.rs` | `itemmodel`; unit tests |
| ageing, rotting, freezing, thawing, heating, cooking and burning of food (`Food.update`, `updateAge`) | `lua/appliances.rs` | `luafood` |
| fridges, freezers, stoves, microwaves (`IsoStove`, the containers' temperature), plugs, the power cut while playing | `lua/appliances.rs`, `lua/object_power.rs` | `menu_session a_stove_heats_and_a_fridge_cools` (skips if the save has no kitchen near the player); no oracle |
| generators (`IsoGenerator`): fuel, wear, what they power, their electricity for lights, switches and containers, saved with the chunk | `lua/generator.rs`, `iso/iso_chunk.rs` | `menu_session a_generator_powers_its_square_and_burns_fuel`; unit tests |

```sh
sh tools/oracle.sh sleepingevent; sh tools/oracle.sh playersleep; sh tools/oracle.sh weatherfx
sh tools/oracle.sh itemmodel; sh tools/oracle.sh luafood; sh tools/oracle.sh newgamesave
cargo test --release -p zomboid-engine --test menu_session --test player_resave
cargo test --release -p zomboid-engine --lib && cargo test --release -p zomboid-scene && cargo test --release -p zomboid-client
```

The five new cases have no golden hash; their tests in `oracle_hashes.rs` are `#[ignore]` until the original has run.
A chunk of a continued game with a generator or a switched stove is written by the same writer as before (`chunk_save_writer.rs`, class 22 is new): `chunkresave` must run again.

### Left out, or not as the original

- The body: `updateLOS` (darkness of the head's square, the jump scare, the return to speed 1); mud is always none; stress from sounds; the size of a room is its area; the own weight of a partly eaten food; the cough of a smoker; the drying of worn clothes by the air
  (only a dryer dries what is not worn); `removeOnBroken` garments that get wet; filters of gas masks and air tanks; the words and animation of a sneeze; dirt; the wet
  weight of clothes; beds of shelters; vehicles.
- Sleep: zombies that break in, music, sitting on furniture, `save(false)`; zombies and sounds keep
  their pace. The place of `SleepingEvent` and `IsoGenerator` in the exposed Lua table was added by hand: UNKNOWN whether the original's order is the same.
- Weather: `FBORenderSnow`'s tile choice (`iso/fbo_render_chunk/fbo_render_snow.rs`) and `IsoPuddlesCompute.computePuddle` (`iso/iso_puddles_compute.rs`) are
  ported with unit tests, without an oracle; both are drawn since (see "Snow on the ground" and "Puddles"). Still out: the sky box, moving water, flares; the flash does not brighten the daylight's strength. Fog rectangles, splashes and
  the flash have no oracle.
- Items on the ground: UNKNOWN: which side of a triangle is drawn, the depth of an icon. All are drawn in one pass before the player. No
  `HighResDepthMultiplier`, weapon parts, highlight, ghost of the item being placed, `WorldItemAtlas`. The random look of a garment not seen yet is its first. An item that
  rots where it lies changes its picture only when its chunk does. `itemmodel` leaves out clothing and fluid containers.
- Food: no hatching eggs, compost, fluids' heat, cooking sounds or `isTainted`; food
  that no script has looked at since the load is not processed; the list is walked every frame, not every ten ticks for `finishupdate`.
- Appliances: car battery chargers, fuel pumps. Taps and the water cut were ported before this branch and did not change.
- Generators: the order of `getItemsPowered` is the port's. Since
  `feat/rest-survival`, NOT RUN: one that the map or its loot places becomes an `IsoGenerator` when the session reads its chunk (only these sprites of
  `MapObjects.OnNewWithSprite`; the other `MapObjects` files still do not run, and `OnLoadWithSprite` neither); its noise reaches the zombies through the
  vehicles' queue; the air of its building is toxic (kept by the session, sent to the body with the clock) and a gas mask or an SCBA protects
  (`isProtectedFromToxic`, the filter drains). Since the second part of
  `feat/rest-survival` `IsoBuilding.isToxic`/`setToxic` answer Lua and the noxious smell moodle goes to its highest level.
- Washers, dryers and combinations (`lua/laundry.rs`), plumbing: the machines switch on, use water, wash blood and dirt, clean what has
  `ItemAfterCleaning`, dry and turn what has `ItemWhenDry`, make their noise and stop after 90 minutes; `setUsesExternalWaterSource`
  and `useFluid` for `ISPlumbItem`. Since the fire pass also the washer's `ClothingWasherLoaded` sound parameter, the blood of a washed bag and the loot window's rules of a running machine
  (NOT RUN). Not ported: a combination's change of the container's button before the next look.
- Alarm clocks (`appliances::update_alarm`): they ring, make their noise for zombies and wake the player, only those the player carries or
  a script set. `building.forceAwake` wakes a player in one of the building's rooms (the original takes the whole rectangle).
- Fire (`iso/iso_fire.rs`, `lua/fire.rs`): `IsoFireManager.StartFire`/`StartSmoke`/`explode`, the stack of 75, the stages, the spread, the burnt tiles of
  `BurnWalls`, the save (class id 32), the lamp, fireplace and barbecue fuel, the worn generator, burnt food and metal in a microwave, the burning player
  (`FireCheck`, `ReduceHealthWhenBurning`, `SetOnFire`), `square:haveFire`/`stopFire`, `OnNewFire`, `OnGridBurnt`. The flames, their
  depth and their sounds came later (section "Fire and flies"). Not ported: corpses and zombies burning, sheet ropes and window sheets, the other squares of a
  multi-square object, explosive items in a burning container, `perm` fires, the flame on the burning player. No oracle; not compared with the original.
- Also since the fire pass (NOT RUN): the improvised gas mask's icon, the hearing of worn items for alarm clocks, `MapObjects.OnLoadWithSprite` and
  `LoadGridsquare` for every chunk the session takes in (`lua/map_load.rs`; a chunk read again runs them again).
- Zombie intruders in sleep: `SleepingEvent.zombiesInvasion` is never assigned in the original and `forceZombieEvent` only comes from the four-argument
  `setPlayerFallAsleep`, which no vanilla Lua calls, so `spawnZombieIntruders` does not run in vanilla and is not ported.
- Puddles: `IsoPuddles.update` in the session (wet ground, mud, size of the puddles), without the wind.

RUN (port only, never compared with the original): `tests/survival_generator_script.lua` and `tests/survival_laundry_script.lua` through
`pz-dump luaticks ROOT scratch save script`; the same text is meant for the original's window.
- `InventoryItem.getModData` now gives Lua the same table as long as it holds it, and what Lua writes is saved with the item.

## The windows of a game (2026-12-25, branch `feat/ui-windows`, 42.23)

The original Lua runs; these are the Java classes behind it. **NÃO RODADO**: nothing here was compared with the original
except `mapclipper` (below). The code and its tests compile on Windows
(`cargo check --release --all-targets` of the engine, scene, client and web crates); no window was opened with it.

| Window | Ported | Not ported |
|---|---|---|
| World map, minimap | map data, layers, visited areas, grid, markers, player, street names, symbols and notes (a stash map's own too), the street label | the editors (streets, debug layers), the player's 3D model (PLACEHOLDER: the square; the original draws it only with the `PlayerModel` map option, off by default and reachable only through the debug/admin options panel), sharing symbols, animal tracks |
| Health, character | the panels, body parts, protection, clothing, skills | the debug cheats (`addHole`, `addBlood`, `setDirt`...), another player's health (network) |
| HUD, tooltips, inventory menu | `item_menu.rs`, `item_tooltip.rs`, `window_items.rs`; vehicles' containers and seats (`vehicles/exposed.rs`); `getFreezerPosition` from the sprite; `doesVehicleDoorNeedOpening` | ammo per shot (PLACEHOLDER: `getAmmoPerShoot` stays 1, a burst spends one round) |
| Item on the ground with the 3D cursor | `placement.rs`: offsets, extended placement, lines, circles; `Render3DItem`: the item of the cursor drawn with its model by the items-on-ground renderer (NOT seen in a window); `disableErosion` | the gizmos of `ISExtendedPlacementUI` |
| Pause, load screen | `deleteSave`, `renameSavefile`, `manipulateSavefile`, `setSavefilePlayer1`, `loadCurrentGameBinFile` | `Core.ResetLua`, mods |
| Death | `player_death.rs`: the events, what the hands drop, the music, `ISPostDeathUI`; `respawn.rs`: the new character of `ISPostDeathUI` in the same world (`setPlayerMouse(nil)`): the corpse with its inventory at the moment of death (the living model is no longer drawn), the new spawn's room and building explored, players.db row 1 replaced, the world scene made again at the new spawn | a second player; no reanimation; the fall, the hair and the blood of the corpse are compiled only (see "The player's death (2026-12-26)"). RAN in both windows before that on 2026-12-26 (see "The two windows side by side") |
| Firearm radial | the menu; `firearm.rs`: jams, spent rounds, fire mode, `ReloadSpeed`; `setAimingDelay` reaches the scene's shot and `getAimingDelay` reads it back | `Hook.Attack` from the attack button: the scene's `desktop_firearm.rs` shoots, sounds and spends the round itself; `attackHook` called by a script works (`DoAttack`) |
| Moving furniture | `moveables.rs`: pick up, place, rotate, scrap; radio devices; the info window's text; the generator (`generator.rs`) and tree constructors; a placed or removed object relights at once; a smashed window sounds; `removeBrokenGlass`/`setGlassRemoved`; `addFloor`'s roof check and the squares below; `haveRoofFull`; a mannequin item of an earlier session (read from the item's saved bytes, NOT RUN) | `IsoBrokenGlass.new` (no `media/lua` calls it), the feeding trough (animal troughs: no object kind, no save writer), entity components of placed furniture, the regions of `addFloor` (branch `integra/lua-saves`), squares made below it, `DesignationZoneAnimal`; a smashed window's alarm and zombie noise; UNKNOWN: whether a placed window reroutes the scene's collision (not measured) |

`deleteSave` and the load screen's repairs only touch what is inside the profile's `Saves` folder; a link is removed, not followed
(the original empties the folder a Windows junction names).

RAN in the port only (`pz-dump luadoors`, no `pcall` error; NOT compared with the original): `tests/luamoveables_script.lua`,
`tests/luabuilding_script.lua`. They take no golden hash until run in the original's window.

Measured: `sh tools/oracle.sh mapclipper` on Windows, 16990 lines identical (offset and triangulation of `libPZClipper64`), on
branch `feat/ui-map-clipper` before its last comment-only commits.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cargo test -q --release -p zomboid-engine
cargo test -q --release -p zomboid-engine --test menu_session the_map_opens_and_a_dead_player_gets_the_death_screen
cargo test -q --release -p zomboid-scene -p zomboid-client
cargo clippy --release -p zomboid-engine -p zomboid-scene -p zomboid-client --all-targets -- -D warnings
sh tools/oracle.sh worldmapview
sh tools/oracle.sh mapstreets      # probe never compiled
sh tools/oracle.sh mapsymbols      # probe never compiled, no golden yet
sh tools/oracle.sh mapclipper
sh tools/oracle.sh zonetriangles   # earcut changed under it
sh tools/oracle.sh gamesave
sh tools/oracle.sh inventory
cargo run --release -p zomboid-client -- .. --mute   # M: map, H: health, Esc: pause
```

## Vehicles in the game (feat/vehicles, 2026-12-24, 42.23, Windows)

Decision: the physics is the game's own `PZBullet64.dll`, not a port of Bullet. `native/bullet_bridge.rs` runs it in the game's own
`jre64/bin/java.exe`, as `population_bridge.rs` runs `PZPopMan64.dll`: `tools/bullet_bridge` declares the native methods (our own source, no game
code) and is built ahead. Why: the library is a changed Bullet (its own vehicle controller, chunk shapes, constraints) with no source, so a port could
not be compared step by step. Everything the Java side does (forces, masses, wheels, speeds) is ported.

- Measured with a probe of the bridge on this machine, before the Rust side existed: a car settles, drives to about 101 km/h and steers; 140 to 210 us a
  frame. That is an experiment, not a comparison with the played game.
- Known difference: `onVehicleConstraintImpulse` arrives after the frame's last sub-step, where the original breaks a tow inside the step.
- A new chunk decides its cars as `IsoChunk.AddVehicles` does: zone, `VehicleType`, place, turn, script, skin, colour, key id. Until they are drawn
  this changes nothing on the screen, but it takes the draws of the original from the chunk's generator.
- `VehicleSpawner.checked` lists the cars of the chunks this run loaded, where the original keeps the ones of the loaded cell.

In play (`crates/zomboid-engine/src/zombie/lua/vehicles/`, one file per part of `BaseVehicle`): vehicles of new chunks and of `vehicles.db`, their models
with skin, rust, blood and lights; seats, doors, windows, locks, keys and hotwiring through the game's own Lua (radial and context menus); containers in
the loot window; `CarController`, `EngineRPM`, tyres, brakes, battery, fuel, lights, horn, alarm, the dashboard; towing; repairs (`FixingManager`, in `lua/item_repair.rs` since the merge) and
the mechanics window's Lua; `BaseVehicle.save` and the rows of `vehicles.db`. A vehicle collides with walls and vehicles (the library), objects, trees
and fences (`object_hits.rs`), zombies and corpses (`pedestrians.rs`, `iso_zombie_vehicle.rs`); characters and zombies on foot go around it.

None of it has been compared with the played game. Of its tests only `vehicle_drive` has run (2026-12-25, passes: the parked police car had stood in the
driven car's way; 3 s of throttle give the 35 to 39 km/h that `CarController`'s forces predict, the original's own speed is UNKNOWN until
`tests/vehicle_drive_script.lua` runs in its window); no client has run with it. Differences written on purpose:

- A zombie's hit by a vehicle is applied in its next update. It falls as a ragdoll while the physics library runs (see "Ragdolls and hits").
- Chain-link fences bend and collapse (`BentFences`, `lua/vehicles/fences_bent.rs`, 2026-12-25). Not ported: a player on foot under a collapsing
  fence, `MapCollisionData.squareChanged`, `IsoRegions.squareChanged`. `vehicle_drive` bends a fence six squares long through
  `BentFences:bendFence` and finds the sprites of `BentFences.lua`; no fence has been hit by a car in a run.
- A new vehicle's key goes to the ignition, the glove box, a hiding container, a zombie on the square or the ground, as
  `addKeyToWorld` says; a zombie's key is in its corpse (`itemsToSpawnAtDeath`). The zombies are the host's list (in its order),
  none counts as a skeleton, and their corpses hold nothing else (`DoZombieInventory`'s clothes and loot are not ported). No key
  has been looked for in a run.
- The raised road ramps and the vehicles' meshes have their shapes in the physics (`core/physics/physics_meshes.rs`, `Bullet.initPhysicsMeshes`):
  oracle `physicsmeshes`, OK, 180 lines identical (Windows). No car has driven up one in a run.
- The way around a vehicle is a search over squares, not `PolygonalMap2`'s visibility graph. Zombies run `CollideWithObstacles` only near a vehicle.
- Sounds (`sounds.rs`): the vehicle's own emitter, the loops of `VehicleSounds` and the hits on characters and bodies. The road material never tells of
  snow or puddles. The dashboard radio turns on and off, keeps channel and volume, tells `ZomboidRadio` what is listened to, drains the
  car battery with the engine off and stops without power (`vehicle_drive`); its programmes, text and static are written
  and seen, not compared ("Radios and televisions that play"). The music gets `VehicleHitObject`, `VehicleCrash`, `VehicleHitCharacter`, `VehicleHorn` and
  `AlarmNearby`, `VehicleFailsToStartWithZombiesTargeting` and `VehicleStartsWithZombiesTargeting` (the client's `updateLOS`
  counts the near zombies after the player; not heard: nothing of it ran in a window).
- Headlights and the lightbar light the world as well as the vehicle's model since 2026-12-25; nothing of it has run (next section).
- An empty fuel pump may get its "out of gas" sign, and a pump powered by a generator fills; neither has run.
- `VirtualVehicleManager` (2026-12-25, `host.rs`): a vehicle whose chunk goes with its engine running, alarm or siren on
  goes on away from the player: parts, engine (fuel, its noise for zombies), alarm and the siren's noise; it comes back with
  that state, and is written to `vehicles.db` when it goes quiet and on save. `vehicle_drive` unloads the flashing police car
  and reloads it. Not ported: the sounds heard from it, its wheel on the world map, and the rows marked `inMeta` when a game
  is loaded (they wait until their chunk is loaded).
- Not ported, and what each needs: animals in trailers (the animal system); sky reflections; the shudder of a tree a car
  touches (`BaseVehicle.damageObjects`; the drawing exists: "Hit trees and doors shake (2026-12-27)").
- Part animations: in 42.23's scripts only `vehicle_car_modern_martin` and `vehicle_car_sports_ez` give their doors, hood and
  trunk a clip (`anim = ..._closing`); the other vehicles' `anim` blocks of doors only name a sound and the character's clip.
  `playPartAnim` keeps the clip, and the renderer does not skin vehicle models, so those two vehicles' parts do not move.
- A car destroys the crops under it (`checkForIntersectingCrops`, `destroyThisObject`):
  `vehicle_drive` sees `SFarmingSystem.destroyPlant` asked for. `IsoGridSquare.getModData` is not ported on this branch, so
  `SFarmingSystem:plow` itself fails: no real furrow was trampled.
- A save of version 249 (42.21) is read but its `vehicles.db` is not written.

NOT RUN, everything below (`vehicle_resave` needs a save of 42.23 in `profile/Saves253/<mode>/<save>`; the zombie changes ask for `zombieai` again):

```sh
cargo test --release -p zomboid-engine --test vehicle_resave
cargo test --release -p zomboid-engine --lib vehicle_save
cargo test --release -p zomboid-engine --lib fixing
cargo test --release -p zomboid-engine --lib iso_zombie_vehicle
cargo test --release -p zomboid-engine --lib pedestrians
cargo test --release -p zomboid-engine --lib collide_with_obstacles
sh tools/oracle.sh zombieai; sh tools/oracle.sh zombiesense
cargo test --release -p zomboid-engine --lib bullet_bridge
cargo test --release -p zomboid-engine --lib vehicle_type
cargo test --release -p zomboid-engine --lib quadrangles_intersection
cargo test --release -p zomboid-engine --lib spawned_vehicle
cargo test --release -p zomboid-engine --lib core::physics
sh tools/oracle.sh vehicles; sh tools/oracle.sh vehload; sh tools/oracle.sh chunkloot
```

## The light of vehicles and flashlights (feat/vehicle-lights, 2026-12-25, 42.23, Windows)

- `lighting_colour.rs`: the torch pass of `Lighting64.dll` (`0x180007c40`, `0x18000ad40`, `0x18000b180`, `0x180007a70`, `0x180009600`), read from the
  disassembly of the 42.23 library (sha256 `1866188d...e773`). From the torch's tile it walks the player's level through open edges, up to the torch's
  distance; it adds light to the squares the player can see, and puts entries with flag 2 in the lists of `getSquareLighting`.
- `lighting_lights.rs`: `LightingJNI.checkLights`' torches (`check_torches`, `player_torches`) and the lamps that move (`MovingLights`).
- `lua/vehicles/lights.rs`: `TorchInfo.set(VehiclePart)` for each light that is on, `BaseVehicle.updateWorldLights` / `removeWorldLights` with the four
  lamps of the lightbar and the script's `leftCol` / `rightCol`.
- The flashlight: `getActiveLightItems` (secondary hand, primary hand, attached items, four at most) of the session's player; not when dead, and in a
  vehicle only while aiming. `calculateVisionCone` and `updatePlayer` now take their vehicle branch, so headlights keep the view 36 degrees wide.
- Limits: `isLookingWhileInVehicle` is always false; `addTempLight` is not
  ported; the look angle is the model's, without twist or head look; a placed lamp's id is not the original's (they start at 17, after the torches of
  the players), so where the original's ids happen to meet, a square's list differs. Since `feat/rest-survival`, NOT RUN: a weapon's attached torch
  (`HandWeapon.activeLight`) lights as its part's script says, `IsoPlayer.getTorchStrength` answers, and a fireplace saved as burning is a lamp.
- UNKNOWN: the pass has only been read, never compared. The frame in which the library first uses a new torch is assumed to be that of `addLight`.

NOT RUN, everything below:

```sh
sh tools/oracle.sh lightingtorch     # new: the torches of the original library against the port; writes the golden hash
sh tools/oracle.sh lightingcolor; sh tools/oracle.sh lightingmemory; sh tools/oracle.sh modellights   # the pass they share
cargo test --release -p zomboid-engine --test oracle_hashes lighting
cargo test --release -p zomboid-engine --lib lighting_
cargo test --release -p zomboid-engine --lib torch_strength
cargo test --release -p zomboid-engine --test vehicle_drive    # now with headlights and a police car
cargo test --release -p zomboid-scene
```

In the window, never looked at: a car's headlights at night, a police car's lightbar, a flashlight in the hand.

## Edge loot, survival, windows and vehicles, merged (2026-12-25, 42.23, Windows)

`feat/edge-loot` (`3725a1ea`), `feat/player-body` (`951e0823`), `feat/ui-windows` (`e6f316f4`) and `feat/vehicles` (`1fd225ed`) on `f148cf9d`.
`feat/vehicle-lights` (`1c5f5a96`) joined later the same day. RUN on the merged code: `cargo check --release --workspace --all-targets`, without error. NOT RUN: every test, every oracle, clippy, the
window, Linux. What the sections above call identical was so on the branch they name, not here.

- `Fixing` and `FixingManager` had two ports. `lua/item_repair.rs` and the `scripting/objects/fixing.rs` of `feat/ui-windows` stay; the
  mechanics window uses them too, and nothing has run it with them.
- `exposed_table.rs` was merged by class name (446 exposed classes): do not regenerate it.
- The save made while the game goes on (after sleep) writes the vehicles (`host.rs`, `save_in_game`), without ending their sounds.

## Leftovers of the map and the farm (2026-12-25, 42.23, Windows)

Ported: the hot save (`ChunkSaveWorker.HotsaveAncilliarySystems`: changed chunks, player, meta grid, time, world map, entities while the
game runs); the writing of `isoregiondata` (`IsoRegions.squareChanged`, `IsoRegionWorker`, `DataChunk.save`) for what a script builds or takes
away; the player of a save of version 249 is written back in the present version; the clothes of a mannequin as a container;
`IsoObject.transmitModData`, `IsoGridSquare.getModData`/`hasModData`, `ColorInfo.equals`, `Clothing.getWetness`, `GameTime.getNightsSurvived`,
`ClimateManager.getSeasonName`, `IsoWorld.getWeather`/`setWeather`.

Captured from the original's window (42.23, a copy of one save, 2026-12-25), only the sha256 is kept:
- `luafarming`: furrows, seeds, water and the ten-minute step (`tests/luafarming_script.lua`, with `ZombRand` replaced on both sides by one
  fixed sequence, so the draws of the original's generator are not compared).
- `isoregionwrite`: the 50 files of `isoregiondata` after one wall `carpentry_02_101` is built at 8030,11554,0; the scene test
  `a_built_wall_writes_the_regions_the_original_writes` compares the port's files.

RESULT (Windows): `sh tools/oracle.sh luafarming` printed `OK   luafarming: 145 lines identical to the captured answer`; `cargo test -p zomboid-scene --test
continued_world` passed (4), with the 50 region files byte-identical. One save, one wall, one place: other maps and levels are UNKNOWN. The empty squares
that `IsoChunk.loadInMainThread` makes at a chunk's edge are not in the port's chunks; the region files count them (`max_level`).

Left out, or not as the original:
- The region files wait for the save of the changed chunks; the original's worker thread writes them at once.
- What the scene itself changes (a wall a zombie breaks) reaches no region file.
- An unexplored container at the edge of the map that already holds an item gets no loot (`new_chunk_loot.rs`).
- The mannequin's container has no test of its own.

## Traps, fishing and foraging (feat/rest-activities, 2026-12-25, 42.23, Windows)

Compared with the original's own window on 2026-12-26 (the same script as a mod on a copy of the same save, `tests/luatraps_script.lua`,
`tests/luafishing_script.lua`, `tests/luaforaging_script.lua`; `ZombRand`/`ZombRandFloat` are replaced on both sides by one fixed sequence).
No golden: each run differs in the clock (frames) and in the draws of the Java `Rand`.

- Traps: 199 lines, identical but for `lastUpdate` (1.5e-4 h, the clock) and what two broken traps left on the ground with the fixed sequence's
  position after it (`Base.Wire`, a second `Base.Nails`): a draw of the Java `Rand`, not checked further.
- Fishing: 96 lines, identical but for the frame of the bite (625 against 624) and what follows from it in the 4th digit. Found by it and fixed:
  `instanceItem("Base.WaterBottleEmpty")` made a full bottle (InventoryItemFactory empties the container of a type found without its `Empty`).
- Foraging: the 78 lines captured (the original's file was cut there) agree in kinds, counts, sizes, times and experience; the squares of the finds
  differ (drawn by the Java `Rand`) and with them `valid`; the vision's 7th factor is 0.9977 against 0.9978 (the light of the moment).

Run on 2026-12-25 with `pz-dump luaticks`: the three scripts reach their end with no Lua error and no missing Java function. Traps: placing,
bait, a catch, emptying, taking back, destroying, the menu, the noise makers. Fishing: rod, cast, bite, reeling, a fish in the inventory with its
experience, net, chum. Foraging: 17 kinds of zone, finds, picking up, markers, the window. pz-dump has no camera, so the foraging script answers
0 for `isoToScreenX/Y` there. Tests: 38 of the touched modules, `a_placed_trap_is_saved` (the trap and its bait reach `gos_trap.bin`) with two
more of `menu_session`, 4 of `continued_world`; clippy `-D warnings` on engine and client. Not run: the whole battery, the reload of a placed
trap from Lua (`IsoTrap` has its own round trip test), and each commit of the branch compiled by itself (only the tip was).

What the three share: the zones of `IsoWorld.metaGrid` for Lua while the world runs (`lua/live_zones.rs`: `getZones`, `getZoneAt`,
`registerZone`, `Zone.contains/intersects/pickRandomLocation`...). The session lends its meta grid to Lua for good and takes it back around
its own uses.

- Traps: `STrapSystem`/`CTrapSystem` over the global objects, as the farm: placing, bait, the ten-minute and the hourly step, the catch, checking,
  taking away, the experience. The devices of `zombie.iso.objects.IsoTrap` (`lua/iso_trap.rs`): put, taken, timer, sensor (of the player), remote
  control, noise, its save (class id 19).
- Fishing: `FishSchoolManager` in the session (abundance, trash, chum, noise, daily seed), `IsoWaterGeometry`, the rod's states with the
  character's `AiState::Fishing`, the bobber and the line drawn by the UI, net and chum, the experience.
- Foraging: the search mode with the finds of a zone, spotting, picking up and `OnItemFound` (the experience); `IsoMarkers` and
  `WorldMarkers.PlayerHomingPoint` (`lua/foraging.rs`); the search window. UI elements that follow the world are drawn now
  (`ingame_host.rs`, `ui_elements`), which other windows with `setFollowGameWorld(true)` gain too.
- The aim key is a state of its own (`CharacterInputComponent.isAnyAimKeyDown`), apart from "is aiming". `IsoGridSquare.isFree` keeps its
  answer until `RecalcProperties` and `isNotBlocked` asks it. Each of the port's two copies of the world keeps its own answer.
- A device with a model is drawn on the ground as its item, as `IsoTrap.render` does. Compiled, never looked at.
- `ClimateManager.getSeason` gives the climate day's own season once there is one, else ErosionMain's; `GameTime.isDay` asks it too. CORRECTED:
  the header of `exposed_sprites.rs` said that `ErosionMain.mainTimer` does not run in single player; `ingame_time.rs` runs it every ten
  minutes and writes `erosion.ini`. Only the Lua method of that name is not ported (only the debug demo of erosion calls it).

Blocked, with the reason:
- Live animals: a trap's catch taken alive (`STrapGlobalObject:addAliveAnimal`), tracks (`IsoAnimalTrack`, `getAndFindNearestTracks`): the
  session has no animals.
- An explosion's hits on the player, the zombies and the animals are in `lua/trap_hits.rs` (see "Ragdolls and hits").
- `getLightLevel` and `getDarkMulti` are PLACEHOLDER 1: the dark does not hide a find.
- The search mode's blur, grey and dark ring are kept as values and not drawn by the client.
- The finds' pictures are drawn over the world, without a depth test: PLACEHOLDER. An item's model does not fade with the distance.
- The rings of a shoal on the water (`FishSchoolManager.generateSplashes`), a splash's drawing, the controller's fishing (`isJoypadRTPressed`,
  `getJoypadAimingAxisX`), multiplayer (`sendForage*`, `transmitBigWaterSplash`).
- Zones registered in play (`ForageZone`, `Fishing`) are not written to `map_zone.bin`; the finds of a zone are in the global mod data, and
  the zone is registered again when the player searches there.

To run, once each, against the original's window (a mod with the script's text and `emit` as in `tools/oracle.d/2241-luafarming.sh`): the three
scripts. Never looked at in the port's window: the rod, the bobber, the finds on the ground, the arrow, the search window.

## Ragdolls and hits (feat/physics, 2026-12-25, 42.23, Windows)

The bodies are the game's own `PZBullet64.dll` behind `tools/bullet_bridge`; the Java side is ported: `RagdollController`, `RagdollStateData`,
`RagdollBuilder`, `RagdollScript`, `PhysicsHitReactionScript`, the ragdoll parts of `AnimationPlayer`, `AdvancedAnimator` and `IsoGameCharacter`
(`core/physics/ragdoll_*.rs`, `characters/iso_zombie_ragdoll.rs`). Without the library (not started yet, or failed) every fall is the animated one.

- When the original uses one, measured by `ZombieAiProbe`: a death by a bullet or an explosion, a vehicle's hit, a fall. Never for fists, a bat or
  an axe (an animated fall), nor for a bullet that does not kill (a reaction with an impulse on the body part). The player never has one: only
  `media/AnimSets/zombie` has ragdoll nodes.
- `sh tools/oracle.sh ragdoll`: 10 scenarios, 6064 lines identical. Drawn zombies with the library around them, shot in the chest, the head and a leg, beaten, and hit
  by the explosion of a pipe bomb; per tick the controller and the bits of every bone, up to the corpse. A scenario ends at the corpse: the game
  ticks no zombie that left one.
- A `BallisticsTarget` changes the library's later answers: the case is identical only when the port adds, places and removes it in the original's
  ticks, with `getAngle` (`getRenderedAngle` is 90 degrees more: the port's aim had its targets turned until this was found).
- `sh tools/oracle.sh luablast`: the player's wounds of 60 pipe bombs, identical.
- In the port's window (`screenshots/ragdoll_janela.png`, not committed): a pipe bomb beside a zombie throws it, it falls and stays as a corpse in
  the pose it stopped in. Never put side by side with the original's window.
- `RagdollController` is pooled and `reset` forgets four fields (head, pelvis, wanted position, contact with a vehicle): the next zombie begins with
  the last one's. Ported (`ReleasedController`).
- The weight of a car is drawn, not fixed: five new `Base.CarNormal` of the original's window weigh 1112, 1115, 1135, 1119 and 1117. The script's 800,
  302.7 to 312.7 of parts (tank 11, 13 or 15; suspension 2 or 3 a wheel) and 4.7 to 22.7 of things in the seats, the boot and the glove box. The
  port's 1109 and 1111 are the same sums without the things (`addVehicle` in a test has no loot): 800 + 308.7 and 800 + 310.7.
- `sh tools/oracle.sh carhit`: 6 scenarios, 5510 lines identical. A zombie a car meets: slow, fast, sideways, from behind, driven over, drawn and
  not. The car stands in with no body in the library, so its push on the ragdoll's bones is NOT COMPARED.
- `sh tools/oracle.sh bullet`: a bullet in a zombie: `CombatManager.processHit` (called twice a bullet, by the attack and by
  `IsoZombie.hitConsequences`), under the reticle and not, critical and not. 6 scenarios, 2341 lines identical.
- `sh tools/oracle.sh zombiefall`: falls of 1 to 5 floors and the zombie that pretends to be dead, drawn and not. 9 scenarios, 7657 lines identical.
  One that pretends to be dead is always visible (`IsoZombie.updateAlpha`), so its animation runs every frame; the others out of sight run
  every fifth.
- Shots at another floor and the order of the targets (`filterTargetsByZ`, `RangeTargetComparator`, `isHittableBallisticsTarget`) are ported in
  `desktop_firearm.rs` with unit tests; NOT COMPARED with the original's window.
- The player in a blast: the reaction (`HitReactionPvp`), holes in the clothes, armour sound, blood on the floor. `luablast` compares the wounds; the
  animation and the clothes are NOT COMPARED.
- NOT COMPARED with the original: the smoke on zombies, the aim's `BallisticsController` (`core/physics/ballistics.rs`), `isUnderVehicle`.
- NOT PORTED: animals in a blast (this branch has no live animals); the fake zombie that stands for the thrower of a device read from a save (the
  player stands for it); a hat that falls from a zombie hit (`helmetFall`); the driver's kill count and the long blade of a driver.
- NOT PORTED, the fake-dead zombie beyond a landing and the dump's `fake=`: the corpse that wakes (`IsoDeadBody.updateFakeDead`,
  `DisableFakeDead` 2), the flags of a saved zombie (`IsoZombie.load`), hordes and stories that place them (`createHorde2`, `RVSCrashHorde`,
  `VirtualZombieManager`, `ZombieGroupManager`), and what aiming and pushing ask of one (`CombatManager` 1731, 1858, 1996, `IsoPlayer` 5787).
- Doors, hoods and trunks: the original animates none on the vehicles the game places. Only `ModernCar_Martin` and `SportsCar_ez`, which no
  script or Lua of the game places, have parts that are not `static` with `*_closing` clips. The port keeps the clip's name (`play_part_anim`) and
  does not draw it.

## Live animals (branch `feat/animals`, 2026-12-25, merged 2026-12-26, 42.23, Windows)

MEASURED: `luaanimals`, 2463 lines identical: every type and breed made by `new IsoAnimal` (genes, disorders, size, stress, looks, the bytes of
`IsoAnimal.save`), ages, hours away (`updateStatsAway`), milk, wool, hunger, health, the texts of the animal window. The probe runs in UTC with
the calendar's seconds at 0 (`GameTime.calendar_millis` is in UTC, the original's in the computer's zone). Its first run found that every living
character's bare hands take two draws (`IsoLivingCharacter`: the outfit seed and the id of the item), missing here.
LOOKED AT in both windows (2026-12-26, `addAnimal` of a cow, a ewe, a hen and a sow in the yard, about 40 s): the cow and the hen are drawn with the
same model, skin and place. The original does not draw an animal the player does not see (`IsoGameCharacter.updateSeenVisibility`); the port draws
it, and zombies too. `IsoAnimal.die` and `getCurrentStateName` are missing in Lua.
NOT MEASURED: behaviour, walking, hutches, trailers, corpses.

Written, from the decompiled Java:

- Data: `IsoAnimal` with its state, load and save, `AnimalData`, `AnimalGene`, `AnimalAllele` (`characters/animals/`).
- Far from the player: virtual animals, `AnimalCell` / `AnimalChunk` / `AnimalPopulationManager`, migration along the animal zones, `AnimalTracks`.
- Alive (`characters/animals/live/`): the action states, `BaseAnimalBehavior`, walking, fleeing, attacking, eating, drinking, sleeping,
  mating, eggs, milk, wool, growth, death.
- What people keep them in: designation zones, hutches, troughs, hooks, trailers, `AnimalInventoryItem`, the animal part of `IsoDeadBody`.
- Lua (`lua/animals/`): every Java method the animal, trap, foraging and vehicle Lua calls by name; `STrapGlobalObject:addAliveAnimal`,
  the tracks of foraging.
- Drawing (`lua/animals/draw.rs`, `zomboid-client/src/desktop_animals.rs`): model, skin, size and pose of animals and their corpses with
  the characters' renderer.

Not as the original, or left out:

- One player: "people" are player 0. The animator draws from a generator of its own, and all the animals share another one that is seeded
  from `RandStandard`, so their draws are not the original's draws in a running world (the oracle seeds it).
- Walking: `slideAwayFromVehicles`, tall fences and footstep events are not there; a closed door stops an animal; an animal's blow leaves a
  fence standing.
- An animal's hit on the player: the damage is, the hole in the clothes, the knock-down and the hit reaction are not.
- Nobody sets the player's `callOut`, so a shout does not call them. PLACEHOLDER: `addBlood`, `setAttachedItem`, `getAttachmentWorldPos`,
  `setDoRender`; `playBreedSound` answers 0.
- Corpses: `reanimateAnimal`, flies' sound and object ids are absent; only those near the player rot, once a game minute.
- Eggs in a hutch do not age by themselves; hutches of world versions below 212 are not read.
- Drawing: no blood or dirt, shadow, rope, corpse atlas or fading of what the player does not see; an animal shows up once a loader thread has
  read its model, one at a time.

## The two windows side by side (2026-12-26, 42.23, Windows, zoom 1:1, the kitchen of the Rosewood save at (8036, 11561, 0))

The same staged script in both windows (world, items on the ground, 3D placement cursor, 23:30, torch), one shot of each. Looked at, not hashed.

- Fixed from it: the roofs of the houses below had no ambient; a floor's light is a gradient over a diamond, not over its rectangle; the diagonal of
  a quad is the one of `buildDrawBuffer`; attached sprites on walls (cracks, grime) take the parent's depth map first with `WallShaperWhole`, and
  their own first on a north-west corner (`IsoSprite.renderCurrentAnim_FBORender`); a north-west wall is two halves; a ghost tile
  (`RenderGhostTileColor`) blends `GL_ONE, GL_ONE_MINUS_SRC_ALPHA`, so its own colour is not dimmed by its alpha.
- Fixed from it, a crash: the zombies' copy of the sprite list was refreshed only when a NAMED sprite was added; an unnamed one (`create_sprite`)
  streamed in after 15 to 20 s ended the program (`index out of bounds` in `IsoSpriteManager::sprite`).
- UNKNOWN: a crack is darker in the original, as if its alpha multiplied its colour a second time (0.48 -> 0.41, 0.63 -> 0.55, 0.83 -> 0.76 measured
  on `walls_house_clapboard_01_MIRRORED_4`); no code path was found that does it.
- Differs, not explained: the wall behind the kitchen at (8034, 11557, 0) is lit in the original and black in the port; one wall vertex at
  (8037, 11559); the bars of the windows are softer in the original.
- The 3D placement cursor (an axe, the mouse at (750, 350)): the white diamond, the axe, its place and turn are the same. The Lua global
  `getSquare` was missing (114 uses in the game's Lua), so the axe was not drawn before.
- The picture was taken 5 s after each stage began: with other programs running it can fall into the next stage (it did once).
- Death (`ReduceGeneralHealth(200)`), fixed from it: the player's corpse was not drawn (a survivor's skin has no name of its own, only an index into
  `PopTemplateManager.femaleSkins` / `maleSkins`); the dead moodle was missing (`IsoPlayer.OnDeath` updates the moodles once more); the texts and
  `getHoursSurvived` gave the world's age instead of `IsoPlayer.hoursSurvived`.
- Death, not as the original: the corpse has no hair and no blood, there is no blood on the floor, it lies in another direction (no fall, no ragdoll),
  the camera ends about 24 px away, and the counter near the body does not turn transparent.
- Death, saved (port only, `target/compare/die.sh`, 3 runs in a row): the row of `players.db` gets `isDead` = 1; Continue then opens the spawn screen and
  the new character starts in the same world, dressed, in the dead one's row; loaded again it has the same 7 items. Before, the row kept the player
  alive, `OnInitWorld` ran for new worlds only, and a dictionary numbered by another version made the first save fail, which lost the clothes.

## The full battery of 2026-12-26 (42.23, Windows)

- `cargo clippy --workspace --all-targets -- -D warnings`: nothing. Tests, 1002 in the last full run: all pass (two of `menu_session` only after a fix, rerun by themselves) but `luagame` and `msstartup` of `oracle_hashes`, whose
  text holds the repo's path (they pass in the main folder only).
- Oracle, 255 cases: every case with a hash is identical but `fdlibm` (last digit of some functions), `luagame` (path), `mapstreets` (last digit) and
  `luabuild` (two runs of the original differ too).
  Not compared: `luaexpose` (measures only), `menucharacter` (diagnostic), `corpsesave` (needs `PZ_CORPSE_SAVE`).
- Ignored tests with `PZ_ROOT` and `DEADOXIDE_GAME_ROOT`: scene 26 of 33, client 34 of 46, engine 48 of 52, content 1 of 4; the failures miss an
  old save, a probe's file or a variable. `population_soak` was not run.
- NOT LOOKED AT in a window: ragdolls (`addZombiesInOutfit` is exposed to Lua since 2026-12-26 for standing zombies only, compiled only, NOT RUN).
- Fixed from it: `getDropSound` of a plain item; `customName` of the items in saved vehicles; zones of version 253; `Base.WaterBottleEmpty`.

## Farm plants outside the drawn chunks (2026-12-26, 42.23, Windows)

Seen in a player's log of a new game in Rosewood: 68 times `a script's change of the world, SetObject ...: chunk not resident`. The session's Lua
holds more chunks around the player than the scene (radius 4), and `MapObjects` names the plants of all of them; the change of a chunk the scene
had not loaded was dropped, so the plant kept the map's picture and name when the player got there. Now it waits (`waiting_changes`) and is made
when the chunk comes in. In the original both are one `IsoWorld`.

- Measured on a copy of that save, continued for 15 s in the window: 32 such errors before, 0 after. Test: `a_change_of_a_far_object_waits_for_its_chunk`.
- NOT LOOKED AT: the plants themselves in the window. Only changes of an object wait; one added or removed that far away is still an error in the log.
- `not ported:` lines for members another part of the port does (animals' population, vehicle physics, sounds, items to process, chunk making) are gone.

## What the player does not see (2026-12-26, 42.23, Windows)

- Zombies and animals fade in and out with the player's sight: `IsoGameCharacter.updateSeenVisibility` and `TestIfSeen`, the target alphas of
  `IsoPlayer.updateLOS`, `IsoObject.updateAlpha` (`desktop_sight.rs`, once per drawn frame, over the square lights). Below 0.03 a zombie also takes the
  original's skipped animation frames.
- Trees between the camera and the player are seen through: see "Trees in front of the character". Zoomed out, the leaves' outline is a cloud of small
  black dots, in the original too.
- Looked at in both windows, same save, same place (`target/compare/sight.sh`): with the back turned the sheep 7 squares away goes and the one 3
  squares away stays; the tree by the fence looks the same. The original's own numbers with four zombies there: alpha 0 at 5, 7 and 9 squares behind the
  player, 1 at 3 squares. Zombies NOT seen in the port's window: its Lua had no `addZombiesInOutfit` with six arguments (added on 2026-12-26: standing zombies, 6 and 13 to 18 arguments,
  the returned zombies have no methods; also `die` and `getCurrentStateName` of animals; compiled only, NOT RUN).
- NOT PORTED: the head square of a zombie in a window (`canSeeHeadSquare`); an animal on the player's rope (always shown); hearing under a helmet.
- The zombies that break in while the player sleeps never come in the original either: `SleepingEvent.zombiesInvasion` starts false and nothing in the
  jar or in `media/lua` sets it (searched 2026-12-26, class file included); `forceZombieEvent` is false in both `setPlayerFallAsleep` calls of the game's Lua.

## Felling trees (2026-12-26, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no game.

- `lua/trees.rs`: `IsoTree.WeaponHit` and `WeaponHitEffects` for `ISChopTreeAction.lua`: the tree's health in its saved state, the weapon's tree damage with
  the `Axeman` trait and the skill, the wear, the tired arms, the sound, the event `OnWeaponHitTree` (its experience comes from `XpUpdate.lua`).
- `toppleTree` was there for vehicles; the axe now uses it too: logs, branches, twigs, the fall's sound, the stump of a giant tree (vehicles now leave it as well).
- NOT PORTED: a swing at a tree outside the action (`CombatManager.processTreeHit`), the outline of the trees around the cursor, the muscle strain of a firearm.
- TO TEST: blows needed per axe and tree size against the original; logs and stump left; the experience and the axe's wear for one tree; a chopped tree
  stays gone after save and load; the moodle that stops the action.
## Workbenches (2026-12-26, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no window.

- `entity/game_entity_factory.rs`: a new chunk's objects whose sprite has `EntityScriptName` get their components, as `GameEntityFactory.createEntity`
  makes them, in the bytes `Component.save` writes (`SpriteConfig`, `UiConfig`, `CraftBench`, `CraftRecipeComponent`, `ContextMenuConfig`,
  `CraftBenchSounds`, `EntityScriptInfo`). The session's Lua reads them from there.
- `lua/crafting/entity.rs`: those components as Lua values; `GameEntity` methods of a map object (`getComponent`, `getEntityScript`, `getSpriteConfig`,
  `getMasterObject`, `setUsingPlayer`, ...); `CraftBench.getRecipes`; `GameEntityFactory.CreateIsoEntityFromCellLoading` and `TransferComponents`
  (moved furniture). `lua/crafting/skin.rs`: `XuiSkin.EntityUiStyle` and `ComponentUiStyle`. `logic.rs`: `craftBench` and the test of the workstation
  a recipe asks for.
- CORRECTED (2026-12-27): `SpriteConfig.save` writes two marks before the script's number; the first version wrote and read one, so a bench saved by the
  original could not be read, nor one of the port by the original.
- NOT PORTED: every other entity with a `CraftLogic` (furnaces, the masher: no components, one line in the log for each script);
  the entity of a `CustomItem` sprite; moving a fluid container with `TransferComponents`.
- A chunk already in a save keeps what the save has: benches of a world made by an earlier build of the port have no components.
- TO TEST: right click on a workbench in a NEW world opens its window; a recipe that needs the bench is made at it and refused away from it; the window
  closes over 4 squares away; a two-square bench opens from either half; a bench picked up and put down still works; save, load, open again; a
  neighbouring window or door still opens (`is_map_entity` in `saved_static`).

## Drying racks (2026-12-27, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no window. Leather and herb racks.

- A new rack gets `Resources`, `DryingCraftLogic` and `SpriteOverlayConfig` with its other components, in the bytes `Component.save` writes
  (`entity/components/component_save.rs`), and is read back from them.
- `lua/crafting/drying.rs`: `CraftLogic` and `DryingCraftLogic` on every tick (start, stop, several crafts at once, how fast each dries by sun, rain, snow
  and roof, the end, the items left in the slots), with `resources.rs` for the slots and `data/automation.rs` for the recipe that takes from and gives to them.
- `craft_logic_ui.rs`: `CraftLogicUILogic`, everything the rack's window asks. `sprite_overlay.rs`: the skins and herbs seen on the rack.
- Every method name of these classes found in the Lua of the entity windows has its code (a search of names, not a run); the rest of their public methods (`sendStartRequest`, fluid and energy slots) fail
  with one line in the log.
- DIFFERENT: a rack whose chunk has left the loaded area stops until the chunk is back (the original keeps it drying, `MetaEntity`); the seconds of a craft
  under way are saved once in 100 ticks.
- TO TEST, in a NEW world or with a rack built there: the window opens; a wet skin goes in, starts, dries and comes out as in the original in the same time;
  the same in rain and under a roof; stop half way gives the item back; what is seen on the rack; save and load half way; the rack taken down with items
  in it leaves them on the ground; a save of the original with a drying rack, and one of the port opened by the original.

## The player's death (2026-12-26, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no window. Meant to close the first differences listed under "Death, not as the original".

- The corpse is made in the first step the player lies on the ground (`PlayerOnGroundState` -> `die` -> `becomeCorpse`), not at the moment of death: the
  living model plays its fall first. A player in a vehicle, or whose simulation stopped, is a corpse at once. The events of `OnDeath` and `DeathAlone`
  (`playDeadSound`, not for a drag down nor a deadly fall) stay at the moment of death.
- The corpse takes `angle`, `fallOnFront` and `killedByFall` of the simulated player, and the blood, dirt and holes of its `HumanVisual`.
- A person's corpse is drawn with its hair and beard, with the hair its hat leaves (`PopTemplateManager.addHairStyle`). A zombie's: "The hair of zombies (2026-12-27)".
- NOT PORTED: leaving the vehicle at death (`getVehicle().exit`); the zombie voice prefix of the dead descriptor; `OnContainerUpdate` and
  `OnDeadBodySpawn`; the zombies within 2 squares that go to eat the body; the floor blood of a death by a weapon.
- TO TEST: die standing (hunger, zombies, a fall from a floor), the body lies as the last frame of the fall and in the same place; die in a car; the hair,
  beard and blood of the body; one cry only; the loot of the body; the spawn screen after it; the camera's end against the original's.

## The hair of zombies (2026-12-27, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no game.

- Zombies, alive or dead, are drawn with the hair and beard their outfit already drew (`PopTemplateManager.populateCharacterModelSlot`, `addHeadHair`): the
  style their hat leaves, no beard under a mask that hides it, none under a garment over the head, none on a skeleton. Before, every zombie was bald.
- Hair models and textures come from the caches of the garments, so a crowd does not read them again for each zombie.
- TO TEST: hair, beard and colour of living zombies and of the same zombies dead; hats, masks and hoods; a corpse of a save of the original;
  the time to prepare a zombie and the frame time of a crowd (up to two more models each), NOT MEASURED.

## Plants in the wind (2026-12-26, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no window. The shader was parsed and validated by naga 30.0.1 outside the game, nothing more.

- Only with the game's option "wind sprite effects" on (`doWindSpriteEffects`, off by default, as in the original). Off, nothing changes in the picture.
- `ObjectRenderEffects.updateStatic` runs once per frame of the unpaused world, with the wind of the live climate; its 90 shared effects go to the GPU as
  one table of 2880 bytes. The vertex shader moves the corners (`Texture.render(ObjectRenderEffects, ..)`, `FBORenderTrees.renderTexture`), so no chunk is
  built again for the wind. A plant that moves is drawn every frame instead of into its chunk's texture, as in the original
  (`isObjectRenderLayer_Translucent`); that costs draws where there is much grass, NOT MEASURED.
- A plant against a building's wall stands still (`checkMoveWithWind`).
- DIFFERENT: which of the 15 effects of its type a plant follows comes from its place; the original hands them out in loading order.
- NOT PORTED: a bush that rustles when something passes (`setRenderEffect`), the outline of a moving plant,
  the old renderer without chunk textures.
- TO TEST: the option on and off during the game (every chunk is classified again); trees, bushes and grass with little and much wind; giant trees cut near
  the player; trees at the border of the screen do not vanish; frame time with the option on in a forest at the farthest zoom, against the original.

## Hit trees and doors shake (2026-12-27, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no game. The shader was parsed and validated by naga outside the game.

- `IsoObject.setRenderEffect(type, true)`: a tree the axe hits (`Hit_Tree_Shudder`, `IsoTree.WeaponHitEffects`), a door or a barricade a zombie thumps
  (`Hit_Door`, with the game's option for it on). The class `ObjectRenderEffects` was ported before; now its effects of single objects are drawn.
- The hit object leaves its chunk's picture while it shakes, as in the original: its chunk is built again when the effect starts and when it ends. The
  corners move through the table of the wind, now 8160 bytes, written only with the wind option on or while something shakes.
- DIFFERENT: at most 165 objects shake at once. The renderer draws its own random numbers, not those of the simulation.
- NOT PORTED: the shudder of a tree a car touches (`BaseVehicle.damageObjects`), of a window, of a door the player hits, the other parts of a double or
  garage door.
- TO TEST: chop a tree with the wind option on and off, and look at it after the last blow; a zombie at a door and at a barricade; a door or tree that is
  destroyed while it shakes; the option off; frame time with several zombies at the doors of a house.

## Experience and levels (2026-12-26, 42.23, Windows)

COMPILED ONLY, NOT RUN: no test, no oracle, no game.

- The event `OnPlayerMove` runs every frame the player moves, so `XpUpdate.lua` gives its experience: Fitness and Sprinting for running, Nimble for walking
  while aiming, Strength for carrying more than half the limit. With it `isRandXp`, `IsRunning` and `getInventoryWeight` for the Lua.
- Walking by hand ends the fast forward, and an exhausted player (endurance under 0.25) at rest gains Fitness now and then (`IsoPlayer.updateInternal1`).
- A zombie that does not notice the sneaking player gives Sneak and Lightfoot (`IsoZombie.spotted`): the draws were made before, the experience was dropped.
- A blow, a shove or a stomp that leaves the zombie alive gives 2 of Strength (`IsoGameCharacter.hitConsequences`).
- `getPerkInfo`, `LoseLevel` and `LevelPerk` for the Lua: laziness now takes levels of Strength and Fitness.
- Experience gained in the world scene (fight, reload, sneaking) now runs the events `AddXP` and `LevelPerk` in the session, with the text and the sound of a
  new level: the traits that follow Strength and Fitness (Strong, Athletic...), the recipes a level teaches, the timers of laziness.
- An item on the belt or the back counts its own weight (`getHotbarEquippedWeight`); before, the inventory's weight was an error with one.
- DIFFERENT: the event `OnWeaponHitXp` does not run, since the world scene gives that experience itself (a mod that listens to it hears nothing, and the
  favourite weapon is not counted). `isCurrentActionPathfinding` is the path alone.
- NOT PORTED: the experience of driving and of live animals was not reviewed.
- TO TEST: gain by running, aiming and carrying, against the original in the same time; a level gained in a fight (text, sound, trait once and not twice);
  sneaking near zombies; two idle weeks take strength; fast forward stops on walking but not on a walk an action started; frame time while walking with a
  full inventory (its weight is summed every frame, as in the original).

## Radios and televisions that play (branch `feat/radio`, 2026-12-26, 42.23): SEEN IN THE PORT'S WINDOW, DEVICES NOT COMPARED

Read against the decompiled Java and compiled (Windows: `cargo check --release --all-targets` and `cargo clippy --release --workspace --all-targets
-- -D warnings`, no finding). No oracle compares the devices themselves and the original's window was not put beside the port's, so nothing here is a claim that they behave like the original.

Written:

- `radio/zomboid_radio.rs`: `update` in steps (one channel is sent before the next one is asked), `SendTransmission`'s weather interference,
  `doDeviceRangeDistortion`, `GetDistance`.
- `lua/vehicles/device.rs`: `DeviceData`, `DevicePresets` and `PresetEntry` for items, furniture and vehicles: power, battery, channel, volume,
  headphones, presets, static, recorded media (tapes and discs), the sounds and the noise that zombies hear.
- `lua/radio_devices.rs`: `RegisterDevice`, `DistributeTransmission`, the player's speech on a two-way radio, `IsoWaveSignal`, `IsoRadio` and
  `IsoTelevision` (`init`, `update`, screen, light, `isFacing`), the text of `VehiclePart` and `Radio`, `radioEquipedCheck`, and the media of an item
  (`setRecordedMediaIndex`...).
- `chat/chat_element.rs`: how far and how scrambled the player reads a device's line.
- CORRECTED on the way, by reading: a new map radio is on with `Next(100) <= 35` (it was `Next(101)`), draws its presets again and loses battery for the
  time passed; picking up a television was refused by `RemoveTileObject`.

NOT PORTED: voice chat, `getPresetsLua`, `setMediaType`, the chat window's radio messages, the story sounds, `SendTransmission` of a `ChatMessage`, the
vehicle or corpse a radio item lies in as the source of its sound.

Known differences (`shortcut:` in the code): an item's presets are drawn when it is first asked for (PLACEHOLDER); a radio nobody holds forgets its static
and last signal; two radios on in the hotbar are taken in the order attached; a vehicle's radio registers with its first update; a battery that only
drains does not reach the world scene, so a save can hold it a little fuller; each new map radio or television remakes the scene's picture once as
its chunk loads (watch the frame time when driving through a town).

Run on 2026-12-26 (Windows):

- Unit tests of the engine: 490 pass, with the new ones of `chat_element` (1), `vehicles::device` (3) and `radio_devices` (2). `vehicle_drive` (the
  dashboard radio on, its volume and channel, off with a flat battery), `vehicle_resave` and `menu_session` (19) pass.
- `oracle_hashes`: 196 pass, 3 fail: `luagame` and `msstartup` (the repo's path is in their text) and `newgamesave`, which lacked the files its probe
  writes; its oracle case, run after, is identical.
- Oracle, identical: `radio` (75915 lines), `radioinit` (6856), `chatinit` (70), `gametimeupdate` (16000), `chunksave` (122723), `chunkload` (164985),
  `newgamesave` (35), `luamoveables` (42, against the captured answer). They cover what was there before the devices: nothing got worse, not that the devices are right.

Seen in the port's window on 2026-12-26 (muted, 1280x720, a copy of the Rosewood save, 21:30, the kitchen at (8036, 11561, 0); a television and a radio
placed by a script, a walkie-talkie in the hand): the programmes run on the map's televisions, each on its channel; the lines of a television, of a radio
and of the walkie-talkie; a tape; the test picture, the pictures of a programme, the dark screen; the light on the wall; the window of the device.

- Fixed from it: a television lost its lines and began with static at each new picture. The picture made the scene write the chunk's file, the session
  read the chunk again and made its devices anew. The picture writes no file now, and the devices of a chunk that is read again go on as they were.
- Fixed from it: the screen stayed dark, the scene did not load the picture of a sprite no chunk had had (`continued_world`,
  `a_television_shows_its_picture_and_writes_nothing`). The picture of a television further away than the scene's window waits for its chunk.
- Fixed from it: `UIElement.DrawTextureScaledAspect2` was missing (the icon in the device's window).
- Run again after it: `chat_element`, `vehicles::device`, `radio_devices` and the other unit tests of the engine (490) and of the scene (82),
  `continued_world`, `persist_worldgen`, `menu_world`, `cutaway_view`, `player_resave`, `vehicle_drive`, `vehicle_resave`, `menu_session`,
  `luamoveables`; `oracle_hashes`: 197 pass, `luagame` and `msstartup` fail as before.
- Known limit: a television on its test picture, whose chunk left the scene and was read from the file again, stays dark until its next picture.

Seen while driving in Rosewood on 2026-12-27 (muted, 1280x720, a copy of the same save, 9x9 chunks, up to about 38 km/h):

- The car's radio: on, tuned, its programme's lines over the car, its window, off with a flat battery. A script's `VehiclePart:getChatElement` is
  NOT PORTED (no Lua of the game asked for it in these runs).
- Fixed from it: no vehicle or trailer had wheels. `Vehicles_Wheel`, the only mesh of the scripts that is a `media/models/*.txt`, was not looked for
  there (`FileTask_AbstractLoadModel.checkExtensionType`); it is read by `ModelLoader.loadTxt`'s port. Seen on cars, a step van and two trailers.
- Fixed from it: new chunks waited behind the scripts' changes of objects. Each change published the whole window, 324 of them for a garden after the
  test had moved the clock; the changes that wait are published once now (`persist_worldgen`, `the_worker_of_a_new_world_fills_and_saves_it`).
- NOT fixed here: pauses of about 300 ms at the hot saves, and black borders in a large window (this branch has 9x9 chunks at any size, the original
  13x13 at 1280x720 and 19x19 from 1920x1080 up). The branch `feat/perf2` has changes for both.
- UNKNOWN: what many televisions cost while driving (the window's size changed between the two runs), and the original on the same street.

Left to test:

- Oracle cases to WRITE (none exists): the devices in single player (`DistributeTransmission`, `DeviceData.update`, presets and draws of
  `IsoWaveSignal.init`), and `ChatElement.getScrambleValue` with the scrambled line.
- In the window: a television and a radio on in a house (text, screen, light, sound, static); from the next room and from outside; a tape and a disc; a
  radio in the hand, on the back and in the hotbar; headphones; a two-way radio while speaking; pick up, place, save and continue;
  the power cut; a deaf character.

## Written and only compiled (branch `feat/portes`, 2026-12-26, 42.23)

Everything in this section was written from the Java text and passed `cargo check --release --all-targets`. NO test, oracle, clippy or window was
run for it: nothing here is a claim that it behaves like the original. Each part ends with what is left to run.

### Map stories: the two that were missing, looks, wounds, meals and lists

- `lua/vehicles/fixed_stories.rs`: RBKateAndBaldspot, RDSResourceGarage, `RemoveStoryLoot`.
- People of a story have the hair, beard, colours and wounds the story gives them (`StoryLook`, `StoryCorpse.wound`), corpses their stage of decay and blood
  (`desktop_story_people.rs`); `IsoZombie.addRandomVisualDamages` for the zombies that get it.
- The live zombies know the corpses of the world (`desktop_eating.rs`, read again only when a chunk changes): the zombies of RDSZombiesEating and of the
  zone stories start on theirs, and a zombie that finds one by itself may eat it (`iso_zombie_eat.rs`).
- `SafehouseLoot*` and `BandPractice` (`lua/vehicles/list_loot.rs`): rolled in the loot thread, put in the container when ready.
- NOT PORTED: what the heads of the files list. The Raider's shotgun is not drawn on the zombie's back.
- TO RUN: `cargo test --release -p zomboid-engine --test vehicle_stories`; oracles `storylayout`, `zombieai`; in the window, a new game near Muldraugh with
  a survivor's shelter (loot in its containers) and a house of RDSZombiesEating (zombies kneeling at the corpse).

### Blood on the ground

- `iso/floor_blood.rs`: `IsoFloorBloodSplat`, `IsoChunk.addBloodSplat` and its ageing, `IsoZombieGiblets` (all its falls at once, no walls), the colours of
  `FBORenderCell.renderOneLevel_Blood`. Hits, kills, crashes, meals, wounds that bleed, falls, traps, explosions, animals and stories spill it.
- `haveBlood*`, `haveGrime*`, `haveStains`, `removeBlood`, `removeGrime`, `removeGraffiti`, `addBloodSplat` for the Lua (`lua/floor_blood.rs`).
- Painted into the picture of its chunk between the floor and what stands on it (`world_ground.rs`): a frame in which no blood fell costs nothing. A splat goes
  to both copies of the chunk by itself, without a copy of the chunk (`scene/blood.rs`).
- NOT PORTED: the fade of the oldest splats when a chunk has over 1000; the giblets' own pictures in the air and the walls that stop them; black blood in a
  blacked-out building; blood in a chunk drawn without a picture (`direct_fallback_groups`). A change of the option BloodDecals is painted four chunks a frame.
- TO RUN: `cargo test --release -p zomboid-engine floor_blood`, `cargo test --release -p zomboid-client world_fbo`; oracles `zombieai`, `actioncontext`,
  `zombiesense`, `storylayout` (their dumps got a field, the output should not change); in the window: kill a zombie, look at the ground, leave and come back, save
  and load, clean it with bleach and a mop, options with BloodDecals 0 and 10; the frame times with 20 kills in one place.

### Corpses that wake, rot and are blown up

- `iso/objects/dead_body_rot.rs`: `IsoDeadBody.updateBodies` for people (updateFakeDead, updateRotting, the removal by HoursForCorpseRemoval) and
  `IsoDeadBody.update` (`reanimateTime`); `desktop_waking.rs`: `IsoDeadBody.reanimate`, which makes the zombie with the corpse's look, clothes and items.
- A dead player who was infected gets `reanimateLater` (`lua/respawn.rs`, options Transmission and Reanimate) and stands up as a zombie.
- The population's zombies that play dead (`state & 8`) are let in.
- `IsoTrap.explosion` hurts the animals on its squares (`lua/trap_hits.rs`).
- Each tick only the corpses that may wake are looked at, the others once a game minute (the original: all, each tick; so their draws come at other times).
- NOT PORTED: maggots; the sound of the waking zombie; its attached items; `reanimated.bin` (a player who stood up is an ordinary zombie of the
  population after a load); the camera that follows them; an animal's burns; the events of `IsoGameCharacter.Hit` for animals; `canRagdoll` corpses that are
  grappled (`reanimateZombieForGrapple`).
- In the original an animal's corpse changes the rot speed of the people after it in the list (`hoursPerRotStage` is shared): not followed, the order is unknown.
- TO RUN: `cargo test --release -p zomboid-engine dead_body_rot`; oracle `zombieai`; in the window: a corpse that plays dead
  (story of a new house, sandbox DisableFakeDead 1), walk 3 squares from it; sleep days with HoursForCorpseRemoval 9 and watch the stages, the skeleton and the
  removal; die infected with Reanimate = instant and stay; kill the zombie that woke and see that its items are still there; a pipe bomb among cows.

### Fire and flies

- Fire, smoke, campfires, hearths and barbecues are drawn in the world with their depth (`flames.rs`, `weather_renderer.rs`), no longer with the
  interface: a wall in front hides them. The session says which flames there are (`lua/fire.rs` `flames`); the smoke fades as in `IsoFireManager`.
- `FireSounds` (20 slots, the nearest fires) and `CorpseFlies` (seen over many corpses, and heard) are new: `audio/fire_sounds.rs`, `audio/flies_sound.rs`.
- Performance: one draw for every flame and fly of the frame; the corpses are counted once a second.
- PLACEHOLDER: a flame has one depth, its square's centre; the levels over a player indoors are left out instead of asking the cutaway;
  ZombieHealthImpact does not count for the flies.
- NOT PORTED: the hearth's first frame from `Rand`; the flames on a burning player or zombie.
- TO RUN: `cargo test --release -p zomboid-engine fire_sounds`; `cargo test --release -p zomboid-client flames`; in the window: a fire behind and before a
  wall, a campfire, a lit fireplace, a barbecue's smoke, the fire's sound near and far, 20 or more corpses together (flies seen and heard), the same with
  the Deaf trait and with DecayingCorpseHealthImpact at None.

### Puddles

- `IsoPuddlesGeometry` and the depth of a square's puddle (`getPuddlesInGround`) are in `scene/puddles.rs`; `world_puddles.rs` paints them into the chunk
  pictures (`renderToChunkTexture`, the shader `puddles_lq`), with the ruts of the roads and the water that comes in by a door.
- The puddles are now heard: steps (`ParameterFootstepMaterial2`) and tyres (`ParameterVehicleRoadMaterial`).
- Performance: nothing is computed in a frame that repaints no chunk. The original repaints the screen up to once a second for each 1/500 of the size or
  the wetness; here for each 1/100, at most every 2 seconds, 4 chunks a frame.
- PLACEHOLDER: every quality of the option Puddles looks as "low" does (no waves, drops or sky in the water).
- NOT PORTED: puddles over transparent floors; the rooms the player built (`isPlayerRoom`) count as outdoors here; the rain drops' objects that
  `IsoObject` makes louder in a puddle.
- TO RUN: `cargo test --release -p zomboid-scene puddles`; `cargo test --release -p zomboid-client world_puddles`; `cargo test --release -p zomboid-engine
  iso_puddles`; in the window: heavy rain for some minutes on a road and on grass (the dark ground first, then the puddles), the lines between chunks,
  an open door, the option "Puddles" at each of its places, snow (no puddle), steps and a car in the water, and the frame time while it rains.

### Snow on the ground

- `FBORenderSnow` (already ported) now has a world: `scene/snow.rs` gives it the squares, `world_ground.rs` paints its tiles into the chunk pictures, under
  the blood. The amount and the winter come from the live climate (`ClimateLight.snow`); the sandbox's EnableSnowOnGround takes it away.
- Performance: a chunk is painted again only when the snow's amount changes, 4 chunks a frame; without snow the cost is one comparison a frame.
- The snow is a road and footstep material (`gridSquareIsSnow`).
- NOT PORTED: the winter sprites of roofs and objects (`IsoObject.isUseSnowSprite`; `ErosionIceQueen` already finds them); the map's shore zones
  (`IsoWaterFlow.getShore`: every natural floor beside water is a shore).
- TO RUN: `cargo test --release -p zomboid-engine fbo_render_snow`; in the window: a new game in January (StartMonth 7) with snow falling, watch the ground
  whiten in steps, the edges beside houses and water, the sound of the steps, blood on snow, and the frame time while it changes; the same with
  EnableSnowOnGround off.

### Mods

- 2026-12-26, branch `feat/portes`: compiled only (`cargo check --release --all-targets`); nothing was run with a mod.
- The client starts with the list of `<cache>/mods/default.txt` (`ZomboidFileSystem.loadMods("default")`, `GameWindow.init`): `ClientStartup::init_with_mods`.
  `Core.ResetLua(list, reason)` (the mod screen's Accept, a save made with other mods) restarts the session with that list's mods: `MenuBoot::after`.
- One record of what the loaded mods add (`modding/loaded_mods.rs`), published by that startup. Every reader that knows only the game folder asks it, so a
  mod's folder is listed once. Without mods it is empty and every reader works as before.
- What reads it: scripts (with the mod's id on items and recipes, and in the world dictionary), Lua (`require` and the load order), translations, texture packs,
  loose textures, models, clothing, outfits, hair, beards, voices, decals, tile definitions and their geometry and depth, maps (`map.info`, cells,
  zones, basements, streets, spawn points), radio, sound files.
- Lua has `getModInfoByID`, `getModInfo`, `getActivatedMods`, `ChooseGameInfo.Mod`, `GameVersion` and the methods of `ActiveMods`, whose two lists are live.
- NOT PORTED: a mod's own animations (`anims_X`, `AnimSets`, `actiongroups`), FMOD banks, sprite models, seams, custom perks, sandbox options and registries
  (`ModRegistries`); the Steam workshop folders (only `<cache>/mods` counts); `Mod.getTexture` and its setters; the radio's translation files.
  The readers that take the text of one vanilla Lua file (recorded media, the zombies' outfits by zone, default clothing, body locations, underwear,
  hair by outfit, hair colours) do not see what a mod's Lua adds to those tables at run time. A mod's depth sheet hides the game's of the same tileset
  whole. After `ResetLua` for the tutorial the player has to click it again.
- TO RUN: `cargo test --release -p zomboid-engine loaded_mods`; `sh tools/oracle.sh mods choosegameinfo luaboot luaload luagame menuload menuscreens msstartup txtmodels items`
  (all without a loaded mod except `mods` and `choosegameinfo`: they must stay as they were); in the window: a mod with an item and its icon, one with Lua, one
  with a map, one with clothing; a save made with them, opened again with the list changed; then 200 to 300 mods, looking at the memory and the load time
  against the original.

## Driving test: what it found and what changed (branch `feat/rest-windows`, 2026-12-27, 42.23, Windows)

The user drove the port. Compiled and measured in the port alone; no oracle, test or clippy run yet, and NOT COMPARED with the original's speed.

- The map came in late on the motorway. The loader now shares its item tables between chunks, remembers the biome and vein lookups, and gives out up to
  4 chunks a publication. Measured without a window, 6 s at 30 squares a second: everything loaded 0.1 s after the car stopped (before 17 to 20 s).
- Slow in town. Changed containers and mod data are looked for only in squares that Lua touched (it walked every known square each frame: 3.9 ms); the
  chunks out of view wait to be rebuilt until they are in view (`refresh_cutaway`); the light list asks each sprite once. Measured in Rosewood, moving car,
  with a compiler running beside it: frames over 25 ms 35% before, 19-21% after; over 50 ms 2.8% and 0.7-1.8%. Still not smooth: median 17 ms, 95% under 37-40 ms.
  What is left: the cutaway (4 ms a frame), the session's Lua and vehicles (5 ms).
  Second round, the same street and car: frames over 25 ms 9%, over 50 ms 0.6-0.7% (two runs), median 17 ms, 95% under 29-31 ms. What is hidden above the
  player is kept per chunk (`ChunkHiding`; the same sets as the whole computation in the 106 frames that made them), a snapshot's chunks out of view get
  their geometry in the next frames (no chunk without geometry in view in 1,981 frames), and changed chunks far out of view wait until they are near it.
  What is left: a new cutaway window (6 ms), a snapshot going to the GPU (8 ms), vehicles that come in (up to 30 ms).
- A player who left a vehicle could not get in again (the action bar stayed): `org.joml.Vector3f.x/y/z` were not exposed. Now: out, in, seated, queue empty
  (a run in the port). Also exposed on `BaseVehicle`: `isPropaneBBQ`, `isFireInteractionObject`, `getName`. PLACEHOLDER: `BaseVehicle.getSprite` is null.
- Zombies stood still, then moved again: every new chunk threw away all their paths; a blow at a door that waited for the scene held every zombie; and a sound
  outside the loaded chunks suspended its zombie for good. NOT SEEN on screen since. A zombie at a door still waits until the scene has its blow.
- A black vehicle while driving: the player's vehicle keeps its last light until its square is in the light map. NOT SEEN on screen since.
- A dead player drove on: `OnDeath` takes the player out of the vehicle, as the original. NOT SEEN on screen since.
- A world that cannot be prepared goes back to the menu instead of holding the window (path not exercised); the limit for source textures is soft.
- TO RUN: `sh tools/oracle.sh wgveins cutaway lightingcolor lightingtorch zombieai` and the other `wg*` cases; the tests of `gpu_pages`, `desktop_zombie_paths` and `world_depth`.
- Car keys, hits and house stories: `trySpawnKey` and `HitByVehicle` threw a NullPointerException, because the session's map has only 3x3 chunks around the
  player. It now reads the chunks they ask for. A 26 s drive in town: no such error, two keys placed. No hit happened in it, so that part is NOT SEEN.
- Moves that scripts ask of the player (`lua/player_moves.rs`): `climbOverFence`, `climbOverWall`, `canClimbOverWall`, `hopFence`, `climbThroughWindow`,
  `climbThroughWindowFrame`, `climb` (a sheet rope up), `smashWindow`, `smashCarWindow`. A run in the port on a copy of a real save, through the game's own menu
  functions: a window smashed and climbed, a fence climbed, a car's window from 100 to 0. The wall, the rope and the empty frame are NOT SEEN; no comparison with the
  original. shortcut: the order waits up to a second for the player to stand still, the original also answers while walking. NOT PORTED: ladders, `climbDown`,
  fences that bend, `MoveDeltaModifiers`.
- Found by that run: a save's windows had no `windowN`/`windowW` flags in the drawn scene (the sprite part of `IsoWindow.load`), and a saved curtain or a crouching
  player was refused; none of the three is in the original.
- Windows and what stands around them: opening, smashing, curtains, planks and glass no longer depend on the squares beside the window; only a climb does, by
  `IsoWindow.canClimbThroughHelper` (`window_passable`). On a copy of a town save (149 windows, 3 floors, 298 sides) 294 sides are usable; the other 4 are on the edge
  of the loaded map. Before, a count on 2 floors and one side each gave 19 of 126. Without a floor behind it a climb is a fall (`ClimbWindowOutcome` "fall").
  Seen in the port: over the furniture behind a ground floor window, and out of an upstairs window down to the ground (god mode on). No comparison with the original.
  NOT PORTED: the vehicles in `canStandAt`; a script's climb out of a window with a sheet rope; a short press of E over stairs one level below. A script's walk to another
  floor is refused ("outside resident walking scope").
- Forcing a door or window, sitting on furniture, dragging a corpse (`lua/force_open.rs`, `lua/sit_furniture.rs`, `lua/corpse_drag.rs`, `characters/grapple.rs`).
  Seen in the port, asked through the game's own Lua, on copies of real saves: a locked window opened with the crowbar without breaking; an armchair, a sofa and a
  chair sat on and left; a corpse lifted by the head, held, dragged backwards over the road with its trail of blood, and laid down. NOT SEEN: a door, a garage door, a
  bed, the legs grab, a corpse that wakes in the player's hands, the long press of E. No comparison with the original.
  NOT PORTED: another player on the furniture; the hidden layers of an occupied chair.
- Throwing the dragged corpse over a fence, out of a window and into a container, and taking one out of a container (`characters/iso_zombie_thrown.rs`,
  `lua/corpse_drag.rs`, `desktop_dragging.rs`). Seen in the port on a copy of a save: the three throws asked through the game's own Lua, the fence with the E key
  too, and a corpse taken out of a crate and held. NOT SEEN: the boot and the seats of a vehicle, the throws by the legs, a window above the ground floor, the long
  press of E, a corpse that wakes in the hands. No comparison with the original.
  At the end of the fence and window throws the corpse turns 60 to 110 degrees in one frame. The game's clip itself turns `Bip01` by 113 degrees
  (`Bob_Body_ThrownOutWindow.x`, read apart from the port) and the angle code follows the Java, but whether the original shows that jump is UNKNOWN.
  A blow of a zombie ends the drag and drops the corpse, as `PlayerDraggingCorpse.exit` does.
  NOT PORTED: by the E key, empty window frames and built windows; `InventoryItem.createDefaultDeadBody` (a corpse item without its saved body);
  `setCurrent` on the grappling target (ISCampingMenu); `ItemContainer.isLockedToCharacter` (placeholder).
- FIXED (2026-12-27): a changed chunk is read again into the Lua session about a second later (`session_world::replace_chunk`); its objects used to become new Lua
  values, so an action that began before and ended after worked on a container no square had. `lua/chunk_reread.rs` keeps the Lua values of the objects and containers (matched by
  class, sprite and place) and does not let a file older than the session's last change undo it. Measured: a corpse taken out of a crate placed 2 s before leaves the
  crate once; `a_script_picks_up_a_corpse` reads the chunk again in the middle of the throw, and a stale file after it. Containers of vehicles are not covered.
- `IsoPlayer.DoAttack` and the rest `ISReloadWeaponAction.attackHook` calls (`isAttackStarted`, `isDoShove`, `isAuthorizeMeleeAction`, `setRangedWeaponEmpty`,
  `addWorldSoundUnlessInvisible`, `startAttackLoopSound`) in `lua/firearm.rs`: one press of the attack button in the scene's next tick; the script makes the shot's noise. Seen in
  the port: the shove, aiming and not. By test only: a pistol and rifles shot by `DoAttack` hit a live zombie; the hook with an axe, a loaded and an empty pistol. Not compared with the original.
  NOT PORTED: a script's swing without aiming and from a vehicle, `setClickSound`.
- FIXED on 2026-12-27 (it was a KNOWN DEFECT here: the simulated player fought with bare hands in every 42.23 world, because the scene refuses the saved inventory,
  key world version 253). What the session's hands hold now goes to the scene as a copy (`characters/held_items.rs`), and what the fight does comes back as events
  (`lua/session_combat.rs`): `Hook.Attack`, `OnWeaponSwing`, `OnWeaponSwingHitPoint`, `OnPlayerAttackFinished`, the wear. The ammunition is the game's own Lua's.
  The attack button calls `Hook.Attack` now, so a mod's hook is called too.
  Seen in the game, on a copy of a save: pistol, shotgun (racks after the shot), hunting rifle, assault rifle (6 rounds, one each 0.17 s, then dry), axe. By tests only: bat, sledgehammer, spear, knife,
  revolver, MSR7T. Not compared with the original's window.
  Found on the way: `isRacking`, `isLoading` and `isUnloading` always answered false to the session's actions, so no reload of the session ended
  (`real_player_asset_session_reloads`); `ScriptManager.getGameSound` was missing, so no automatic weapon fired; an error inside `Hook.Attack` was lost.
  NOT PORTED: throwing weapons; the weapons without categories (GridlePan, Morningstar_Scrap_Short); the shove at a close target with a gun in the hands; a spear through a transparent wall and its
  critical bonus; the knife's close kill; sharpness in the critical chance; wear by trees and objects; muscle strain; the axe's knockback modifier; GameSoundScript's methods.
  A shotgun's spread uses this shot's muzzle, the original the previous one's.
- Found by those runs: a walk to a point gave up after 180 ticks however far it was (it now counts only ticks without progress); a pose with a grappling track was refused,
  though `AnimationPlayer` never looks at that flag; the zombie's action state `grappled` (GenericDefaultState) was not connected.

## Screens over the main menu, compared (branch `feat/rest-windows`, 2026-12-28, 42.23, Windows)

`UiScriptProbe` / `pz-dump` `uiscript` play a script (`tests/<case>_script.txt`: Lua lines and mouse, wheel and keyboard frames)
over the game's own Lua and compare every TextureDraw of the marked frames, 1280 x 720. Identical (`tools/oracle.d/7700-uiscript.sh`):

- `textentry` (27566 lines): UITextBox2 typed in, cursor, selection, clipboard, several lines, blink.
- `printmedia` (48767 lines): the AtomUI window of a flier and of a newspaper, drag, zoom, pages.
- `newgame`: the modes, the spawn map's list, seed and save name, the sandbox options (pages, search, presets). The spawn map's
  picture is a GL drawer of the original's: its centre and zoom are compared, the picture is not.
- `charcreate`: professions, traits, help window, look and clothes, colour pickers, random, save. The 3D avatar is hidden (no
  model without a window): NOT COMPARED here.

Found by them and fixed: `SandboxOption.parse` and `StringSandboxOption.setValue` were not ported (the advanced sandbox page stopped
with a Lua error); `Clipboard` was not exposed; the random tint of the menu's clothes ignored `NoBlackClothes`.

In the probe only: SDFShader is marked as compiled (its uniforms print as `TEXT`), and the clothing XMLs are read before the script
(the original's file queue waits behind textures that need a window). With no avatar both sides raise the same missing skin colour.

StartOutline / EndOutline (fluid containers): the queue and the shader's validity are tested, the picture is NOT COMPARED.
Not ported: AtomUITextEntry, AtomUIMap, UITextBox2's nine-patch frame, the gamepad's on-screen keyboard events.

## The full battery of 2026-12-28 (branch `feat/rest-windows`, 42.23, Windows)

- Tests of the whole workspace: pass, except `oracle_hashes` for `luagame` and `msstartup` (their goldens print the repo's path: they pass in the main folder only).
  Ignored tests with the game's files: 115 pass; 26 need saves or files that are not on this machine (the same 26 as on 2026-12-26).
- `sh tools/oracle.sh` over the case files: identical, except the known ones: `fdlibm` and `mapstreets` (last digits), `luabuild` (the original itself changes from run
  to run). `luagame`: the original gives one of two answers, apart in the last digit of 9 numbers of a hidden popup (its picture's size); the port always gives the same one
  of them, so the case passes in some runs and not in others (3 of 6 failed that day). Not compared: `luaexpose` (measures only), `menucharacter` (a diagnosis), `corpsesave` (needs a save).
- `chunkresave` on a save the port continued: 1 of 35 chunks differs, in the 3 tint bytes of one shirt. The tint of the loot's clothing is not saved when the loot is
  made (NOT PORTED, `item_picker_roll/native.rs`), so each load draws it again. The original reads the file.
- Lua warnings: the same 22 kinds as the real client's log.

Both windows side by side, 1280 x 720, the same save (`target/compare`: `vis.sh`, `sight.sh`, `anim.sh`):

- Pixels within 8/255 of the original: 93.3% of the world at noon, 93.8% of the ground, 80.6% at night, 80.6% with a torch.
- Fixed: the doors of a cut wall were always drawn at 0.4. The original draws a door only when the player could see its square or the one behind the wall
  (`FBORenderCell.renderMinusFloor_DoorOrWall`, `IsoGridSquare.calculateWallAlphaCommon`): the three ghost doors are gone from the port's picture.
- Fixed: `IsoGridSquare.isCanSee` answered "seen once" to Lua. It now answers the square's light: with the player's back turned, false for the same 3 of 4 squares.
- Still different: a window in a cut wall is fainter (the original draws its frame sharp); a lit pink wall behind the kitchen (8034, 11557) is missing; the kitchen is brighter
  under the torch (the player crouched in one window and stood in the other: cause UNKNOWN); a dead body looks different.
- NOT PORTED, found here: `IsoAnimal.getAlpha` for Lua; `addZombiesInOutfit` with 6 arguments, so a falling zombie was NOT compared side by side.

## Ported parts that the playable client did not use (2026-12-28)

A sweep over the linker's map of the client: 776 of the 16,481 functions of `zomboid-engine` were not in the exe. Most are first versions that a later one replaced,
helpers of the probes, or the server's. The mechanics among them, now in use:

- **Erosion** (`zomboid-scene/src/scene/erosion.rs`): each chunk that comes in is eroded once by the worker that owns the save, and written at once. Single player draws
  from `RandLocation` (`erosion_env.rs::Rands`). Against a save of the original: 5161 of 5184 squares hold the same bytes (`tests/erosion_original.rs`).
- **Rally groups of the zombies** (`ZombieGroupManager`, case `zombiesense`): a zombie that saw and heard nothing for long joins a group, walks to its leader, and leaders
  keep apart. The forest rule reads the zone of the zombie's square (`IsoMetaGrid::zone_type_at`).
- **The noise of a thump** on a door, window or barricade (`WorldSoundManager.addSound(.., 20, 20, true, 4, 15)`; 10 for a window that breaks): other zombies come to it,
  not those within 4 squares, and it stresses the player (`getStressFromSounds`). NOT PORTED: the stress of the other noises (a car that hits something, a falling tree).
- **DrainableComboItem.update**: a lit torch, lighter or lantern in the hand or attached loses one use each ten minutes and goes off when it is put away; a lit candle burns
  anywhere. NOT PORTED: a drainable that cooks (no item of the game does), a towel in the rain, items that were on the floor when the chunk loaded.
- **The animals' paths** (`ZoneGenerator.genAnimalsPath`) of a cell without animal zones, and `metagrid/metacell_X_Y.bin`. The two cells the original generated in the test
  save have no path in either. With that seed the hand-made map gives none at all, so nothing changes on it.
- **nearbyZombieClimbPenalty**: 25 for a zombie that attacks (it was always 7), for the tall wall and the rope.

Found ported and still not used: `SoundManager.playImpactSound`. Its caller, `IsoBulletTracerEffects`, is NOT PORTED.

Found and fixed on the way: a key lost its number when the game was saved. The session's item holds `keyId` twice (`InventoryItem.key_id`, `KeySave.key_id`); who makes a key
sets the first, `save` wrote the second. `save_changed` now writes `getKeyId()`, as `Key.save` does, and a key no longer sets flag 256 (`InventoryItem.keyId` stays -1 in a
Key). Checked: the 9 keys of a save of the original with a new number, and a car's key across a save and a load of the port. The key of the starting key ring had the same fault.

## Highway, town and loading screen: what was slow (branch `feat/rest-windows`, 2026-12-28, 42.23, Windows)

Found with the hitch log (`Logs/hitches.txt`) on a copy of the Rosewood save; Ryzen 7 5700X, window 2560x1440, no frame of the original was timed.

- **The car that left only its shadow**: a vehicle whose chunk left the Bullet window before the scene let the chunk go fell through the ground and
  was saved there. A neighbour chunk outside the window now counts as absent, and a stored vehicle gets the height clamp of `BaseVehicle.load`.
  Covered by `tests/vehicle_drive.rs`; the body and the shadow of a vehicle are drawn together, once its files are read (two threads).
- **Jerks at speed**: reading `vehicles.db` waited 26-29 ms for the lock of the thread that writes it, for every chunk. The rows are read once, at entry.
- **Town**: `MovingObjectUpdateScheduler` was missing, so every zombie was updated in every frame. `update_scheduler_simulation_level.rs` follows
  `UpdateSchedulerSimulationLevel` and `IsoZombie`'s minimum level by state: a zombie far away or out of sight is updated every 2, 4, 8 or 16 frames with
  its time multiplied. NOT PORTED: the option `tieredZombieUpdates` (always on, its default), the order of the buckets and `numChasingZombies`.
  No oracle case: the test values were worked out by hand from the Java.
- **Loading**: WorldGen and the loot tables read one Lua state (the original has one; the port ran the whole shared and server Lua twice); the pages of the
  atlas and the depth sheets are decoded on several threads; the source pages load beside the stages of the player; PZPopMan starts on its own thread.

| Measured (one run each) | before | after |
|---|---|---|
| World Streamer's first snapshot | 8.8 s | 6.1 s |
| from its start to the world ready behind the loading screen | about 19.5 s | about 13.4 s |
| atlas / source pages left to wait for | 1.65 s / 3.45 s | 0.35 s / 1.4 s |
| player and zombies per frame, ~400 zombies | 24-49 ms in slow frames | 3.3 ms mean |
| town, ~400 zombies, 33 s: hitches in the world | 14 or more | 3 (90, 50 and 46 ms, all in its first second) |
| road at (8109, 11330), 160 zombies | not measured | 59-60 fps, 4 hitches in the first second, none while driving |

The routes were not identical (the car crashes at different places) and the test car did not pass 37 km/h: top speed on the highway is UNKNOWN.
Memory did not change: 2.1 GB resident, 4.8 GB private. The part of the loading before the World Streamer (the session's own load, about 4 s) did not change.

## The drawn world while driving, and the videos of the screens (branch `feat/rest-windows`, 2026-12-28, 42.23, Windows)

Same save, machine and window as the section above; hitch log, one run each unless noted. No frame of the original was timed.

- **A hitch about every 2.4 s on the highway**: when the window of chunks entered a new cell (256 squares), all of its 361 chunks were published again although about
  4 were new, so 190 to 231 chunk meshes and every cutaway wall were made again. The worker still works them all out, but only those that came out different,
  or that a room of the new cell reaches, are published (`scene.rs` `stream_snapshot`, test `a_new_cell_publishes_only_the_chunks_it_changed`).
- **Peaks of up to 51 ms handing the frame to the card in town**: at most 8 chunk pictures were painted a frame and the others in view went through a scratch texture,
  in every frame until their turn. All dirty chunks in view are now painted in the frame, as `FBORenderCell.renderOneLevel` does.
- The light's input takes 4 chunks a frame (was 12).

| Measured | before | after |
|---|---|---|
| highway, up to 92 / 110 km/h: hitches while faster than 60 km/h | 7, about one every 2.4 s | 1 in 25 s (43 ms); not repeated at that speed: in the two later runs the car crashed early (0 hitches in each) |
| town at (8104, 11600): "submit to the card", worst | 25 ms (51 ms in the player's own drive) | 10.4 and 7.6 ms |
| town, hitches in about 33 s | 18 | 13 and 10 (the car took other ways) |

Still there in town: the vehicle stories of a chunk that comes in (one block of 56-60 ms), the player and zombies (up to 27 ms) in the first seconds.

**The videos of the screens**: `VideoTexture.RenderFrame` was a no-op for the Lua's `getVideo`, so the game mode, city and survival guide screens had a black hole. It now decodes, on a
thread of its own and one frame ahead, reading each frame from the file. These files carry an audio track in front of each frame's picture, which the decoder now steps over.
Compared with the game's own SDK (`binktown`, `binkmode`, `binkguide`: Muldraugh, Apocalypse and `sg_aiming`, every frame and two past the end): RGBA identical.
Seen on the screen of the port: Apocalypse and Muldraugh; menu at 163-165 fps. NOT PORTED: the audio track (about 70-130 bytes a frame, which looks like silence; not decoded),
`guide_combat_2.bk2` (Bink 2). The pacing is still a PLACEHOLDER (the header's fps on the host's clock), and the screens were not compared with the original's side by side.

## The car on the screen, crashes that came late, and memory (branch `feat/rest-windows`, 2026-12-28, 42.23, Windows)

Same save, machine and window as the sections above. No frame of the original was timed or compared here.

- **The car shook on the screen**: a vehicle moves its player every frame, but the camera stood between the last two ticks of the 30 Hz step. Faster than 80 km/h the car
  jumped 13 px a frame (median; worst 56), now 0 (worst 0.4). In a vehicle the camera takes the place of this frame (`main.rs`, `driven`). The steps of the car itself stay uneven at 60 fps:
  its physics runs in whole 0.01 s steps, as `WorldSimulation.updatePhysic` does.
- **The light stayed behind a fast car** (from about 94 km/h; worse since the light took 4 chunks a frame): it waited until every new chunk of the window was made, and more came before that. The car's shadow went out
  and its colour froze. The light now goes on every 250 ms with the chunks that are there, the nearest first (`cutaway_view.rs`, test `the_light_follows_a_fast_car`).
  It costs: above 70 km/h 19.2 ms a frame against 17.3 with the light left behind (52 and 58 fps; one run each).
- **Crashes appeared in front of the player**: a road story waits for its chunks' files. The files were written only once the whole window was full, which a driver never has, and were read in the same queue as
  those of the buildings. A new chunk is now written once its eight neighbours are here (test `a_new_chunk_is_saved_before_the_window_is_full`) and the roads are read first. Waits of the road stories
  in the last runs: 16 to 534 ms, 36 to 88 squares away (before, up to 2.7 s). A story still needs its files, so one close to a very fast car can be seen coming: how the original looks there is UNKNOWN.
- **Building stories**: one a frame, seven of them had come in one frame of 84 ms. The original does each with the chunk that completed it.
- **Memory**: the zombies' clothes textures are decoded once for all the workers (64 MiB instead of 128), equal character textures are one on the card, a map chunk with one zone needs no list, and the depth crops
  keep 4 MiB instead of 64.

| Town at (8104, 11600), ~26 s of driving up to 50-60 km/h | before | after |
|---|---|---|
| hitches | 13, 766 ms | 10, 536 ms (4 to 15 in the runs between: the car takes other ways) |
| private memory / resident | 5123 / 2076 MB | 4938 / 1914 MB |
| committed on the card | 3150 MB | 3133 MB |

Still there: the drawing in town (walls and light, up to 32 ms in a slow frame) and the memory of the scenery's pages, 1451 MB in 271 pages that are nearly all in use; the game's
option `textureCompression` (off by default) would make them smaller at a loss and is NOT PORTED. About 500 MB of the heap is what the allocator keeps between blocks.

E65m, zombie senses, `WorldSoundManager`, `ZombieGroupManager`, and active/inactive phases (2026-12-22; `sh tools/oracle.sh zombiesense` -> `OK   zombiesense: 1196 lines identical`; golden `tests/golden/engine/zombiesense.sha256`, test `oracle_hashes.rs::zombiesense_matches_original`). Ported 1:1 from decompiled 42.21.0: `WorldSoundManager` (`addSound`, `getSoundZomb`, `getBiggestSoundZomb`, `getSoundAttract`, `getStressFromSounds`, `update` with chunk sound cleanup), `IsoZombie` hearing/vision (`RespondToSound`, `shouldStopThumpingToRespondToSound`, `spotted`, `spottedNew`, `spottedOld`, `spottedFinish`, `updateVisionRadius`, `getVisionRadiusAdjusted`, `getObstacleMod`, `closeSneakBonusCoeff`, `getSneakSpotMod`, `getWeatherHearingMultiplier`, `pathToCharacter`, `makeInactive`, `ZombieIdleState.enter` sound reset, `ZombieTurnAlerted.exit` `pathToSound`), `ZombieGroupManager` + `ZombieGroup` (group creation, `freeGroups` recycling, leader spread-out, member rallying, `lineClearCollideCount`), and `GameTime.isZombieActivityPhase`/`isZombieInactivityPhase`/`isDay`/`isNight`/`isEndlessDay`/`isEndlessNight` + `IsoZombie` inactive constructor. Measured across 4 sections: `sound` (875 lines: priority, deaf/blind/crawler/hearing-lore, weather/fog/rain/wind, repeating/source-flag/stress), `spotted` (vision cone, sneak/aim/traits/light/fog/rain, both spottedNew and spottedOld, obstacles), `groups` (group formation, leader handoff, `freeGroups` recycling, `ZombieIdleState` spread-out and rallying), and `activephase` (63 `GameTime` phase cases across Sandbox `ActiveOnly` 1/2/3 and seasons + inactive zombie init & tick). NOT PORTED / UNKNOWN: multiplayer `ZombieGroupManager` client sync, `IsoZombie.spotted` vehicle/disguise/lighting-JNI live queries (probe sets `IsoGridSquare.Lighting` directly), `WorldSoundManager` sound listener Lua callbacks (`OnWorldSound`).

E65n, `BrokenFences` and `BentFences` runtime (2026-12-22; `sh tools/oracle.sh fences` -> `OK   fences: 468 lines identical`; golden `tests/golden/engine/fences.<os>.sha256`, re-run on Windows against 42.23.0 on 2026-12-28: 468 lines identical, test `oracle_hashes.rs::fences_matches_original`). Ported 1:1 from decompiled 42.21.0: `zombie.iso.BrokenFences` (`reset`, `isUnbroken`, `isBrokenLeft`, `isBrokenRight`, `isBreakableObject`, `isNW`, `getBreakableObject`, `setDestroyed`, `setDamagedLeft`, `setDamagedRight`, `updateSprite`, `addItems` across all 7 material drops and exact `IsoWorldInventoryObject` / `InventoryItemFactory` RNG draws, `addDebrisObject`, `damageAdjacent` recursive cascade, `destroyFence` incl. `IsoThumpable` replacement and break sounds), `zombie.iso.BentFences` (`reset`, `isEnabled`, `doSquareUpdateTasks`, `isWallBlockingObjectOnTile`, `splitCorner`, `checkCanCollapse`, `getEntryForObject`, `isBentObject`, `isUnbentObject`, `isBendableFence`, `getCollapsedFence`, `getThumpData` using navigable `IsoGridSquare.getN/S/E/W`, `addDebrisObject`, `collapse` incl. breaking nested breakable fences, `removeCollapsedTiles`, `resetFence`, `smashFence`, `swapTiles`, `bendFence`, `unbendFence`, `checkDamageHoppableFence`), `IsoGridSquare.testPathFindAdjacent`/`getN`/`getS`/`getW`/`getE`, and `IsoObject`/`IsoThumpable` fence damage/sound/hoppable helpers. Measured across 13 sections loading real `BrokenFences.lua` and `BentFences.lua` via Kahlua on a 16x16 sandbox grid: `broken_dirs`, `broken_no_floor`, `broken_cascade_n`, `broken_cascade_w`, `broken_nw_corner`, `broken_materials` (8 fence tiles + all 7 materials), `broken_thumpable`, `bent_stages_collapse` (stage 0->1->2->3 collapse, `getThumpData`, `unbendFence`, `resetFence`), `bent_opposite_smash`, `bent_blocked_collapse`, `bent_wood_debris`, `bent_west_corner`, `bent_disabled`. NOT PORTED / UNKNOWN: `BentFences.collapse` knocking down live `IsoGameCharacter`/`IsoZombie` entities standing inside the collapse footprint and removing `IsoLightSwitch`/`IsoGenerator` objects or vehicles in the collapse area.

E65o, zombie obstacle branches and `BrokenFences`/`BentFences` wiring (2026-12-23; `sh tools/oracle.sh zombieobstacles` -> `OK   zombieobstacles: 12729 lines identical` on 42.21.0; re-run on Windows against 42.23.0 on 2026-12-28 after the merge with the live zombies: 12799 lines identical; 14 scenarios; golden `tests/golden/engine/zombieobstacles.<os>.sha256`, test `oracle_hashes.rs::zombieobstacles_matches_original`; sibling `zombiethump`, `zombieclimb`, `zombieattack`, `fences` unchanged). Ported 1:1 from decompiled 42.21.0 (`iso_zombie_thump.rs`, `iso_zombie_climb.rs`, `iso_zombie_move.rs`, `iso_zombie_sp.rs`, `iso_grid_square.rs`): `IsoDoor.ToggleDoorActual` for `cognition == 1` zombies (locked door `Locked` sound + double `Hit_Door` render-effect draw falling through to thump damage, obstructed door `Blocked` sound, unlocked open with `Open` sound + `RecalcAllWithNeighbours` + vanilla 42.21.0 line 1626 `player.isLocalPlayer()` NPE aborting `ThumpState.execute` for that tick), `IsoWindow.ToggleWindow` for `cognition == 1` zombies (same-tick `ClimbThroughWindowState`), `ThumpState.lungeThroughDoor` with `LosUtil.lineClearCollide` (`line_clear_collide` + `IsoGridSquare.isDoorBlockedTo`) and `lastTargetSeenX` pathing, `IsoBarricade.Thump`/`Damage`/`chooseSprite` for sheet metal (`metalHealth` 5000) and metal bars (`metalBarHealth` 3000) in vanilla sheet -> bars -> planks precedence, sprinter (`speedType == 1`) `ClimbOverFenceState` (matching Java's shadowed `IsoZombie.running` vs `IsoGameCharacter.isRunning()` always false for zombies), broken-glass blood in `ClimbThroughWindowState.execute` (5x `Head`, 4x `Neck`, 3x `Torso_Upper` via `addBlood`), and live `OverlaySquares` wiring of `BrokenFences.destroyFence`, `BentFences.bendFence`, and `BentFences.checkDamageHoppableFence` into `IsoObject.Thump`, `IsoObject.getThumpableFor`, `ThumpState` (`slideAwayFromEdge`, `ThumpSound` flag mapping), `checkBreakHoppable`, `checkBreakBendableFence`, and `climbOverFence`. Measured across 14 Rosewood scenarios (`zai:401`..`410`, `zai:301`, `zai:412`..`414`): unlocked door open + `lungeThroughDoor` (`401`) and idle exit (`402`), locked door + `cognition=1` break (`403`), broken door + `lungeThroughDoor` (`404`), unlocked window open + climb (`405`), sheet metal barricade crossing 2500 (`406`) and breaking (`407`), metal-bar barricade breaking (`408`), sprinter climbing fence (`409`), broken-glass window blood (`410`: `ZBLOOD` + `OUTFIT` identical), crawler colliding with low wooden fence (`checkBreakHoppable` -> `BrokenFences.destroyFence` with left/right sprites, debris, and dropped planks, `301`), tall 6-tile chainlink below-threshold thump + `thumpFlag=6` (`412`) and collision-driven `checkBreakBendableFence` (`414`), and tall 3-tile wooden fence bending (`BentFences.bendFence` mutating all 3 tiles and resetting damage to 100, `413`). NOT PORTED / UNKNOWN: double/garage door toggle by zombies, `IsoThumpable` player-built walls/doors, `IsoWindowFrame` thumping, house alarms, attached window glass, and `IsoMovingObject.separate` against extra non-ticked `sqzombies` on the same square. LIVE GAME: not wired yet. The client passes no fence tables, so there zombies do not thump, bend or break fences, and a `cognition == 1` zombie that would open a door or window stops with "not ported" instead of opening it.
