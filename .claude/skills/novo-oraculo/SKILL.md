---
name: novo-oraculo
description: Create a new oracle case for the Zomboid Rust port - the Java probe on the original jar, the pz-dump module, the tools/oracle.d file and the golden-hash test - so a ported class is proven byte-identical. Use when the user asks for a new oracle or case, or when a ported class has no case that covers it.
argument-hint: <case> <zombie.package.Class[.method]>
---

# New oracle case

Arguments: `$ARGUMENTS` (the case name, then the Java class or method it proves).

First look for a case that already covers the class: `grep -rl <Class> tests/original_probe tools/oracle.d`. Extending
it is better than a second case.

## 1. Choose the runner

Read the runner's comment in `tools/oracle.sh` before using it.

| The original needs | Runner |
|---|---|
| only its classes and the game's files | `run_case` |
| the game's own JRE (JDK library behaviour) | `jre_case` |
| a booted world: chunks, squares, items | `server_case` (the probe calls `ServerHarness.run`) |
| parts of the client: Lua, UI, menus | `game_case` (the first probe argument is a fresh scratch dir) |
| the native assimp | `ai_case` |

A case over a save starts from `tests/original_probe/SaveProbeBase.java`.

## 2. Write the files

1. `tests/original_probe/<Case>Probe.java`: calls the ORIGINAL class. Its header says what it runs, its arguments and
   what it prints. Fix every input that varies: clock, `Rand` seed, sandbox options.
2. `crates/zomboid-engine/src/bin/pz-dump/cases/<case>.rs`: `pub fn route(a: &[String]) -> Option<Result<String, String>>`,
   printing the port's state in the same format. Then one line `<case>,` in `cases/mod.rs`, in alphabetical order.
   Helpers that two cases share go to `pz-dump/common.rs`.
3. `tools/oracle.d/<NNNN>-<case>.sh`: the comment that explains the case, then `sel <case> && <runner> <case> <Case>Probe args...`.
   `NNNN` is the next free number in steps of 10 (`ls tools/oracle.d | tail -1`).
4. `crates/zomboid-engine/tests/oracle_hashes.rs`: a `<case>_matches_original` test that calls `check("<case>", &[...])`
   with the same arguments.
5. Inputs that are a list go to `tests/<case>_cases.txt`, not into the code.

Print draws and floats exactly (the bits, or Java's own text), never rounded. Cover the edge cases the Java branches on.

## 3. Prove it

```sh
export PATH="$HOME/.cargo/bin:$PATH"
sh tools/oracle.sh <case>
cargo test -q --release -p zomboid-engine --test oracle_hashes <case>
```

- `OK <case>: N lines identical` is the only pass. Check that N is what the case should print: two empty outputs are
  identical too.
- On a difference, compare `target/oracle/<case>.java.txt` and `target/oracle/<case>.rust.txt`. Fix the port, never the
  probe to agree with the port.
- `oracle.sh` writes `tests/golden/engine/<case>.<os>.sha256`. Never write that file by hand.

## 4. Record it

Add what the case covers, and what it does not, to `docs/COMPATIBILITY.md`. Commit only when the user asks; never commit
`target/oracle/`.
