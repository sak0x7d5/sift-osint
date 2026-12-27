"""The Rust database (`crates/sift-store`) against the Python one.

The rest of the suite proves the Rust-backed `SiftDB` passes the Python tests
(`--sift-rs=all`). This file proves the two produce the SAME DATABASE: one
sequence of writes through each yields identical rows, a file written by
either reads back identically through the other, and `sift-osint show --json`
over the golden sample is byte-identical with the database on Rust.
"""

from __future__ import annotations

import contextlib
import json
import os
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

sift_rs = pytest.importorskip("sift_rs")

from sift_osint import _rs
from sift_osint._rs_database import RustConnection
from sift_osint.ai_config import ai_config_path
from sift_osint.database import SCHEMA_VERSION, SiftDB, default_database_path
from sift_osint.result import QueryStatus

pytestmark = pytest.mark.skipif(
    "database" not in sift_rs.features(),
    reason="this sift_rs build does not port the database",
)

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "tests" / "golden"
CLAIMED = str(QueryStatus.CLAIMED)
# Columns SQLite fills from its own clock; compared as "set or not".
CLOCK_COLUMNS = {"scanned_at", "last_scanned_at", "profile_summary_updated_at"}


def _use(monkeypatch: pytest.MonkeyPatch, backend: str) -> None:
    if backend == "rust":
        monkeypatch.setenv("SIFT_RS", "database")
    else:
        monkeypatch.delenv("SIFT_RS", raising=False)
    monkeypatch.delenv("SHERLOCK_RS", raising=False)
    _rs.reset_cache()


async def _open(monkeypatch: pytest.MonkeyPatch, backend: str, path: Path) -> SiftDB:
    _use(monkeypatch, backend)
    db = await SiftDB.create(str(path))
    assert isinstance(db.db, RustConnection) is (backend == "rust")
    return db


def _dump(path: Path) -> dict[str, Any]:
    connection = sqlite3.connect(f"file:{path.as_posix()}?mode=ro", uri=True)
    connection.row_factory = sqlite3.Row
    try:
        schema = connection.execute(
            "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name"
        ).fetchall()
        payload: dict[str, Any] = {"schema": [tuple(row) for row in schema]}
        for table in ("usernames", "results", "site_calibration"):
            order = "site_name" if table == "site_calibration" else "id"
            payload[table] = [
                {
                    key: (value is not None) if key in CLOCK_COLUMNS else value
                    for key, value in dict(row).items()
                }
                for row in connection.execute(f"SELECT * FROM {table} ORDER BY {order}")
            ]
        payload["journal_mode"] = connection.execute("PRAGMA journal_mode").fetchone()[0]
    finally:
        connection.close()
    return payload


async def _write_sequence(db: SiftDB) -> list[Any]:
    """Every write path, including the ones that clear or prune. Returns what
    each call returned, so return values are compared too."""
    out: list[Any] = []
    rows = [
        ("blue", "GitHub", "Claimed", "<html>profile</html>", "browser", 200, 0.42),
        ("blue", "Threads", "Claimed", "threads page", "http", 200, 1.5),
        ("blue", "threads", "Available", "nope", "http", 404, None),
        ("blue", "Ask.fm", "Unknown", None, None, None, None),
        ("zoë_李雷", "Keybase", "Claimed", "ключ", "api", 200, 2.0),
        ("green", "GitHub", "Claimed", "   ", "browser", 200, 0.1),
    ]
    for username, site, status, text, transport, code, elapsed in rows:
        out.append(
            await db.save_result(
                username=username,
                site_name=site,
                site_url=f"https://example.invalid/{site}/{username}",
                status=status,
                status_code=code,
                query_time_ms=elapsed,
                error_context="Timeout Error" if elapsed is None else None,
                response_text=text,
                confidence="Confirmed" if status == "Claimed" else None,
                transport=transport,
            )
        )
    github = out[0]
    out.append(
        await db.update_result_ai_extraction(
            github, '{"full_name": ["Blue"]}', contract_hash="h1", model_key="m1",
            reasoning="include Blue as full_name",
        )
    )
    out.append(
        await db.update_result_ai_extraction(
            out[1], "{}", contract_hash="h1", model_key="m2", reasoning=""
        )
    )
    out.append(await db.update_username_profile_summary("blue", '{"p": 1}', input_hash="ph"))
    # Same content, unforced: extraction kept. Then a stale contract: cleared.
    out.append(
        await db.save_result(
            username="blue", site_name="GitHub", status="Claimed",
            response_text="<html>profile</html>", transport="browser",
        )
    )
    job = await db.get_ai_extraction_job(out[1], contract_hash="h2")
    out.append(None if job is None else (job.site_id, job.username, job.response_text))
    # Forced re-extraction on another site, and an inline extraction.
    out.append(
        await db.save_result(
            username="zoë_李雷", site_name="Keybase", status="Claimed",
            response_text="ключ", force_ai_extraction=True,
            ai_extraction='{"x": ["y"]}', ai_extraction_contract_hash="h1",
        )
    )
    out.append(await db.invalidate_username_profile_summary("zoë_李雷"))
    out.append(
        await db.save_calibration(
            site_name="GitHub", tier="http", manifest_fingerprint="f1",
            calibrated_at="2026-11-14T00:00:00+00:00", reason="proved",
        )
    )
    out.append(
        await db.save_calibration(
            site_name="Keybase", tier="browser", manifest_fingerprint="f2",
            calibrated_at="2026-11-14T00:00:01+00:00", detail="d", known_user="u",
        )
    )
    out.append(await db.delete_calibration("Keybase"))
    out.append(await db.delete_calibration("missing"))
    out.append(await db.delete_retired_sites("blue", set()))
    out.append(await db.delete_retired_sites("blue", {"GitHub", "Threads", "Ask.fm"}))
    out.append(await db.delete_username("green"))
    out.append(await db.delete_username("nobody"))
    out.append(await db.get_or_create_username_id("empty-record"))
    try:
        await db.update_result_ai_extraction(9999, "{}", contract_hash="h", model_key="m")
    except RuntimeError as error:
        out.append(str(error))
    return out


async def _read_everything(db: SiftDB, usernames: list[str]) -> dict[str, Any]:
    out: dict[str, Any] = {
        # Sorted: the listing is ordered by MAX(scanned_at), a wall-clock
        # value (excluded below, see CLOCK_COLUMNS). Two writes either side of
        # a second boundary reorder it, which flaked this comparison once.
        "listing": sorted(
            (item.username, item.total_sites, item.claimed_sites, item.last_scanned_at is not None, item.has_profile)
            for item in await db.list_usernames()
        ),
        "calibrations": await db.get_calibrations(),
        "latencies": await db.get_site_latencies(60),
    }
    for username in usernames:
        overview = await db.get_username_overview(username)
        saved = await db.get_saved_results(username)
        out[username] = {
            "overview": None if overview is None else (overview.total_sites, overview.claimed_sites),
            "saved": {
                site: {k: v for k, v in row.items() if k not in CLOCK_COLUMNS}
                for site, row in saved.items()
            },
            "saved_keys": [list(row) for row in saved.values()],
            "pending": await db.get_pending_ai_extraction_ids(username, contract_hash="h1"),
            "evidence": [
                (r.site_id, r.site_name, r.site_url, r.ai_extraction, r.ai_extraction_contract_hash)
                for r in await db.get_ai_profile_evidence(username)
            ],
            "extractions": [
                (r.site_id, r.site_name, r.ai_extraction, r.ai_extraction_model, r.ai_extraction_reasoning, r.fact_count)
                for r in await db.get_site_extractions(username)
            ],
            "models": await db.get_extraction_model_counts(username),
            "cache": None if (c := await db.get_profile_summary_cache(username)) is None
            else (c.profile_summary, c.input_hash),
        }
    out["by_id"] = [await db.get_username_by_id(i) for i in range(1, 6)]
    return out


USERS = ["blue", "zoë_李雷", "green", "nobody", "empty-record"]


async def test_the_same_writes_give_the_same_database(tmp_path, monkeypatch):
    dumps, returns, reads = {}, {}, {}
    for backend in ("python", "rust"):
        path = tmp_path / f"{backend}.db"
        db = await _open(monkeypatch, backend, path)
        try:
            returns[backend] = await _write_sequence(db)
            reads[backend] = await _read_everything(db, USERS)
        finally:
            await db.close()
        dumps[backend] = _dump(path)

    assert returns["rust"] == returns["python"]
    assert reads["rust"] == reads["python"]
    assert dumps["rust"] == dumps["python"]
    assert dumps["rust"]["journal_mode"] == "wal"


@pytest.mark.parametrize(("writer", "reader"), [("python", "rust"), ("rust", "python")])
async def test_a_file_written_by_one_side_reads_the_same_on_the_other(
    tmp_path, monkeypatch, writer, reader
):
    path = tmp_path / "shared.db"
    db = await _open(monkeypatch, writer, path)
    try:
        await _write_sequence(db)
        expected = await _read_everything(db, USERS)
    finally:
        await db.close()
    before = _dump(path)

    db = await _open(monkeypatch, reader, path)
    try:
        assert await _read_everything(db, USERS) == expected
        # And it stays writable from the other side.
        await db.save_result(username="blue", site_name="Later", status=CLAIMED, response_text="x")
    finally:
        await db.close()
    after = _dump(path)
    assert after["schema"] == before["schema"]
    assert len(after["results"]) == len(before["results"]) + 1


@pytest.mark.parametrize("opener", ["python", "rust"])
async def test_an_old_database_missing_newer_columns_opens_on_both(tmp_path, monkeypatch, opener):
    path = tmp_path / "old.db"
    connection = sqlite3.connect(path)
    connection.executescript(
        """
        CREATE TABLE usernames (id INTEGER PRIMARY KEY, username TEXT UNIQUE NOT NULL,
            profile_summary TEXT, last_scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP);
        CREATE TABLE results (id INTEGER PRIMARY KEY, username_id INTEGER NOT NULL,
            site_name TEXT NOT NULL, site_url TEXT, status TEXT NOT NULL, status_code INTEGER,
            query_time_ms REAL, error_context TEXT, response_text TEXT, ai_extraction TEXT,
            scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(username_id, site_name));
        INSERT INTO usernames (id, username) VALUES (1, 'old');
        INSERT INTO results (username_id, site_name, status, response_text, ai_extraction)
            VALUES (1, 'GitHub', 'Claimed', 'page', '{"a": ["b"]}');
        """
    )
    connection.commit()
    connection.close()

    schemas = {}
    for side in (opener, "rust" if opener == "python" else "python"):
        copy = tmp_path / f"{side}-{opener}.db"
        shutil.copyfile(path, copy)
        db = await _open(monkeypatch, side, copy)
        try:
            extraction = await db.get_site_extractions("old")
            assert extraction[0].ai_extraction == '{"a": ["b"]}'
            assert extraction[0].ai_extraction_model is None
            await db.save_result(username="old", site_name="GitHub", status=CLAIMED, response_text="page")
        finally:
            await db.close()
        schemas[side] = _dump(copy)["schema"]
    assert schemas["rust"] == schemas["python"]


def _show_env(tmp_path: Path, database: Path, rust: bool) -> dict[str, str]:
    env = {
        "SIFT_DB": str(database),
        "SIFT_CONFIG": str(tmp_path / "show-config.toml"),
        "SIFT_CACHE": str(tmp_path / "show-update-check.json"),
        "COLUMNS": "100",
        "LINES": "50",
        "PYTHONPATH": str(ROOT),
        "PYTHONDONTWRITEBYTECODE": "1",
    }
    if rust:
        env["SIFT_RS"] = "database"
    for name in ("SYSTEMROOT", "SystemRoot", "PATH", "TEMP", "TMP"):
        if name in os.environ:
            env[name] = os.environ[name]
    return env


def test_show_json_over_the_golden_sample_is_byte_identical_on_rust(tmp_path):
    commands = json.loads((GOLDEN / "show" / "commands.json").read_text(encoding="utf-8"))
    json_commands = [c for c in commands["commands"] if c.get("argv", [None, None, None])[-1:] == ["--json"]]
    assert len(json_commands) == 3

    database = tmp_path / "show-copy.sqlite"
    shutil.copyfile(GOLDEN / "sample.sqlite", database)
    # The sample predates the format number, which the first open adds. Added
    # here instead, so that what follows can show that reading writes nothing.
    with contextlib.closing(sqlite3.connect(database)) as db:
        db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")
    before = database.read_bytes()
    for command in json_commands:
        completed = subprocess.run(
            [sys.executable, "-m", "sift_osint", *command["argv"]],
            capture_output=True,
            env=_show_env(tmp_path, database, rust=True),
            cwd=str(tmp_path),
            check=False,
            timeout=120,
        )
        stdout = completed.stdout.decode("utf-8").replace("\r\n", "\n")
        expected = (GOLDEN / command["stdout_file"]).read_bytes().decode("utf-8")
        assert completed.returncode == command["exit_code"], completed.stderr
        # Empty, as recorded: a "running the Python version instead" warning
        # from the switch would land here.
        assert completed.stderr.decode("utf-8", errors="replace") == command["stderr"]
        assert stdout == expected, command["argv"]
    # `show` is read-only, on Rust too.
    assert database.read_bytes() == before


@pytest.mark.parametrize(
    "environ",
    [
        {},
        {"SIFT_DB": "~/x/results.db", "SIFT_CONFIG": "~/x/config.toml"},
        {"SHERLOCK_DB": "C:/data//old.db", "SIFT_DB": ""},
        {"SIFT_CONFIG": "rel/dir/file.toml"},
    ],
)
def test_rust_resolves_the_same_paths_as_python(environ):
    database, config = sift_rs.store_default_paths(environ)
    assert database == str(default_database_path(environ))
    assert config == str(ai_config_path(environ))


# --------------------------------------------------------------------------
# Review follow-ups: named parameters, undecodable text, panics.
# --------------------------------------------------------------------------


class _NotADict:
    """A Mapping that is not a dict: sqlite3 indexes it like a sequence."""

    def __getitem__(self, key):
        return {"a": 9}[key]

    def __len__(self) -> int:
        return 1

    def keys(self):
        return ["a"]


BINDING_CASES = [
    ("SELECT :a, :b", {"b": 2, "a": 1}),
    ("SELECT @a, $b", {"a": 1, "b": 2}),
    ("SELECT :a, :b", {"a": 1}),
    ("SELECT ?", {"a": 1}),
    ("SELECT ?, ?", (1, 2)),
    ("SELECT ?", (1, 2)),
    ("SELECT ?", None),
    ("SELECT :a", 5),
    ("SELECT :a", _NotADict()),
    ("SELECT ?", [object()]),
]


async def _bind_outcomes(db: SiftDB) -> list[Any]:
    outcomes = []
    for sql, parameters in BINDING_CASES:
        try:
            async with db.db.execute(sql, parameters) as cursor:
                outcomes.append(("ok", [tuple(row) for row in await cursor.fetchall()]))
        except Exception as error:
            outcomes.append((type(error).__name__, str(error)))
    return outcomes


async def test_named_and_positional_parameters_bind_as_sqlite3_does(tmp_path, monkeypatch):
    outcomes = {}
    for backend in ("python", "rust"):
        db = await _open(monkeypatch, backend, tmp_path / f"{backend}.db")
        try:
            outcomes[backend] = await _bind_outcomes(db)
        finally:
            await db.close()
    assert outcomes["rust"] == outcomes["python"]
    # The case that used to bind the dict's KEYS.
    assert outcomes["rust"][0] == ("ok", [(1, 2)])


async def _decode_outcomes(db: SiftDB) -> list[Any]:
    site_id = await db.save_result(
        username="blue", site_name="GitHub", status=CLAIMED, response_text="page"
    )
    # Bytes that are not UTF-8, stored as TEXT the only way they get there:
    # something other than this app wrote them.
    await db.db.execute(
        "UPDATE results SET site_url = CAST(X'68FF74' AS TEXT) WHERE id = ?", (site_id,)
    )
    await db.db.commit()
    outcomes = []
    for name, call in (
        ("saved", lambda: db.get_saved_results("blue")),
        ("extractions", lambda: db.get_site_extractions("blue")),
        ("job", lambda: db.get_ai_extraction_job(site_id, contract_hash="h")),
    ):
        try:
            await call()
            outcomes.append((name, "no error"))
        except Exception as error:
            outcomes.append((name, type(error), str(error), hasattr(error, "sqlite_errorcode")))
    return outcomes


async def test_undecodable_text_raises_what_python_raises(tmp_path, monkeypatch):
    outcomes = {}
    for backend in ("python", "rust"):
        db = await _open(monkeypatch, backend, tmp_path / f"{backend}.db")
        try:
            outcomes[backend] = await _decode_outcomes(db)
        finally:
            await db.close()
    assert outcomes["rust"] == outcomes["python"]
    assert all(outcome[1] is sqlite3.OperationalError for outcome in outcomes["rust"])


def test_a_rust_panic_is_an_ordinary_exception_and_the_connection_survives(tmp_path):
    """`_debug_panic` exists only in debug builds of the bridge."""
    store = sift_rs.Store(str(tmp_path / "panic.db"))
    if not hasattr(store, "_debug_panic"):
        pytest.skip("release build of sift_rs: the test-only panic hook is compiled out")

    with pytest.raises(RuntimeError, match="deliberate test panic") as raised:
        store._debug_panic()
    # An Exception, so `except Exception` failure isolation catches it --
    # pyo3's PanicException derives from BaseException and would not be.
    assert isinstance(raised.value, Exception)

    # The panic happened while holding the connection lock; it still works.
    assert store.execute("SELECT 1", None)[1] == [(1,)]
    store.close()
    store.close()
