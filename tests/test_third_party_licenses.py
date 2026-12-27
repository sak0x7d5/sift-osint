"""The licence list that ships with the desktop app leaves nothing out."""

import importlib.util
import sys
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parent.parent / "devel" / "third_party_licenses.py"


@pytest.fixture(scope="module")
def licenses():
    spec = importlib.util.spec_from_file_location("third_party_licenses", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    yield module
    del sys.modules[spec.name]


@pytest.mark.parametrize(
    ("expression", "allowed"),
    [
        ("MIT", True),
        ("MIT/Apache-2.0", True),
        ("GPL-3.0-only OR MIT", True),
        ("(Apache-2.0 OR MIT) AND BSD-3-Clause", True),
        ("GPL-3.0-only", False),
        ("MIT AND LGPL-2.1-only", False),
        ("(MIT OR Apache-2.0) AND GPL-2.0-only", False),
        ("", False),
        ("SEE LICENSE IN LICENSE.md", False),
    ],
)
def test_only_accepted_licences_pass(licenses, expression, allowed):
    assert licenses.is_allowed(expression) is allowed


def test_only_what_is_linked_into_the_app_is_listed(licenses):
    def dependency(name, *kinds):
        return {"pkg": name, "dep_kinds": [{"kind": kind} for kind in kinds]}

    metadata = {
        "resolve": {
            "root": "app",
            "nodes": [
                {
                    "id": "app",
                    "deps": [
                        dependency("used", None),
                        dependency("tested", "dev"),
                        dependency("building", "build"),
                        dependency("both", "build", None),
                    ],
                },
                {"id": "used", "deps": [dependency("deeper", None)]},
                {"id": "deeper", "deps": [dependency("used", None)]},
                {"id": "both", "deps": []},
                {"id": "tested", "deps": []},
                {"id": "building", "deps": []},
            ],
        }
    }
    assert licenses.linked(metadata) == ["app", "both", "deeper", "used"]


def test_shared_text_is_written_once_and_a_missing_one_is_said(licenses, tmp_path):
    (tmp_path / "LICENSE-MIT").write_text("shared words\r\n", encoding="utf-8")
    (tmp_path / "NOTICE").write_text("a notice", encoding="utf-8")
    (tmp_path / "readme.md").write_text("not a licence", encoding="utf-8")
    texts = licenses.licence_texts(tmp_path)
    assert texts == ("shared words", "a notice")

    library = licenses.Library
    page = licenses.render(
        [
            library("b", "2.0.0", "MIT", "https://b.example", (), texts),
            library("a", "1.0.0", "MIT", "https://a.example", (), texts[:1]),
            library("c", "3.0.0", "MIT", "https://c.example", ("Cee",), ()),
        ],
        [("Fonts", "font words")],
    )
    assert page.count("shared words") == 1
    assert "a 1.0.0, b 2.0.0" in page
    assert "Published without a licence file. Copyright its authors: Cee" in page
    assert "font words" in page
