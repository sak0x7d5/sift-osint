"""One version number for the whole project.

The Python package, the Rust workspace, the desktop app and the npm package
each keep their own copy of the version, and so do three lock files. A release
is one tag for all of them, so they have to agree.

    python devel/version.py                       check that every copy agrees
    python devel/version.py --tag v0.3.0          ... and that a tag matches
    python devel/version.py set 0.3.0             write one version everywhere
    python devel/version.py notes                 this version's part of CHANGELOG.md

A release candidate is tagged `v0.3.0-rc.1` on a tree that already says 0.3.0:
what people test is what gets released, so only the tag names the candidate.

Standard library only, because the release workflow runs it before anything is
installed.
"""

from __future__ import annotations

import argparse
import re
import sys
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

VERSION = r"[0-9]+\.[0-9]+\.[0-9]+"
TAG = re.compile(rf"v(?P<version>{VERSION})(?P<candidate>-rc\.[0-9]+)?")

# Our own crates in a Cargo.lock. The `source` line that follows a registry
# crate's version is what tells a stranger called `sift-something` from ours.
LOCKED_CRATE = (
    rf'(?m)^name = "sift-[a-z-]+"\nversion = "({VERSION})"\n(?!source = )'
)


@dataclass(frozen=True, slots=True)
class Copy:
    """Where a version is written. Group 1 of `pattern` is the version."""

    path: str
    pattern: str
    # None means "one or more", for the lock files.
    count: int | None = 1


COPIES = (
    Copy("pyproject.toml", rf'(?m)^version = "({VERSION})"$'),
    Copy("Cargo.toml", rf'(?m)^version = "({VERSION})"$'),
    Copy("Cargo.lock", LOCKED_CRATE, None),
    Copy("apps/desktop/src-tauri/Cargo.toml", rf'(?m)^version = "({VERSION})"$'),
    Copy("apps/desktop/src-tauri/Cargo.lock", LOCKED_CRATE, None),
    Copy(
        "apps/desktop/src-tauri/tauri.conf.json",
        rf'(?m)^  "version": "({VERSION})",$',
    ),
    Copy("apps/desktop/package.json", rf'(?m)^  "version": "({VERSION})",$'),
    Copy(
        "apps/desktop/package-lock.json",
        rf'"name": "sift-osint-desktop",\n\s+"version": "({VERSION})"',
        2,
    ),
    # What `app_status` answers, checked against the real command by
    # src-tauri/tests/fixtures.rs.
    Copy(
        "apps/desktop/src/lib/api/fixtures/app_status.json",
        rf'"app_version": "({VERSION})"',
    ),
)


def _read(copy: Copy, root: Path) -> tuple[str, list[re.Match[str]]]:
    # newline="" keeps the line endings as they are, so `set` never rewrites
    # a whole file.
    with (root / copy.path).open(encoding="utf-8", newline="") as file:
        text = file.read()
    # A Windows checkout has CRLF, which neither `\n` nor `$` allows for.
    pattern = copy.pattern.replace(r"\n", r"\r?\n").replace("$", r"(?=\r?$)")
    matches = list(re.finditer(pattern, text))
    if not matches or (copy.count is not None and len(matches) != copy.count):
        raise SystemExit(
            f"{copy.path}: expected {copy.count or 'at least one'} version, "
            f"found {len(matches)}. Update COPIES in devel/version.py."
        )
    return text, matches


def versions(root: Path = ROOT) -> Iterator[tuple[str, str]]:
    """Every (file, version) pair there is."""
    for copy in COPIES:
        for match in _read(copy, root)[1]:
            yield copy.path, match[1]


def write(version: str, root: Path = ROOT) -> None:
    for copy in COPIES:
        text, matches = _read(copy, root)
        for match in reversed(matches):
            text = text[: match.start(1)] + version + text[match.end(1) :]
        with (root / copy.path).open("w", encoding="utf-8", newline="") as file:
            file.write(text)


def problems(tag: str | None = None, root: Path = ROOT) -> list[str]:
    found = list(versions(root))
    distinct = sorted({version for _, version in found})
    if len(distinct) != 1:
        lines = [f"  {version}  {path}" for path, version in dict.fromkeys(found)]
        return ["the version differs between files:", *lines]
    if tag is None:
        return []
    match = TAG.fullmatch(tag)
    if match is None:
        return [f"{tag} is not a release tag. Use vX.Y.Z or vX.Y.Z-rc.N."]
    if match["version"] != distinct[0]:
        return [f"{tag} does not match the version in the files, {distinct[0]}."]
    return []


def notes(root: Path = ROOT) -> str:
    """What CHANGELOG.md says about the current version."""
    version = next(versions(root))[1]
    text = (root / "CHANGELOG.md").read_text(encoding="utf-8")
    match = re.search(
        rf"(?ms)^## {re.escape(version)}\b[^\n]*\n(.*?)(?=^## |\Z)", text
    )
    if match is None or not match[1].strip():
        raise SystemExit(f"CHANGELOG.md says nothing under '## {version}'.")
    return match[1].strip()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("--tag", help="also check that this tag matches")
    commands = parser.add_subparsers(dest="command")
    setter = commands.add_parser("set", help="write one version everywhere")
    setter.add_argument("version")
    commands.add_parser("notes", help="print this version's changelog")
    arguments = parser.parse_args(argv)

    if arguments.command == "notes":
        # The changelog may hold any character and a Windows console may not.
        sys.stdout.reconfigure(encoding="utf-8")
        print(notes())
        return 0
    if arguments.command == "set":
        if re.fullmatch(VERSION, arguments.version) is None:
            parser.error(f"{arguments.version} is not X.Y.Z")
        write(arguments.version)

    found = problems(arguments.tag)
    if found:
        print("\n".join(found), file=sys.stderr)
        return 1
    print(next(versions())[1])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
