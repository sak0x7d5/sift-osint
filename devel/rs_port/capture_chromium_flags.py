"""Record the exact command line Chromium is launched with by a real scan.

Starts the project's own `PlaywrightEngine` the way a scan does (default
arguments, so headless, humanized, a fresh context with ignore_https_errors),
opens one `about:blank` page so a renderer process exists, reads the process
table, and writes what it saw as JSON. No external site is contacted.

Not run by the tests: it launches a real browser.

    python devel/rs_port/capture_chromium_flags.py --out chromium-flags.json

Process inspection uses `psutil` if it is installed, else PowerShell's
`Get-CimInstance Win32_Process` on Windows, else `ps` elsewhere.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))


def list_processes() -> tuple[str, list[dict[str, Any]]]:
    """Return (method, [{pid, ppid, exe, cmdline}])."""
    try:
        import psutil
    except ImportError:
        psutil = None
    if psutil is not None:
        rows = []
        for proc in psutil.process_iter(["pid", "ppid", "exe", "cmdline"]):
            info = proc.info
            rows.append(
                {
                    "pid": info["pid"],
                    "ppid": info["ppid"],
                    "exe": info["exe"],
                    "cmdline": info["cmdline"] or [],
                }
            )
        return "psutil", rows

    if os.name == "nt":
        script = (
            "Get-CimInstance Win32_Process | "
            "Select-Object ProcessId,ParentProcessId,ExecutablePath,CommandLine | "
            "ConvertTo-Json -Compress"
        )
        completed = subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", script],
            capture_output=True, text=True, encoding="utf-8", check=True, timeout=120,
        )
        raw = json.loads(completed.stdout)
        if isinstance(raw, dict):
            raw = [raw]
        return "Get-CimInstance Win32_Process", [
            {
                "pid": item["ProcessId"],
                "ppid": item["ParentProcessId"],
                "exe": item["ExecutablePath"],
                "cmdline": item["CommandLine"] or "",
            }
            for item in raw
        ]

    completed = subprocess.run(
        ["ps", "-eo", "pid=,ppid=,args="],
        capture_output=True, text=True, check=True, timeout=60,
    )
    rows = []
    for line in completed.stdout.splitlines():
        pid, ppid, args = line.split(None, 2)
        rows.append({"pid": int(pid), "ppid": int(ppid), "exe": None, "cmdline": args})
    return "ps", rows


def _text(cmdline: str | list[str]) -> str:
    return cmdline if isinstance(cmdline, str) else " ".join(cmdline)


def _split_windows(command_line: str) -> list[str]:
    """Split a Windows command line the way the C runtime does."""
    import ctypes

    argc = ctypes.c_int()
    shell32 = ctypes.windll.shell32
    shell32.CommandLineToArgvW.restype = ctypes.POINTER(ctypes.c_wchar_p)
    argv = shell32.CommandLineToArgvW(command_line, ctypes.byref(argc))
    try:
        return [argv[i] for i in range(argc.value)]
    finally:
        ctypes.windll.kernel32.LocalFree(argv)


def _argv(cmdline: str | list[str]) -> list[str]:
    if isinstance(cmdline, list):
        return cmdline
    if os.name == "nt":
        return _split_windows(cmdline)
    return cmdline.split()


async def capture() -> dict[str, Any]:
    from importlib.metadata import version

    import cloakbrowser
    from cloakbrowser import binary_info

    from sift_osint.playwright_engine import PlaywrightEngine

    info = binary_info()
    binary = str(Path(info["binary_path"]))

    async with PlaywrightEngine(concurrency=1) as engine:
        page = await engine.context.new_page()
        await page.goto("about:blank")
        browser_version = engine.browser.version
        method, processes = list_processes()
        await page.close()

    def is_ours(row: dict[str, Any]) -> bool:
        exe = row["exe"] or (_argv(row["cmdline"])[0] if row["cmdline"] else "")
        return os.path.normcase(os.path.normpath(exe)) == os.path.normcase(
            os.path.normpath(binary)
        )

    chromium = [row for row in processes if is_ours(row)]
    ours = {row["pid"] for row in chromium}
    # The browser process is the one whose parent is not another of ours.
    roots = [row for row in chromium if row["ppid"] not in ours]
    if len(roots) != 1:
        raise RuntimeError(
            f"expected exactly one root Chromium process, found {len(roots)}"
        )
    root = roots[0]

    children: list[dict[str, Any]] = []
    for row in chromium:
        if row is root:
            continue
        argv = _argv(row["cmdline"])
        kind = next((a.split("=", 1)[1] for a in argv if a.startswith("--type=")), "?")
        children.append({"type": kind, "argv": argv[1:]})
    children.sort(key=lambda item: (item["type"], item["argv"]))

    return {
        "captured_with": method,
        "platform": sys.platform,
        "binary_path": binary,
        "binary_info": info,
        "browser_version_reported": browser_version,
        "cloakbrowser_version": getattr(cloakbrowser, "__version__", None) or version("cloakbrowser"),
        "playwright_version": version("playwright"),
        "engine_launch": {
            "class": "sift_osint.playwright_engine.PlaywrightEngine",
            "launch_async_kwargs": {
                "headless": True,
                "humanize": True,
                "handle_sigint": False,
            },
            "new_context_kwargs": {"ignore_https_errors": True, "proxy": None},
        },
        "browser_process": {
            "argv0": _argv(root["cmdline"])[0],
            "args": _argv(root["cmdline"])[1:],
            "raw_command_line": _text(root["cmdline"]),
        },
        "child_processes": children,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    result = asyncio.run(capture())
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(
        json.dumps(result, indent=2, ensure_ascii=True) + "\n", encoding="utf-8"
    )
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
