"""Results survive an upgrade, and an older build never opens a newer file.

`tests/golden/sample.sqlite` is a database from before the format had a number.
When a version is released, save a small database it wrote (invented usernames
only) as `tests/golden/released/<version>.sqlite`. Every file there is opened by
every later build, here and in crates/sift-store/tests/format.rs.
"""

import re
import shutil
import sqlite3
from contextlib import closing
from pathlib import Path

import pytest

from sift_osint import sherlock
from sift_osint.database import SCHEMA_VERSION, NewerDatabaseError, SiftDB

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "tests" / "golden"
OLDER = [GOLDEN / "sample.sqlite", *sorted(GOLDEN.glob("released/*.sqlite"))]


def _contents(path: Path) -> dict[str, list[dict]]:
    with closing(sqlite3.connect(path)) as db:
        db.row_factory = sqlite3.Row
        tables = [
            row["name"]
            for row in db.execute(
                "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name"
            )
        ]
        return {
            table: [dict(row) for row in db.execute(f"SELECT * FROM {table}")]
            for table in tables
        }


def _version(path: Path) -> int:
    with closing(sqlite3.connect(path)) as db:
        return db.execute("PRAGMA user_version").fetchone()[0]


def _set_version(path: Path, version: int) -> None:
    with closing(sqlite3.connect(path)) as db:
        db.execute(f"PRAGMA user_version = {version}")


@pytest.mark.parametrize("older", OLDER, ids=lambda path: path.stem)
async def test_opening_an_older_database_keeps_every_row(older, tmp_path):
    path = tmp_path / "sift-osint.db"
    shutil.copyfile(older, path)
    before = _contents(path)
    assert before["results"], "an empty database would prove nothing"

    db = await SiftDB.create(str(path))
    await db.close()

    after = _contents(path)
    for table, rows in before.items():
        assert len(after[table]) == len(rows)
        for old, new in zip(rows, after[table], strict=True):
            # New columns may appear; nothing that was there may change.
            assert {name: new[name] for name in old} == old
    assert _version(path) == SCHEMA_VERSION


async def test_text_deleted_by_an_older_build_leaves_the_file(tmp_path):
    """Those builds marked deleted rows as free space and left their text."""
    path = tmp_path / "sift-osint.db"
    shutil.copyfile(GOLDEN / "sample.sqlite", path)
    deleted = "deleted-by-an-older-build"
    with closing(sqlite3.connect(path)) as db:
        db.execute("PRAGMA secure_delete = OFF")
        db.execute("INSERT INTO usernames (username) VALUES (?)", (deleted,))
        db.execute("DELETE FROM usernames WHERE username = ?", (deleted,))
        db.commit()
    assert deleted.encode() in path.read_bytes(), "this would prove nothing"

    db = await SiftDB.create(str(path))
    await db.close()

    assert deleted.encode() not in path.read_bytes()
    assert _version(path) == SCHEMA_VERSION


async def test_a_new_database_carries_the_version(tmp_path):
    path = tmp_path / "new.db"
    db = await SiftDB.create(str(path))
    await db.close()
    assert _version(path) == SCHEMA_VERSION


async def test_a_newer_database_is_refused_and_left_alone(tmp_path):
    path = tmp_path / "newer.db"
    shutil.copyfile(GOLDEN / "sample.sqlite", path)
    _set_version(path, SCHEMA_VERSION + 1)
    before = _contents(path)

    with pytest.raises(NewerDatabaseError, match="Update sift-osint"):
        await SiftDB.create(str(path))

    assert _contents(path) == before
    assert _version(path) == SCHEMA_VERSION + 1


def test_the_command_line_says_what_to_do(monkeypatch, tmp_path, capsys):
    path = tmp_path / "newer.db"
    shutil.copyfile(GOLDEN / "sample.sqlite", path)
    _set_version(path, SCHEMA_VERSION + 1)
    monkeypatch.setenv("SIFT_DB", str(path))
    monkeypatch.setattr("sys.argv", ["sift-osint", "show", "golden_user"])

    with pytest.raises(SystemExit) as stopped:
        sherlock.cli()

    assert stopped.value.code == 1
    message = capsys.readouterr().err
    assert "written by a newer version" in message
    assert "Traceback" not in message


def test_python_and_rust_agree_on_the_version():
    source = (ROOT / "crates/sift-store/src/db.rs").read_text(encoding="utf-8")
    match = re.search(r"pub const SCHEMA_VERSION: i64 = (\d+);", source)
    assert match is not None
    assert int(match[1]) == SCHEMA_VERSION
