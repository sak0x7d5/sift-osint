"""The switch between a Python module and its Rust replacement.

The tool is being ported to Rust one module at a time while Python keeps
running the app. A ported module is reached through `sift_rs`, an extension
built from `crates/sift-py` and shipped as its own optional distribution
(`sift-rs`). It is never a dependency of this package: the updater installs
from a git tag, so making it required would mean everyone updating suddenly
needed a Rust compiler. Without it, every module runs its Python copy exactly
as before.

This file is the ONLY place that imports `sift_rs` or reads the switch. One
place means one answer to "is detection running on Rust right now?", and a
missing or broken extension is handled once instead of at every call site.

The switch is `SIFT_RS` (or the legacy `SHERLOCK_RS`): a comma-separated list
of module names, or `all`. Rust runs for a module only when all three hold --
it was asked for, the extension imports, and the extension *says* it has that
module (`sift_rs.features()`). The last condition is what makes `all` safe to
leave on: it means "whatever is ported in this build", never "route to code
that is not there yet", so a Rust build from before a module was ported keeps
that module on Python instead of failing.

Nothing here raises. A switch that crashed the scan would be strictly worse
than no switch, because the Python copy is always there to fall back to.

But falling back must not be silent when someone asked for a specific module:
`SIFT_RS=detction` quietly running Python is how a parity run "passes" without
exercising a line of Rust. So each name requested explicitly and not available
gets one warning, raised when the switch is first consulted -- not when that
module asks, because a misspelt name is never asked about. `all` never warns:
it is a request for whatever exists, and an empty answer is a valid one.

With the switch unset, `sift_rs` is not even imported. "Off" has to mean the
process behaves as if the extension were not installed, including its import
side effects and its import failures.

The decision is made lazily and cached for the life of the process. It is read
on hot paths -- once per site result -- and the environment and the installed
extension do not change mid-run. `reset_cache()` exists for tests, which do
change both.
"""

from __future__ import annotations

import importlib
import os
import threading
import warnings
from dataclasses import dataclass
from types import ModuleType

from sift_osint.legacy import env_value

#: Read as `SIFT_RS`, falling back to `SHERLOCK_RS`, via `legacy.env_value`.
SWITCH_NAME = "RS"
#: The switch value meaning "every module this build of sift_rs provides".
ALL = "all"
#: The extension's import name, fixed by `crates/sift-py`.
EXTENSION_NAME = "sift_rs"


@dataclass(frozen=True)
class _Decision:
    module: ModuleType | None
    # Modules requested AND provided by the extension: the ones that run on
    # Rust. Computed once, so `rust_enabled` is a set lookup.
    enabled: frozenset[str]


_lock = threading.Lock()
_decision: _Decision | None = None


def _parse_switch(value: str | None) -> tuple[frozenset[str], bool]:
    """The explicitly named modules, and whether `all` was given.

    Lowercased and stripped so `SIFT_RS="Detection, database"` means what it
    obviously means; empty items from a stray comma are dropped.
    """
    if not value:
        return frozenset(), False
    names = {part.strip().lower() for part in value.split(",")}
    names.discard("")
    wants_all = ALL in names
    names.discard(ALL)
    return frozenset(names), wants_all


def _import_extension() -> tuple[ModuleType | None, str]:
    """The extension, or None and the reason it is unusable.

    Deliberately broad. A broken build fails in ways ImportError does not
    cover: a Rust panic during module init surfaces as PyO3's PanicException,
    which derives from BaseException, not Exception. Any of them means "no
    Rust", never "no scan". Only an interrupt or an exit is let through.
    """
    try:
        return importlib.import_module(EXTENSION_NAME), ""
    except (KeyboardInterrupt, SystemExit):
        raise
    except ModuleNotFoundError:
        return None, f"the {EXTENSION_NAME} extension is not installed"
    except BaseException as error:
        return None, f"the {EXTENSION_NAME} extension failed to import ({error!r})"


def _provided_features(module: ModuleType) -> frozenset[str] | None:
    """What the extension says it implements, or None if it cannot say."""
    try:
        return frozenset(str(name) for name in module.features())
    except (KeyboardInterrupt, SystemExit):
        raise
    except BaseException:
        return None


def _warn_unavailable(names: frozenset[str], reason: str) -> None:
    # stacklevel points past the cache machinery at whoever first consulted
    # the switch, which is the most useful line a warning here can name.
    for name in sorted(names):
        warnings.warn(
            f"SIFT_RS asks for {name!r} on Rust, but {reason}; "
            f"running the Python version instead.",
            RuntimeWarning,
            stacklevel=5,
        )


def _decide() -> _Decision:
    requested, wants_all = _parse_switch(env_value(os.environ, SWITCH_NAME))
    if not requested and not wants_all:
        return _Decision(module=None, enabled=frozenset())

    module, reason = _import_extension()
    provided: frozenset[str] = frozenset()
    if module is not None:
        features = _provided_features(module)
        if features is None:
            reason = f"{EXTENSION_NAME}.features() failed"
        else:
            provided = features

    enabled = provided if wants_all else requested & provided
    if not wants_all:
        missing = requested - provided
        if missing:
            _warn_unavailable(
                missing, reason or f"this {EXTENSION_NAME} build does not provide it"
            )
    return _Decision(module=module, enabled=enabled)


def _current() -> _Decision:
    global _decision
    decision = _decision
    if decision is None:
        with _lock:
            if _decision is None:
                _decision = _decide()
            decision = _decision
    return decision


def rust_enabled(name: str) -> bool:
    """Whether module `name` should run on Rust in this process.

    `name` is the Python module being replaced, without `.py` (`"detection"`).
    Never raises; any doubt resolves to False, meaning "use Python".
    """
    try:
        return name.lower() in _current().enabled
    except (KeyboardInterrupt, SystemExit):
        raise
    except BaseException:
        return False


def rust_module() -> ModuleType | None:
    """The imported `sift_rs`, or None when it is off, missing, or broken.

    Gate every use on `rust_enabled(name)` first. The module being importable
    says nothing about whether the caller's module is ported in this build.
    """
    try:
        return _current().module
    except (KeyboardInterrupt, SystemExit):
        raise
    except BaseException:
        return None


def reset_cache() -> None:
    """Forget the cached decision so the next call re-reads the switch.

    For tests. The warning-once guarantee is per decision, so a reset also
    lets an unavailable name warn again.
    """
    global _decision
    with _lock:
        _decision = None
