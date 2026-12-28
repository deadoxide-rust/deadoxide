# Main menu port, slice 1: build the original main menu headless

## Intent

Port the game's own main menu instead of imitating it. The menu is `media/lua/client/OptionScreens/MainScreen.lua`
running on the Java UI classes; the port already runs the client's startup on the ported Kahlua VM up to
`OnMainMenuEnter` (`sh tools/oracle.sh luagame`, 201101 lines identical, docs/COMPATIBILITY.md "The client's startup
before the main menu"). This slice carries that run through the menu's construction, so that the original's
`LoadMainScreenPanel` builds the same UI tree in the port as in the original, proven byte-identical by the oracle.
Drawing, input, the frame loop and the launcher's Play button are later slices.

A hand-written imitation of the title screen exists on `feat/rust-main-menu`; it is not part of this work and is not
merged. Its "Rust Edition" caption is out of scope here (if wanted later, it becomes a separate, labelled overlay drawn
on top of the original menu, never a change to the menu's Lua or assets).

## Goals

- `OnMainMenuEnter`'s callback (`LoadMainScreenPanel` → `LoadMainScreenPanelInt(false)` → `MainScreen:new`,
  `instantiate`, `addToUIManager`) runs further in both the original probe and the port, ideally to completion
  (`BOOT OnMainMenuEnter` callback `true`).
- `luagame` stays byte-identical, now including the full main-menu UI tree (`UI`/`UICHILD`/`UITABLE` sections): every
  `UIElement` with its fields and Lua table.
- Every Java method the menu's Lua reaches is ported literally from the decompiled class (operation order, int/float
  widths), opened with its `/// zombie....Class.method` doc line.
- docs/COMPATIBILITY.md records the new state: what runs, where the original itself stops headless, and UNKNOWNs.

## Non-goals

- Rendering (`UIElement.render`, `DrawTexture*`, `DrawText*`, `SpriteRenderer`), input, `OnFETick`/frame loop, music.
- The launcher change (Play opening the menu) and any client window work.
- Menu actions (new game, load, multiplayer, mods), Steam, joypads.

## Anti-goals

- Making the port pass by giving it state the original does not have: any value the port needs must come from the
  original running the same step in the probe, or from an explicit, documented probe input that both sides receive.
- Claiming the menu "works" or "matches" beyond what the oracle compared.
- Committing game files or decompiled text.

## Constraints

- Work happens in the git worktree `<game>/zomboid-rs` (branch `feat/main-menu-port`, from `main`), so that
  `tools/oracle.sh` and `tools/decompile.sh` find the game in `..`. The main checkout
  stays as is. `decompiled/` is already generated there (git-ignored).
- Toolchain: a JDK 25 and Cargo on PATH.
- Project rules in CLAUDE.md apply: no `unsafe`, no `unwrap()` on I/O, literal ports, no claim without an oracle diff.
- The original's probe is `tests/original_probe/LuaGameProbe.java`; the port's side is `pz-dump luagame`.

## Approaches considered

1. **Headless construction first (chosen by the user).** Extend `luagame` past the current stop and port what the
   menu's Lua reaches until the original stops or the callback completes. Small, oracle-verified, in the project's
   method; nothing visible yet.
2. **Full menu on screen in one go.** Construction plus rendering, input, frame loop and launcher. Visible result, but
   a very large PR that is hard to review and would need screenshot oracles before the tree itself is proven.
3. **Keep the imitation and refine it.** Rejected: it does not follow the project's method (port the original, prove it).

## Known first stop and how to pass it

Both sides stop in `MainOptions:addKeybindingPanel` (`MainOptions.lua:2185`): `getKeyName(code)` is null because the
probe does not run `org.lwjglx.input.Keyboard.initKeyNames`. That method (decompiled from the jar's `org/lwjglx`) fills
`keyName[256]`/`keyMap` by reflection over Keyboard's `public static final int KEY_*` fields (skipping `*WIN`), renames
the keypad keys (`NUMPAD*` → `KP_*`), and only then asks GLFW: if `glfwGetKeyScancode(glfwKey) > 0` the name becomes
`glfwGetKeyName(glfwKey, 0).toUpperCase()` (the keyboard layout's name). Without an initialised GLFW the scancode is not
positive, so headless names are the field-derived ones.

Plan for it: call `Keyboard.initKeyNames()` in the probe at its place in the original's order (`Keyboard.create` from
the display setup). If it cannot run headless (native library load), the probe fills the same arrays with the same
reflection logic and that substitution is documented. Port it as `org.lwjglx.input.Keyboard.initKeyNames` (the
field table, `KeyCodes.toGlfwKey`, the keypad renames, the no-scancode branch). The layout-dependent names (GLFW
present) are recorded UNKNOWN.

## After the first stop

The number of further stops is unknown. Loop: run `sh tools/oracle.sh luagame`; read where the original stops (the
`BOOT` line's error); if it is a Java method the port lacks, port it from `decompiled/`; if the original itself cannot
run it headless (needs a window, OpenGL or a sound system), leave it out on both sides as the ledger already does for
`Core.loadOptions`, and document it. Repeat until the callback completes or the original's own stop is reached and
documented. COMPATIBILITY.md already warns that `MainOptions` setters past this point (`setResolutionAndFullScreen`,
`setOptionVSync`, sound and voice setters, `setFramerate`, `zoomLevelsChanged`) need a window or sound.

## Done

- `sh tools/oracle.sh luagame` reports OK with the new, longer output, and the other Lua cases (`luaload`, `luaserver`,
  `luaclient`, `luaboot`, `sandbox`, `translator`) stay identical.
- `sh tools/check.sh --quick` passes (or its pre-existing failures are listed separately; clippy currently fails on
  `zomboid-engine` with the installed toolchain, 22 lints unrelated to this work).
- COMPATIBILITY.md updated in place (the `luagame` section), the class ledger regenerated only if the project's
  integrator flow asks for it.
- One commit per coherent step on `feat/main-menu-port`; nothing pushed without the user's go-ahead.

## Left to the builder

- Exact placement of `Keyboard` in the engine tree (mirror `org.lwjglx.input` like `se::krka` is mirrored).
- How to split the work into commits.
- Whether a stop is "the original can't run it headless" or "the port lacks it": decided by running the probe, never
  by assumption.
