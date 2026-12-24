"""The Phase 0 golden files must keep reproducing from the current Python.

`devel/rs_port/make_golden.py` writes them. These tests regenerate everything
into a scratch directory and compare against the committed copy, so any change
to a cache hash, a schema, the database layout, `show` output, settings
resolution, detection or path resolution shows up as a diff here. If a change
is deliberate, rerun the generator and commit the new files with it.

Hermetic: no network, no real config or database.
"""

import getpass
import hashlib
import importlib.util
import json
import os
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
GOLDEN = ROOT / "tests" / "golden"
GENERATOR = ROOT / "devel" / "rs_port" / "make_golden.py"


def _load_generator():
    spec = importlib.util.spec_from_file_location("make_golden", GENERATOR)
    module = importlib.util.module_from_spec(spec)
    sys.modules["make_golden"] = module
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope="module")
def make_golden():
    return _load_generator()


@pytest.fixture(scope="module")
def regenerated(make_golden, tmp_path_factory) -> dict[str, bytes]:
    return make_golden.generate_files(tmp_path_factory.mktemp("golden-scratch"))


def _committed_files() -> dict[str, bytes]:
    return {
        path.relative_to(GOLDEN).as_posix(): path.read_bytes()
        for path in sorted(GOLDEN.rglob("*"))
        if path.is_file()
    }


# Raw SQLite bytes embed the writing library's version number, so they are
# only compared through the logical dumps. They did reproduce byte for byte on
# the machine that wrote them.
RAW_BYTES_NOT_COMPARED = {"sample.sqlite"}

# `paths.json` records a real Windows resolution, which only a Windows host can
# reproduce. Elsewhere only the host-independent sections are compared.
HOST_DEPENDENT = {"paths.json"}


def test_same_set_of_files(regenerated):
    assert sorted(regenerated) == sorted(_committed_files())


def test_every_file_reproduces(regenerated):
    committed = _committed_files()
    different = []
    for name, data in regenerated.items():
        if name in RAW_BYTES_NOT_COMPARED:
            continue
        if name in HOST_DEPENDENT and sys.platform != "win32":
            continue
        if committed.get(name) != data:
            different.append(name)
    assert different == [], f"golden files drifted from the code: {different}"


@pytest.mark.skipif(sys.platform == "win32", reason="compared in full on win32")
def test_paths_host_independent_sections(regenerated):
    now = json.loads(regenerated["paths.json"])
    then = json.loads((GOLDEN / "paths.json").read_text(encoding="ascii"))
    for section in ("overrides", "prefer_existing", "simulated", "provenance"):
        assert now[section] == then[section]


@pytest.fixture
def sample_copy(tmp_path) -> Path:
    """A scratch copy: opening a WAL database, even read-only, can create
    -wal and -shm files beside it, and those must not land in the checkout."""
    copy = tmp_path / "sample-copy.sqlite"
    shutil.copyfile(GOLDEN / "sample.sqlite", copy)
    return copy


def _dump(path: Path, make_golden) -> tuple[bytes, bytes]:
    return make_golden.dump_schema(path), make_golden.dump_rows(path)


def test_committed_sqlite_matches_its_dumps(make_golden, sample_copy):
    schema, rows = _dump(sample_copy, make_golden)
    assert schema == (GOLDEN / "sample.schema.sql").read_bytes()
    assert rows == (GOLDEN / "sample.rows.json").read_bytes()


def test_regenerated_sqlite_matches_committed_logically(
    regenerated, make_golden, tmp_path, sample_copy
):
    copy = tmp_path / "regenerated.sqlite"
    copy.write_bytes(regenerated["sample.sqlite"])
    assert _dump(copy, make_golden) == _dump(sample_copy, make_golden)


def test_sample_database_is_what_the_project_creates(make_golden, sample_copy):
    """Opening the committed sample through `SiftDB` must change nothing."""
    import asyncio

    from sift_osint.database import SiftDB

    async def open_and_close(path: str) -> None:
        db = await SiftDB.create(path)
        await db.close()

    schema_before = make_golden.dump_schema(sample_copy)
    asyncio.run(open_and_close(str(sample_copy)))
    assert make_golden.dump_schema(sample_copy) == schema_before


def test_sample_database_covers_the_cases_it_claims(sample_copy):
    connection = sqlite3.connect(str(sample_copy))
    try:
        statuses = {row[0] for row in connection.execute("SELECT status FROM results")}
        transports = {row[0] for row in connection.execute("SELECT transport FROM results")}
        users = connection.execute("SELECT COUNT(*) FROM usernames").fetchone()[0]
        extractions = connection.execute(
            "SELECT COUNT(*) FROM results WHERE ai_extraction IS NOT NULL "
            "AND ai_extraction_contract_hash IS NOT NULL AND ai_extraction_model IS NOT NULL"
        ).fetchone()[0]
        profiles = connection.execute(
            "SELECT COUNT(*) FROM usernames WHERE profile_summary IS NOT NULL"
        ).fetchone()[0]
        calibrations = connection.execute("SELECT COUNT(*) FROM site_calibration").fetchone()[0]
        names = {row[0] for row in connection.execute("SELECT username FROM usernames")}
    finally:
        connection.close()
    from sift_osint.result import QueryStatus

    assert statuses == {str(status) for status in QueryStatus}
    assert {"browser", "api", "http", None} <= transports
    assert users == 2
    assert extractions >= 2
    assert profiles == 1
    assert calibrations >= 3
    assert any(not name.isascii() for name in names)


def test_hashes_match_the_live_functions(make_golden):
    from sift_osint.ai_engine import pass_one_contract_hash

    golden = json.loads((GOLDEN / "hashes.json").read_text(encoding="ascii"))
    assert golden["pass_one_contract"]["contract_hash"] == pass_one_contract_hash()
    contract = (GOLDEN / "pass_one" / "contract.bytes").read_bytes()
    assert hashlib.sha256(contract).hexdigest() == pass_one_contract_hash()

    cases = golden["synthesis_input_hash"]["cases"]
    assert len(cases) >= 3
    for case in cases:
        replay = {"name": case["name"], **case["inputs"]}
        assert make_golden.synthesis_hash_for(replay) == case["hash"], case["name"]
        hashed = (GOLDEN / case["hashed_bytes_file"]).read_bytes()
        assert hashlib.sha256(hashed).hexdigest() == case["hash"], case["name"]


def test_frozen_prompt_is_what_the_code_reads():
    from sift_osint.ai_engine import PASS_ONE_PROMPT_PATH

    frozen = (GOLDEN / "pass_one" / "prompt.md").read_bytes()
    assert frozen == PASS_ONE_PROMPT_PATH.read_text(encoding="utf-8").encode("utf-8")
    assert b"\r" not in frozen


def test_show_never_wrote_to_the_database(regenerated):
    commands = json.loads(regenerated["show/commands.json"])["commands"]
    assert commands[-1] == {
        "note": "database bytes unchanged by the show runs",
        "unchanged": True,
    }
    assert all(c["stderr"] == "" for c in commands if "argv" in c)


def test_golden_directory_disables_text_conversion():
    assert (GOLDEN / ".gitattributes").read_text(encoding="ascii").splitlines()[-1] == "* -text"


def test_no_golden_file_holds_machine_or_user_identity():
    # tox does not pass USERNAME through, and getpass.getuser() then raises on
    # Windows (it falls back to the POSIX-only `pwd`). The home directory still
    # names the user, so the check keeps its teeth inside the gate instead of
    # erroring there and passing only when run by hand.
    home = os.path.expanduser("~")
    candidates = [home, os.path.basename(home.rstrip("\\/"))]
    try:
        candidates.append(getpass.getuser())
    except (OSError, ImportError, KeyError):
        pass
    # "~" is what expanduser returns when it cannot resolve a home directory,
    # and a one- or two-letter needle matches ordinary text.
    needles = {c.casefold() for c in candidates if c and c != "~" and len(c) >= 3}
    # These accounts name nobody, and they are ordinary text in the site data
    # ("no Smashrunner with the username", `id="root"`), so on GitHub's runners
    # and in containers they failed the check without any leak. The full home
    # path is still searched for.
    needles -= {"root", "runner", "runneradmin"}
    if not needles:
        pytest.skip("no user identity available to search for")
    for path in GOLDEN.rglob("*"):
        if not path.is_file():
            continue
        text = path.read_bytes().decode("utf-8", errors="replace").casefold()
        for needle in needles:
            assert needle not in text, f"{path.name} contains {needle!r}"


@pytest.mark.skipif(shutil.which("git") is None, reason="git not installed")
def test_golden_files_are_not_gitignored():
    inside = subprocess.run(
        ["git", "rev-parse", "--is-inside-work-tree"],
        cwd=ROOT, capture_output=True, text=True, check=False,
    )
    if inside.returncode != 0:
        pytest.skip("not a git checkout")
    names = [p.relative_to(ROOT).as_posix() for p in GOLDEN.rglob("*") if p.is_file()]
    result = subprocess.run(
        ["git", "check-ignore", *names],
        cwd=ROOT, capture_output=True, text=True, check=False,
    )
    assert result.returncode == 1, f"ignored by git: {result.stdout}"
