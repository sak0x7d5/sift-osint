#!/usr/bin/env python3
"""Report and prune the disk used by Rust builds of this repository.

Both cargo workspaces (the port under crates/ and the desktop app under
apps/desktop/src-tauri) build into one target directory: <repo>/target, or
CARGO_TARGET_DIR when that is set (see .cargo/config.toml). A target directory
only ever grows: every toolchain update, feature change or profile change adds
new compiled units beside the old ones, and cargo never removes the old ones.
This script shows where the space went and removes what is no longer used.

    python devel/cargo_disk.py                      # report (the default)
    python devel/cargo_disk.py prune --older-than 14 --dry-run
    python devel/cargo_disk.py prune --older-than 14
    python devel/cargo_disk.py prune --incremental  # incremental caches only
    python devel/cargo_disk.py prune --legacy       # old per-workspace target/

`prune --older-than N` removes every compiled unit that has not been rebuilt in
N days, from every profile, the way cargo-sweep does. Cargo does not touch a
unit it reuses, so a dependency that is still in use but has not changed in N
days goes too and is compiled once more on the next build. Nothing breaks: a
unit is removed whole (its fingerprint with its outputs), so cargo sees it as
never built. To start completely fresh, `cargo clean` (or `cargo clean
--release`, `cargo clean --profile dev`, `cargo clean -p <crate>`) still works.

Standard library only, so it runs on any Python 3.9+ with no setup.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

# Where each workspace built before .cargo/config.toml pointed both at one
# directory. Left behind by an older checkout, they are pure waste now.
LEGACY_TARGETS = [REPO / "apps" / "desktop" / "src-tauri" / "target"]

# Entries of a target directory that are not profiles.
NOT_PROFILES = {"doc", "package", "tmp", "flycheck0", "wheels", "maturin"}

# Cargo's unit hash: 16 lowercase hex digits, after a dash in the old layout.
HASH = re.compile(r"^[0-9a-f]{16}$")
OLD_LAYOUT_HASH = re.compile(r"-([0-9a-f]{16})(?:\.|$)")

# Above this, the report suggests pruning.
WARN_BYTES = 20 * 1024**3


def human(n: float) -> str:
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if n < 1024 or unit == "TB":
            return f"{n:.1f} {unit}" if unit != "B" else f"{int(n)} B"
        n /= 1024
    raise AssertionError


def tree_size_and_mtime(path: Path) -> tuple[int, float]:
    """Total bytes under path, and the newest modification time in it."""
    total, newest = 0, 0.0
    try:
        st = path.lstat()
    except OSError:
        return 0, 0.0
    if not path.is_dir() or path.is_symlink():
        return st.st_size, st.st_mtime
    newest = st.st_mtime
    for root, dirs, files in os.walk(path):
        for name in files + dirs:
            try:
                st = os.lstat(os.path.join(root, name))
            except OSError:
                continue
            if name in files:
                total += st.st_size
            newest = max(newest, st.st_mtime)
    return total, newest


def size(path: Path) -> int:
    return tree_size_and_mtime(path)[0]


def target_dir() -> Path:
    """Ask cargo, so CARGO_TARGET_DIR and .cargo/config.toml are honoured."""
    try:
        out = subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"],
            cwd=REPO, capture_output=True, text=True, check=True, timeout=120,
        ).stdout
        return Path(json.loads(out)["target_directory"])
    except (OSError, subprocess.SubprocessError, ValueError, KeyError):
        env = os.environ.get("CARGO_TARGET_DIR")
        return Path(env) if env else REPO / "target"


def cargo_home() -> Path:
    env = os.environ.get("CARGO_HOME")
    return Path(env) if env else Path.home() / ".cargo"


def profile_dirs(target: Path) -> list[Path]:
    """target/<profile> and target/<triple>/<profile> directories."""
    found = []
    if not target.is_dir():
        return found
    for entry in sorted(target.iterdir()):
        if not entry.is_dir() or entry.name in NOT_PROFILES:
            continue
        if (entry / "build").is_dir() or (entry / ".fingerprint").is_dir() \
                or (entry / "deps").is_dir():
            found.append(entry)
        else:  # a target triple, e.g. x86_64-pc-windows-msvc/release
            found.extend(p for p in sorted(entry.iterdir())
                         if p.is_dir() and ((p / "build").is_dir()
                                            or (p / ".fingerprint").is_dir()))
    return found


def units(profile: Path) -> dict[str, list[Path]]:
    """Every compiled unit in a profile directory, keyed by its hash.

    New layout (build-dir): build/<package>/<hash>/ holds a unit whole.
    Old layout: one unit is spread over .fingerprint/<name>-<hash>/,
    deps/<files with -<hash>> and build/<name>-<hash>/.
    """
    grouped: dict[str, list[Path]] = defaultdict(list)
    build = profile / "build"
    if build.is_dir():
        for pkg in build.iterdir():
            if not pkg.is_dir():
                continue
            children = list(pkg.iterdir())
            if children and all(HASH.match(c.name) for c in children if c.is_dir()) \
                    and any(c.is_dir() for c in children):
                for c in children:
                    if c.is_dir():
                        grouped[c.name].append(c)
            else:
                m = OLD_LAYOUT_HASH.search(pkg.name)
                if m:
                    grouped[m.group(1)].append(pkg)
    for sub in (".fingerprint", "deps"):
        d = profile / sub
        if d.is_dir():
            for entry in d.iterdir():
                m = OLD_LAYOUT_HASH.search(entry.name)
                if m:
                    grouped[m.group(1)].append(entry)
    return grouped


def remove(path: Path, dry_run: bool) -> int:
    freed = size(path)
    if dry_run:
        return freed
    try:
        if path.is_dir() and not path.is_symlink():
            shutil.rmtree(path)
        else:
            path.unlink()
    except OSError as exc:  # e.g. a running .exe on Windows
        print(f"  could not remove {path}: {exc}", file=sys.stderr)
        return 0
    return freed


def report(_args) -> int:
    target = target_dir()
    print(f"Target directory: {target}")
    if not target.is_dir():
        print("  (not built yet)")
    total = size(target) if target.is_dir() else 0
    for profile in profile_dirs(target):
        p_size = size(profile)
        inc = size(profile / "incremental")
        n = len(units(profile))
        print(f"  {profile.relative_to(target)!s:<28} {human(p_size):>10}"
              f"   {n} units, incremental {human(inc)}")
    print(f"  {'total':<28} {human(total):>10}")

    legacy = [(p, size(p)) for p in LEGACY_TARGETS if p.is_dir()]
    if legacy:
        print("\nLeft over from before the shared target directory "
              "(`prune --legacy` removes them):")
        for p, s in legacy:
            print(f"  {p}  {human(s)}")

    home = cargo_home()
    if home.is_dir():
        print(f"\nCargo home: {home}")
        for sub in ("registry", "git"):
            if (home / sub).is_dir():
                print(f"  {sub:<28} {human(size(home / sub)):>10}")
        print("  (cargo trims downloads it has not used in months on its own)")

    anchor = target if target.exists() else REPO
    usage = shutil.disk_usage(anchor)
    print(f"\nFree on that drive: {human(usage.free)} of {human(usage.total)}")
    if total + sum(s for _, s in legacy) > WARN_BYTES:
        print("\nThat is a lot of build output. Try:\n"
              "  python devel/cargo_disk.py prune --older-than 14")
    return 0


def prune(args) -> int:
    if args.older_than is None and not args.incremental and not args.legacy:
        print("Say what to prune: --older-than DAYS, --incremental and/or --legacy.",
              file=sys.stderr)
        return 2
    verb = "Would free" if args.dry_run else "Freed"
    target = target_dir()
    freed = 0

    if args.legacy:
        for p in LEGACY_TARGETS:
            if p.is_dir():
                print(f"{'Would remove' if args.dry_run else 'Removing'} {p}")
                freed += remove(p, args.dry_run)

    for profile in profile_dirs(target):
        if args.incremental and (profile / "incremental").is_dir():
            freed += remove(profile / "incremental", args.dry_run)
        if args.older_than is not None:
            cutoff = time.time() - args.older_than * 86400
            stale = 0
            for parts in units(profile).values():
                newest = max(tree_size_and_mtime(p)[1] for p in parts)
                if newest < cutoff:
                    stale += 1
                    for p in parts:
                        freed += remove(p, args.dry_run)
            # Incremental session directories age the same way.
            inc = profile / "incremental"
            if inc.is_dir() and not args.incremental:
                for d in inc.iterdir():
                    if tree_size_and_mtime(d)[1] < cutoff:
                        freed += remove(d, args.dry_run)
            if stale:
                print(f"  {profile.relative_to(target)}: {stale} units not rebuilt "
                      f"in {args.older_than} days")

    print(f"{verb} {human(freed)}.")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("report", help="show where build output is and how big it is")
    p = sub.add_parser("prune", help="remove build output that is no longer used")
    p.add_argument("--older-than", type=float, metavar="DAYS",
                   help="remove compiled units not rebuilt in DAYS days")
    p.add_argument("--incremental", action="store_true",
                   help="remove every incremental-compilation cache")
    p.add_argument("--legacy", action="store_true",
                   help="remove the old per-workspace target directories")
    p.add_argument("--dry-run", action="store_true",
                   help="say what would be removed, remove nothing")
    args = parser.parse_args(argv)
    return prune(args) if args.command == "prune" else report(args)


if __name__ == "__main__":
    sys.exit(main())
