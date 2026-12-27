"""Write the licences of everything the Windows installer contains.

Almost every library the desktop app is built from asks for its copyright
notice to travel with the program, so the installer puts this list beside the
app. It is made at build time from the libraries that were really used, and
never committed, so it cannot fall behind the lock files.

    python devel/third_party_licenses.py THIRD-PARTY-LICENSES.txt

It needs `cargo`, and `npm ci` to have run in apps/desktop. It fails on a
library whose licence is not in ALLOWED: that is a decision for a person, and
the time to make it is before the library ships.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DESKTOP = ROOT / "apps" / "desktop"

# What the installer is built for.
TARGET = "x86_64-pc-windows-msvc"

# Licences that let an MIT program ship the library, given its notice. MPL-2.0
# also asks for the library's own source to be available, which the link beside
# each entry gives; the library is used unmodified.
ALLOWED = frozenset(
    {
        "0BSD",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "BSL-1.0",
        "CC0-1.0",
        "CDLA-Permissive-2.0",
        "ISC",
        "MIT",
        "MIT-0",
        "MPL-2.0",
        "Unicode-3.0",
        "Unlicense",
        "Zlib",
    }
)

# The packages the front end's own code imports. What they depend on is added.
FRONT_END = ("svelte", "@sveltejs/kit", "@tauri-apps/api")

LICENCE_FILE = re.compile(r"(un)?licen[cs]e|copying|copyright|notice", re.IGNORECASE)


@dataclass(frozen=True, order=True)
class Library:
    name: str
    version: str
    licence: str
    source: str
    authors: tuple[str, ...]
    texts: tuple[str, ...]


def is_allowed(expression: str) -> bool:
    """Whether an SPDX expression can be met with ALLOWED licences alone.

    Every part joined by AND has to offer one. `MIT/Apache-2.0` is how older
    crates write OR.
    """
    flat = re.sub(r"[()]", " ", expression).replace("/", " OR ")
    return all(
        any(choice.strip() in ALLOWED for choice in part.split(" OR "))
        for part in flat.split(" AND ")
    )


def licence_texts(folder: Path) -> tuple[str, ...]:
    """The licence and notice files a library was published with."""
    return tuple(
        path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
        for path in sorted(folder.iterdir())
        if path.is_file() and LICENCE_FILE.match(path.name)
    )


def linked(metadata: dict) -> list[str]:
    """Ids of the crates that end up in the app: `cargo metadata`'s graph
    without what only builds or tests it."""
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    seen: set[str] = set()
    waiting = [metadata["resolve"]["root"]]
    while waiting:
        crate = waiting.pop()
        if crate in seen:
            continue
        seen.add(crate)
        waiting.extend(
            dependency["pkg"]
            for dependency in nodes[crate]["deps"]
            if any(kind["kind"] is None for kind in dependency["dep_kinds"])
        )
    return sorted(seen)


def crates() -> list[Library]:
    metadata = json.loads(
        subprocess.run(
            [
                "cargo", "metadata", "--format-version", "1", "--locked",
                "--filter-platform", TARGET,
            ],
            cwd=DESKTOP / "src-tauri",
            check=True,
            stdout=subprocess.PIPE,
        ).stdout
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    return [
        Library(
            name=package["name"],
            version=package["version"],
            licence=package["license"] or "",
            source=f"https://crates.io/crates/{package['name']}/{package['version']}",
            authors=tuple(package["authors"]),
            texts=licence_texts(Path(package["manifest_path"]).parent),
        )
        for package in map(packages.__getitem__, linked(metadata))
        # Without a source it is this repository's own code.
        if package["source"] is not None
    ]


def front_end() -> list[Library]:
    modules = DESKTOP / "node_modules"
    found: dict[str, Library] = {}
    waiting = list(FRONT_END)
    while waiting:
        name = waiting.pop()
        if name in found:
            continue
        folder = modules / name
        package = json.loads((folder / "package.json").read_text(encoding="utf-8"))
        author = package.get("author", "")
        found[name] = Library(
            name=name,
            version=package["version"],
            licence=package.get("license", ""),
            source=f"https://www.npmjs.com/package/{name}/v/{package['version']}",
            authors=(author if isinstance(author, str) else author.get("name", ""),),
            texts=licence_texts(folder),
        )
        waiting.extend(package.get("dependencies", {}))
    return list(found.values())


def render(libraries: Iterable[Library], assets: Iterable[tuple[str, str]]) -> str:
    """The whole file. Libraries with the same text share one copy of it."""
    ordered = sorted(libraries)
    by_text: dict[str, list[Library]] = {}
    for library in ordered:
        for text in library.texts:
            by_text.setdefault(text, []).append(library)

    rule = "=" * 78
    lines = [
        "sift-osint includes the third-party work listed here. Its own licence is",
        "LICENSE.txt, and NOTICE.md says where the site list comes from.",
        "",
        rule,
        "LIBRARIES",
        rule,
        "",
    ]
    for library in ordered:
        lines.append(f"{library.name} {library.version}  ({library.licence})")
        lines.append(f"    {library.source}")
        if not library.texts:
            by = ", ".join(author for author in library.authors if author)
            lines.append(
                "    Published without a licence file"
                + (f". Copyright its authors: {by}" if by else "")
            )
    for title, text in assets:
        lines += ["", rule, title, rule, "", text.strip()]
    for text, users in by_text.items():
        names = ", ".join(f"{library.name} {library.version}" for library in users)
        lines += ["", rule, names, rule, "", text]
    return "\n".join(lines) + "\n"


def main(arguments: list[str]) -> int:
    if len(arguments) != 1:
        print("usage: third_party_licenses.py OUTPUT", file=sys.stderr)
        return 2
    libraries = crates() + front_end()
    refused = [library for library in libraries if not is_allowed(library.licence)]
    for library in refused:
        print(
            f"{library.name} {library.version}: licence {library.licence!r} is not in "
            "ALLOWED. Read it, then add it there or drop the library.",
            file=sys.stderr,
        )
    if refused:
        return 1
    assets = [
        (
            "IBM Plex fonts",
            (DESKTOP / "static/fonts/OFL.txt").read_text(encoding="utf-8"),
        ),
        (
            "Lucide icons",
            (DESKTOP / "licenses/lucide.txt").read_text(encoding="utf-8"),
        ),
    ]
    Path(arguments[0]).write_text(
        render(libraries, assets), encoding="utf-8", newline="\n"
    )
    print(f"{len(libraries)} libraries written to {arguments[0]}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
