# The Rust port

sift-osint is being moved to Rust one module at a time. Python keeps running
the app the whole way: each ported module is switched on by itself, checked
against the existing Python tests, and only then does the Python copy go.

**Rust is optional until the CLI is fully Rust.** Without a Rust toolchain, or
without the bridge installed, the Python package installs and behaves exactly
as before. Nothing in the main `pyproject.toml` depends on anything here.

## The crates

"Live" means the Python module runs on this crate when `SIFT_RS` names it
(the name is in `FEATURES` in `crates/sift-py/src/lib.rs`). "Native" means
ported and tested in Rust but not called from Python yet.

| Crate | Holds | State |
|---|---|---|
| `sift-core` | result types, detection rules, site manifest | **Live:** `detection`, `wmn_adapter`. **Native:** `result.py`, `sites.py`, `investigation_context.py`, `ai_rate_limit.py`, `pass_one_runtime.py` |
| `sift-store` | SQLite, config, settings, paths | **Live:** `database`. **Native:** `settings.py`, `ai_config.py`, `legacy.py` (paths and old-name fallbacks) |
| `sift-net` | the browser-free HTTP engine (httpx's behaviour on reqwest + rustls) | **Live:** `http_engine` |
| `sift-browser` | CloakBrowser launch and control over CDP, plus its consent-gated downloader | **Live:** `playwright_engine` (launches an installed binary only; never downloads from a scan) |
| `sift-extract` | page HTML to bounded text for the model | **Built, deliberately NOT live:** `content_extraction` is not in `FEATURES`, because the Phase 5 corpus comparison found it short of parity. Its functions are exported and reachable only by calling them directly |
| `sift-ai` | model providers, llama-server, Pass 1 and Pass 2 | empty stub |
| `sift-scan` | the scan orchestrator, calibration, auto transport | empty stub |
| `sift-window` | the two Windows calls behind the desktop app's own title bar; the only crate with unsafe code | used by `apps/desktop`; empty on other systems |
| `sift-cli` | the `sift` binary | only `--version` works |
| `sift-py` | the temporary bridge Python imports as `sift_rs` | the bridge itself; deleted when Python is gone |

Two diagnosis switches, both off by default: `SIFT_RS_TRACE=1` prints a line
when each Rust fetch engine starts and closes (with its request count), so a
run can prove which backend it used; `SIFT_BROWSER_TRACE=1` prints every
navigation event the Rust browser's page wait sees.

## Building and testing

From the repository root:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`sift-py` links against Python, so these need a Python 3.13 on `PATH` (or
`PYO3_PYTHON` pointing at one).

## Disk use

Both cargo workspaces, this one and the desktop app's (`apps/desktop/src-tauri`),
build into one directory, `target/` at the repository root (`.cargo/config.toml`).
Dependencies compiled with the same version, features and profile are built once
and reused by both; dev builds skip debuginfo for dependencies. A target
directory still only grows, so check on it now and then:

```bash
python devel/cargo_disk.py                              # where the space went
python devel/cargo_disk.py prune --older-than 14 --dry-run
python devel/cargo_disk.py prune --older-than 14        # drop units not rebuilt in 14 days
python devel/cargo_disk.py prune --legacy               # the desktop app's old src-tauri/target
cargo clean --release                                   # or start a profile from scratch
```

To keep build output off the system drive, set `CARGO_TARGET_DIR` to a folder on
another drive (on Windows: `setx CARGO_TARGET_DIR D:\cargo-target\sift-osint`, then
open a new terminal). It overrides `.cargo/config.toml` for both workspaces.

## Using the Rust code from Python

Build the bridge into the virtualenv that runs sift-osint:

```bash
maturin develop -m crates/sift-py/Cargo.toml        # with that venv active
# or, without maturin on your PATH as a command:
pip install maturin
pip install --no-build-isolation ./crates/sift-py   # venv active, so pip finds maturin
```

Then turn modules on with `SIFT_RS` (the old `SHERLOCK_RS` also works):

```bash
SIFT_RS=detection,database sift-osint someuser   # just these two
SIFT_RS=all sift-osint someuser                  # everything this build ports
```

A module runs on Rust only if you asked for it, the bridge is installed, and
the bridge says it ports that module (`python -c "import sift_rs;
print(sift_rs.features())"`). Otherwise it runs on Python. If you name a module
that is not available, you get one warning saying so, so a typo cannot quietly
leave you on Python. `all` never warns.

The switch is read in one place, `sift_osint/_rs.py`.

## Proving a port

A module is not done on Rust unit tests alone. `tox -e rs` builds the bridge
and runs the whole hermetic Python suite with every ported module switched on.
It is not part of the default `tox` run, because that one has to pass without
Rust. The test suite ignores an exported `SIFT_RS`; to run it against Rust by
hand, pass `pytest --sift-rs=all`.
