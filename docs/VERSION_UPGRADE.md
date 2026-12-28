# Moving the port to a newer game build

**Use this only once the port of the pinned build (42.21.0, Steam build 25485521, `reference.lock.json`) is at 100%.**
Until then every porting and oracle effort targets 42.21 only: do not decompile or port another build, do not change
`reference.lock.json`, and do not mix code from two builds. A port that chases each patch never finishes the first.

## What it is for

The Indie Stone publishes fix releases often (42.21 -> 42.22 -> ...). The port is not tied to 42.21 forever: it mirrors
the Java class by class (`zombie.iso.IsoWorld` -> `zombie/iso/iso_world.rs`) and every ported fn opens with the Java
symbol it follows (`/// zombie.iso.IsoGridSquare.getWindow: ...`). So a diff of the decompiled Java between two builds
maps straight onto the Rust items to review, and most of the work (port, probes, oracle cases, tools) carries over.

`tools/version_upgrade.mjs` does that mapping. Given the old and the new decompiled folders it reports:

1. the changed classes the Rust code cites, with the changed/removed methods that are ported marked, the Rust
   files and lines to review, and the oracle cases whose probes name the class;
2. removed classes the port still cites;
3. the oracle cases to re-run first (then the whole suite anyway);
4. changed classes not ported yet, added classes, removed classes.

The report holds names only, never Java text (it is written to `target/version_upgrade.md` by default; do not commit
it with Java in it). A "changed" method can be a pure decompiler difference: read both versions before porting.

## Steps

```sh
mv decompiled decompiled-42.21                       # keep the old build's Java as the OLD side
UPGRADE_JAR=1 DECOMPILE_OUT=decompiled-42.22 sh tools/decompile.sh ../projectzomboid.jar   # the updated game's jar
node tools/version_upgrade.mjs decompiled-42.21 decompiled-42.22
```

Then, per the report: port the changes the original way (literal, same RNG draws and widths), re-run the listed oracle
cases and the full suite (`cargo test -q --release -p zomboid-engine --test oracle_hashes`), refresh the goldens,
update `reference.lock.json` (jar sha256, build id, version), rename `decompiled-42.22` to `decompiled`, regenerate
`docs/CLASS_LEDGER.md` and `site/progress.json`, and record in `docs/COMPATIBILITY.md` what was re-measured.
`decompiled-*/` folders are git-ignored; never commit them.

## Checked

2026-12-08: the same folder on both sides gives 0 changes; a crafted pair (two real 42.21 classes, one cited method
body edited, one class added) listed `zombie.iso.IsoGridSquare` with `getWindow` marked ported, its Rust files and its
oracle cases. Not yet run against a real newer build (none existed then).
