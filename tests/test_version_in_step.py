"""Every part of the project carries the same version (devel/version.py)."""

import importlib.util
import shutil
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent


@pytest.fixture
def tool(monkeypatch):
    spec = importlib.util.spec_from_file_location(
        "sift_devel_version", ROOT / "devel" / "version.py"
    )
    module = importlib.util.module_from_spec(spec)
    # dataclasses looks its module up by name while the class is being made.
    monkeypatch.setitem(sys.modules, spec.name, module)
    spec.loader.exec_module(module)
    return module


@pytest.fixture
def copy_of_the_files(tool, tmp_path):
    for path in {copy.path for copy in tool.COPIES}:
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / path, tmp_path / path)
    return tmp_path


def test_every_copy_of_the_version_agrees(tool):
    assert tool.problems() == []


def test_setting_a_version_changes_every_copy_and_nothing_else(
    tool, copy_of_the_files
):
    before = {version for _, version in tool.versions(copy_of_the_files)}
    tool.write("98.76.54", copy_of_the_files)
    assert {v for _, v in tool.versions(copy_of_the_files)} == {"98.76.54"}
    tool.write(before.pop(), copy_of_the_files)
    for path in {copy.path for copy in tool.COPIES}:
        assert (copy_of_the_files / path).read_bytes() == (ROOT / path).read_bytes()


@pytest.mark.parametrize("ending", [b"\n", b"\r\n"])
def test_either_line_ending_is_read_and_kept(tool, copy_of_the_files, ending):
    for path in {copy.path for copy in tool.COPIES}:
        file = copy_of_the_files / path
        file.write_bytes(file.read_bytes().replace(b"\r\n", b"\n").replace(b"\n", ending))
    tool.write("98.76.54", copy_of_the_files)
    assert {v for _, v in tool.versions(copy_of_the_files)} == {"98.76.54"}
    package = (copy_of_the_files / "apps/desktop/package.json").read_bytes()
    assert package.count(b"\n") == package.count(ending)


def test_one_file_left_behind_is_named(tool, copy_of_the_files):
    package = copy_of_the_files / "apps/desktop/package.json"
    text = package.read_text(encoding="utf-8")
    current = next(iter(tool.versions(copy_of_the_files)))[1]
    package.write_text(text.replace(current, "98.76.54"), encoding="utf-8")
    assert any(
        "98.76.54  apps/desktop/package.json" in line
        for line in tool.problems(root=copy_of_the_files)
    )


@pytest.mark.parametrize("suffix", ["", "-rc.1", "-rc.12"])
def test_a_release_or_candidate_tag_matches(tool, suffix):
    current = next(iter(tool.versions()))[1]
    assert tool.problems(f"v{current}{suffix}") == []


@pytest.mark.parametrize(
    "tag", ["v98.76.54", "0.3.0", "v0.3", "v0.3.0-beta", "v0.3.0-rc", "release-3"]
)
def test_any_other_tag_is_refused(tool, tag):
    assert tool.problems(tag)


def test_the_changelog_covers_the_current_version(tool):
    assert tool.notes()


def test_the_notes_stop_at_the_next_version(tool, copy_of_the_files):
    current = next(iter(tool.versions()))[1]
    (copy_of_the_files / "CHANGELOG.md").write_text(
        f"# Changelog\n\n## {current} (soon)\n\n### Fixed\n\n- This.\n\n"
        "## 0.0.1\n\n- Not this.\n",
        encoding="utf-8",
    )
    assert tool.notes(copy_of_the_files) == "### Fixed\n\n- This."
