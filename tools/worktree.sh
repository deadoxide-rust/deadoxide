#!/bin/sh
# Parallel work on the direct port: one git worktree per slice, as a SIBLING of the repo.
#
#   sh tools/worktree.sh add <name> <branch> [base]   create ../zomboid-rs-<name> on a new branch (base: default main)
#   sh tools/worktree.sh rm  <name>                   remove it (refuses if it has uncommitted tracked changes)
#   sh tools/worktree.sh ls                           list worktrees
#
# Why a sibling: tools/oracle.sh takes the game folder as `..` of the repo, and oracle_hashes.rs as
# CARGO_MANIFEST_DIR/../../.. . A worktree anywhere else cannot see media/ and projectzomboid.jar.
# `decompiled/` and `profile/` are git-ignored folders of the main checkout; the worktree gets symlinks to them
# (read-only use: never write to them, never commit them).
#
# sccache (optional, never required): if `sccache` is on PATH when a worktree is added, the worktree gets a local
# `.cargo/config.toml` with `[build] rustc-wrapper = "sccache"` (git-excluded through .git/info/exclude, so it is never
# committed), because every worktree builds its own target/ (0.2-0.5 GB each) and sccache lets them share the compiled
# dependencies. The cache itself is sccache's per-user default (%LOCALAPPDATA%\Mozilla\sccache or ~/.cache/sccache), the
# same for every worktree; to pin it elsewhere run `SCCACHE_DIR=/path sh tools/worktree.sh add ...` (written to the
# config's [env]). Without sccache nothing is written and builds are untouched. To switch an existing worktree by hand:
#   export RUSTC_WRAPPER=sccache            (per shell; SCCACHE_DIR=/path to choose the cache directory)
# Expect hits mainly on registry crates (same path in every worktree); the workspace crates are keyed by their path
# and rebuilt per worktree, and incremental (debug) builds are not cached by sccache at all (release is).
set -e
cd "$(dirname "$0")/.."
main=$(pwd)
case "$1" in
  add)
    name=$2; branch=$3; base=${4:-main}
    [ -n "$name" ] && [ -n "$branch" ] || { echo "usage: sh tools/worktree.sh add <name> <branch> [base]"; exit 2; }
    dir="../zomboid-rs-$name"
    git worktree add -q "$dir" -b "$branch" "$base"
    # .gitignore lists `decompiled/` and `profile/` (directories); a symlink needs its own exclude entry
    exclude="$(git rev-parse --git-common-dir)/info/exclude"
    for e in /decompiled /profile; do grep -qx "$e" "$exclude" 2>/dev/null || echo "$e" >> "$exclude"; done
    case "$(uname -s)" in
      MINGW*|MSYS*|CYGWIN*)
        for link in decompiled profile; do
          if [ -d "$main/$link" ]; then
            # no argument conversion: it breaks the quotes of a path with spaces
            MSYS2_ARG_CONV_EXCL='*' cmd /c mklink /J "$(cygpath -w "$dir/$link")" "$(cygpath -w "$main/$link")" >/dev/null
          fi
        done
        ;;
      *)
        ln -s "$main/decompiled" "$dir/decompiled"
        ln -s "$main/profile" "$dir/profile"
        ;;
    esac
    mkdir -p "$dir/target/oracle"
    if command -v sccache >/dev/null 2>&1 && [ ! -e "$dir/.cargo/config.toml" ]; then
      mkdir -p "$dir/.cargo"
      {
        echo "# written by tools/worktree.sh because sccache was on PATH; local to this worktree, git-excluded"
        echo "[build]"
        echo 'rustc-wrapper = "sccache"'
        if [ -n "$SCCACHE_DIR" ]; then echo; echo "[env]"; echo "SCCACHE_DIR = \"$SCCACHE_DIR\""; fi
      } > "$dir/.cargo/config.toml"
      grep -qx "/.cargo/config.toml" "$exclude" 2>/dev/null || echo "/.cargo/config.toml" >> "$exclude"
      echo "sccache found: $dir/.cargo/config.toml uses it (delete that file to build without)"
    fi
    # luaexpose.txt is the measurement tools/gen_lua_expose.py reads; it is produced by `sh tools/oracle.sh luaexpose`
    [ -f target/oracle/luaexpose.txt ] && cp target/oracle/luaexpose.txt "$dir/target/oracle/"
    echo "worktree $dir on branch $branch (from $base)"
    ;;
  rm)
    name=$2
    [ -n "$name" ] || { echo "usage: sh tools/worktree.sh rm <name>"; exit 2; }
    git worktree remove "../zomboid-rs-$name"
    echo "removed ../zomboid-rs-$name (its branch is kept; delete it with git branch -d once merged)"
    ;;
  ls)
    git worktree list
    ;;
  *)
    echo "usage: sh tools/worktree.sh add|rm|ls ..."; exit 2
    ;;
esac
