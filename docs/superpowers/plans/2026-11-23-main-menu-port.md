# Main Menu Port (headless construction) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The original `LoadMainScreenPanel` builds the same main-menu UI tree on the port as on the original, proven by `sh tools/oracle.sh luagame`.

**Architecture:** Extend the existing `luagame` differential case. The original side is `tests/original_probe/LuaGameProbe.java` (runs the real client startup headless); the port side is `pz-dump luagame` (`ClientStartup::init` + `luaload_after`). Each Java method the menu's Lua reaches is ported literally from `decompiled/` (or, for `org.lwjglx`, from the jar's classes) and its state lives on `ClientStartup`.

**Tech Stack:** Rust (`crates/zomboid-engine`), Java 25 probes, `tools/oracle.sh`.

**Spec:** `docs/superpowers/specs/2026-11-23-main-menu-port-design.md`

## Global Constraints

- Work only in the worktree `<game>/zomboid-rs`, branch `feat/main-menu-port`. Before any command: have a JDK 25 and Cargo on PATH (and `PZ_NATIVES` set); the worktree is a sibling inside the game folder, as CLAUDE.md requires.
- Never commit `media/`, `projectzomboid.jar`, `decompiled/`, `profile/`, `target/oracle/` or any decompiled Java text.
- Literal ports: same operation order, int/float widths, RNG draws; restructure only ownership. Each ported fn opens with `/// <java class>.<method>: ...`.
- No `unsafe`; no `unwrap()` on I/O; no wall clock or global RNG.
- The port never gets a value the original lacks at the same step. Anything the original cannot run headless is left out on both sides and documented.
- The other Lua cases stay identical: `luaload` 104755, `luaserver` 271055, `luaclient` 146715, `luaboot` 155934, `sandbox` 539, `translator` 119451 lines.
- Commit messages: one short title line, no body, no Claude signature (user's global rule).
- Nothing is pushed.

## Review Focus

1. A key code outside 0..256 passed to `getKeyName` must still raise `ArrayIndexOutOfBoundsException` (test in Task 1).
2. A code with no `KEY_*` field (e.g. 84) must stay null after `initKeyNames` (test in Task 1).
3. The standalone Lua cases (`luaboot`, `luaclient`) have no client startup: their `getKeyName` behaviour must not change (covered by their oracle line counts in Task 1 and Task 3).
4. `keyName[code]` when two non-`WIN` fields share a code: last field in `Class.getFields()` order wins; the port must match the original's order (the KEYNAME oracle section in Task 1 catches it).
5. A stop that only the port has (missing method) must never be "fixed" by stubbing a return value the original does not produce (review rule for Task 2).

---

### Task 1: Keyboard.initKeyNames on both sides

**Files:**
- Create: `crates/zomboid-engine/src/org/lwjglx/mod.rs`, `crates/zomboid-engine/src/org/lwjglx/input/mod.rs`, `crates/zomboid-engine/src/org/lwjglx/input/keyboard.rs`
- Modify: `crates/zomboid-engine/src/org/mod.rs` (add `pub mod lwjglx;`)
- Modify: `crates/zomboid-engine/src/zombie/core/input/input.rs` (`keyboard_get_key_name`, `get_key_name` take `&Keyboard`)
- Modify: `crates/zomboid-engine/src/zombie/game_window.rs` (`ClientStartup.keyboard`, run `create` in `init` right after the InitDisplay language line)
- Modify: `crates/zomboid-engine/src/zombie/lua/exposed_game.rs:426-440,597-604` (pass the client's keyboard; the `org.lwjglx.input.Keyboard.getKeyName` static without a client startup keeps returning null)
- Modify: `tests/original_probe/LuaGameProbe.java` (step `"Keyboard.create"` after `"InitDisplay language"`; a `KEYNAME` section in the report)
- Modify: `crates/zomboid-engine/src/bin/pz-dump.rs` (same `KEYNAME` section in `luagame`)

**Interfaces:**
- Produces: `pub struct Keyboard { key_name: Vec<Option<String>> /* len 256 */, key_map: HashMap<String, i32> }`
  with `pub fn new() -> Keyboard` (all null, as before `create`), `pub fn create(&mut self)` (= `initKeyNames`),
  `pub fn get_key_name(&self, key: i32) -> Result<Option<String>, String>` (AIOOBE message unchanged),
  `pub fn get_key_index(&self, name: &str) -> Option<i32>`.
- Produces: `ClientStartup.keyboard: RefCell<Keyboard>`.
- Produces: report section, one line per non-null entry in index order, then the map sorted by name:
  `KEYNAME <index> <name>` and `KEYMAP <name> <code>`. Same format on both sides.

Reference for the port (read with `javap -c -constants -p -cp ../projectzomboid.jar org.lwjglx.input.Keyboard org.lwjglx.input.KeyCodes`, never committed): `initKeyNames` walks `Keyboard.class.getFields()`, keeps `public static final int` fields named `KEY_*` not ending in `WIN`, name = field name without `KEY_`; `KeyCodes.toGlfwKey(code)` in 320..=329 → `name.replace("NUMPAD", "KP_")`, in 330..=336 → `"KP_" + name.replace("NUMPAD", "")`; the GLFW scancode branch is not taken headless (no GLFW). Store the field list in getFields order as a `const KEY_FIELDS: &[(&str, i32)]`, and only the GLFW codes 320..=336 of `toGlfwKey` that the branch needs.

- [ ] **Step 1: Probe first.** Add `step("Keyboard.create", () -> org.lwjglx.input.Keyboard.create());` after the `InitDisplay language` step and the `KEYNAME`/`KEYMAP` dump. Run `sh tools/oracle.sh luagame`. Expected: the Java side prints KEYNAME lines (the port side does not yet → FAIL). If the step throws (native library / GLFW), record the exception, replace the step by a probe method that does the same reflection over `Keyboard`'s fields into the real `keyName`/`keyMap` (via reflection on those private statics), and note this substitution in a comment and later in COMPATIBILITY.md.
- [ ] **Step 2: Write the failing unit tests** in `keyboard.rs`:

```rust
#[test]
fn init_key_names_uses_field_names_and_keypad_renames() {
    let mut k = Keyboard::new();
    assert_eq!(k.get_key_name(1).unwrap(), None);
    k.create();
    assert_eq!(k.get_key_name(1).unwrap().as_deref(), Some("ESCAPE"));
    assert_eq!(k.get_key_name(30).unwrap().as_deref(), Some("A"));
    assert_eq!(k.get_key_name(71).unwrap().as_deref(), Some("KP_7"));      // KEY_NUMPAD7
    assert_eq!(k.get_key_name(74).unwrap().as_deref(), Some("KP_SUBTRACT"));
    assert_eq!(k.get_key_name(156).unwrap().as_deref(), Some("KP_ENTER")); // KEY_NUMPADENTER
    assert_eq!(k.get_key_name(84).unwrap(), None);                         // no KEY_ field
    assert_eq!(k.get_key_index("KP_7"), Some(71));
}
#[test]
fn out_of_range_key_is_an_index_error() {
    let k = Keyboard::new();
    assert!(k.get_key_name(256).unwrap_err().contains("ArrayIndexOutOfBoundsException: Index 256 out of bounds for length 256"));
    assert!(k.get_key_name(-1).is_err());
}
```

- [ ] **Step 3: Run** `cargo test -q --release -p zomboid-engine keyboard` → FAIL (no `Keyboard`).
- [ ] **Step 4: Implement** `Keyboard` and wire it into `ClientStartup::init`, `input.rs`, `exposed_game.rs` and the `pz-dump luagame` dump.
- [ ] **Step 5: Run** `cargo test -q --release -p zomboid-engine keyboard` → PASS; `sh tools/oracle.sh luagame` → `OK luagame` (the run will now continue past `addKeybindingPanel` on both sides or stop at the same new place); `sh tools/oracle.sh luaboot` and `luaclient` → OK with unchanged line counts.
- [ ] **Step 6: Commit** `git commit -m "Port Keyboard.initKeyNames for the main menu startup"`

### Task 2: Carry MainScreen:instantiate to the end (repeat per stop)

**Files:** the decompiled class each stop names → its mirrored Rust file under `crates/zomboid-engine/src/zombie/**` (e.g. `zombie.core.Core` → `zombie/core/core.rs`), its Lua binding in `crates/zomboid-engine/src/zombie/lua/exposed_*.rs`, and `tests/original_probe/LuaGameProbe.java` only when the original needs a documented headless substitution.

**Interfaces:** consumes `ClientStartup` (Task 1). Produces nothing new for other tasks beyond longer `luagame` output.

One cycle per stop; repeat until `BOOT OnMainMenuEnter` shows the callback `true` on both sides, or the original's own stop is reached:

- [ ] **Step 1:** `sh tools/oracle.sh luagame`; read the `BOOT OnMainMenuEnter` line in `target/oracle/luagame.java.txt` and `.rust.txt` (error text and Lua line).
- [ ] **Step 2:** Classify. Original and port stop at the same place with the same error → the original can't go further headless: go to Task 3. Port stops earlier, or with "not ported" → the port lacks a method: continue.
- [ ] **Step 3:** If the missing behaviour is checkable without Lua (pure Java logic), write a unit test with values taken from the original (probe output or the game's files), and see it fail.
- [ ] **Step 4:** Port the method literally from `decompiled/`; add its binding.
- [ ] **Step 5:** `sh tools/oracle.sh luagame` → OK, and the stop moved further (or the callback is `true`). Unit tests pass.
- [ ] **Step 6:** Commit, one per stop: `git commit -m "Port <Class.method> for the main menu"`.

Expected candidates from COMPATIBILITY.md: `MainOptions` setters needing a window or sound (`setResolutionAndFullScreen`, `setOptionVSync`, sound/voice setters, `setFramerate`, `zoomLevelsChanged`). Decide each by running, never by assumption.

### Task 3: Record the state and run the gates

**Files:**
- Modify: `docs/COMPATIBILITY.md` (the "client's startup before the main menu" section, in place: new `luagame` line count, the Keyboard step, every method ported in Task 2, the final stop or completion, UNKNOWN: layout-dependent key names with GLFW)

- [ ] **Step 1:** Update COMPATIBILITY.md as above; correct the old "both runs stop in addKeybindingPanel" text in place.
- [ ] **Step 2:** Run `sh tools/oracle.sh luaload luaserver luaclient luaboot sandbox translator luagame` → all OK with the counts from Global Constraints (luagame: the new count).
- [ ] **Step 3:** Run `sh tools/check.sh --quick`. Expected: pass, except the pre-existing clippy lints in `zomboid-engine` with toolchain 1.98 (22 lints, e.g. `chunks_exact_to_as_chunks` in `radio_data.rs`); list them separately, do not fix unrelated code.
- [ ] **Step 4:** Commit `git commit -m "Record the main menu startup state"`.
