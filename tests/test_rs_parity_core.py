"""Python and the Rust port of sift-core, side by side, on the same inputs.

The existing tests prove the Rust port passes what the Python one passes. These
prove the two agree everywhere else that matters: the whole bundled manifest,
every site rule against every kind of response, the golden detection cases,
the value shapes only Python models (which Rust must hand back, not guess at),
and the legacy `regexCheck` patterns against Python's own `re`.

Skipped without the `sift_rs` extension, so the default gate still passes on a
machine with no Rust toolchain.
"""

from __future__ import annotations

import collections
import json
import random
import re
import sys
import unicodedata
from pathlib import Path

import pytest

sift_rs = pytest.importorskip("sift_rs")

from sift_osint import _rs, detection, wmn_adapter
from sift_osint.sites import WMN_MANIFEST_PATH

ROOT = Path(__file__).resolve().parents[1]
GOLDEN = ROOT / "tests" / "golden"


@pytest.fixture(scope="module")
def wmn_raw() -> dict:
    with open(WMN_MANIFEST_PATH, encoding="utf-8") as file:
        return json.load(file)


@pytest.fixture(scope="module")
def python_adapted(wmn_raw):
    return wmn_adapter._adapt_wmn_manifest_python(wmn_raw)


@pytest.fixture
def rust_on(monkeypatch):
    monkeypatch.setenv("SIFT_RS", "detection,wmn_adapter")
    _rs.reset_cache()
    yield
    _rs.reset_cache()


def _python_verdict(rule, status, body):
    verdict = detection._evaluate_python(rule, status, body)
    return verdict.exists, verdict.confidence, verdict.reason


def _rust_verdict(rule, status, body):
    outcome = sift_rs.detection_evaluate(rule, status, body)
    assert outcome is not None, (rule, status, body)
    exists, index, reason = outcome
    return exists, detection._CONFIDENCE_BY_INDEX[index], reason


def _key_order(value):
    """Every dict's key order, recursively, so ordering differences fail."""
    if isinstance(value, dict):
        return [(key, _key_order(item)) for key, item in value.items()]
    if isinstance(value, list):
        return [_key_order(item) for item in value]
    return type(value).__name__


class TestManifest:
    def test_whole_bundled_manifest_adapts_identically(self, wmn_raw, python_adapted):
        calls = []

        def fallback(entry):
            calls.append(entry.get("name"))
            return wmn_adapter._adapt_wmn_site_python(entry)

        adapted = sift_rs.wmn_adapt_manifest(wmn_raw, fallback)
        assert adapted is not None
        rust_sites, rust_rejected = adapted
        python_sites, python_rejected = python_adapted

        assert calls == [], "bundled entries should never need the Python fallback"
        assert list(rust_sites) == list(python_sites)
        for name, record in python_sites.items():
            assert rust_sites[name] == record, name
            assert _key_order(rust_sites[name]) == _key_order(record), name
        assert rust_rejected == [(r.name, r.reason) for r in python_rejected]

    def test_public_function_matches_with_the_switch_on(self, rust_on, wmn_raw, python_adapted):
        sites, rejected = wmn_adapter.adapt_wmn_manifest(wmn_raw)
        assert sites == python_adapted[0]
        assert [(r.name, r.reason) for r in rejected] == [
            (r.name, r.reason) for r in python_adapted[1]
        ]
        assert all(isinstance(r, wmn_adapter.WmnRejection) for r in rejected)

    def test_golden_adapted_manifest(self, wmn_raw):
        expected = json.loads((GOLDEN / "manifest.adapted.json").read_text(encoding="utf-8"))
        sites, _ = sift_rs.wmn_adapt_manifest(wmn_raw, wmn_adapter._adapt_wmn_site_python)
        assert json.loads(json.dumps(sites)) == expected


BASE_ENTRY = {
    "name": "ExampleSite",
    "uri_check": "https://example.com/user/{account}",
    "e_code": 200,
    "e_string": "profile-header",
    "m_string": "not found",
    "m_code": 404,
    "known": ["alice", "bob"],
    "cat": "social",
}


class _DictSubclass(dict):
    pass


def _variant(**changes):
    entry = dict(BASE_ENTRY)
    for key, value in changes.items():
        if value is _DELETE:
            entry.pop(key, None)
        else:
            entry[key] = value
    return entry


_DELETE = object()

ODD_ENTRIES = [
    _variant(),
    _variant(e_code=True),
    _variant(m_code=False),
    _variant(e_code=200.0),
    _variant(e_code="200"),
    _variant(e_code=None),
    _variant(e_code=2**70),
    _variant(known="alice"),
    _variant(known=[]),
    _variant(known=0),
    _variant(known=[1, 2]),
    _variant(known=("alice",)),
    _variant(e_string=None, m_code=200),
    _variant(e_string=None),
    _variant(m_string=5),
    _variant(cat=["x"]),
    _variant(cat=wmn_adapter.NSFW_CATEGORY),
    _variant(uri_check=["{account}"]),
    _variant(uri_check=5),
    _variant(uri_check="https://example.com/static"),
    _variant(uri_check="https://[::1/{account}"),
    _variant(uri_check="https://[1.2.3.4]/{account}"),
    _variant(uri_check="https://ex℀ample.com/{account}"),
    _variant(uri_check="  HTTPS://Example.COM:8080/{account}"),
    _variant(uri_check="example.com/{account}"),
    _variant(uri_check="https://ex\tample.com/{account}"),
    _variant(uri_pretty="https://pretty.example/@{account}"),
    _variant(uri_pretty=""),
    _variant(uri_pretty=7),
    _variant(post_body='{"u":"{account}"}', headers={"A": "b"}),
    _variant(post_body='{"u":"{account}"}'),
    _variant(post_body='{"u":"fixed"}', headers={"A": "b"}),
    _variant(post_body=["{account}"], headers={"A": "b"}),
    _variant(post_body="", headers={}),
    _variant(post_body='{"u":"{account}"}', headers={"A": 1}),
    _variant(post_body='{"u":"{account}"}', headers=[["A", "b"]]),
    _variant(strip_bad_char=".-"),
    _variant(strip_bad_char=""),
    _variant(strip_bad_char=["."]),
    _variant(protection=["cloudflare"]),
    _variant(protection="cloudflare"),
    _variant(protection=[]),
    _variant(valid=False),
    _variant(valid=0),
    _variant(valid=True),
    _variant(name=_DELETE),
    _variant(name=""),
    _variant(name=None),
    _variant(cat=_DELETE, e_code=_DELETE),
    _variant(extra={"nested": [1.5, None, True]}),
    _variant(e_string="bad\ud800surrogate"),
    _DictSubclass(BASE_ENTRY),
]


def _adapt_site_outcome(function, entry):
    try:
        return "ok", function(entry)
    except Exception as error:  # the type and text are what is compared
        return type(error).__name__, str(error)


class TestAdapterEdgeShapes:
    @pytest.mark.parametrize("index", range(len(ODD_ENTRIES)))
    def test_adapt_site_agrees(self, rust_on, index):
        entry = ODD_ENTRIES[index]
        expected = _adapt_site_outcome(wmn_adapter._adapt_wmn_site_python, entry)
        actual = _adapt_site_outcome(wmn_adapter.adapt_wmn_site, entry)
        assert actual == expected
        if expected[0] == "ok":
            assert _key_order(actual[1]) == _key_order(expected[1])

    def test_manifest_of_odd_entries_agrees(self, rust_on):
        raw = {
            "sites": [
                *ODD_ENTRIES,
                "not-an-object",
                5,
                None,
                dict(BASE_ENTRY),  # duplicate name
                _variant(name="Other"),
            ]
        }
        # Subclass entries send the whole manifest back to Python; test both.
        for sites in (raw["sites"], [e for e in raw["sites"] if type(e) is not _DictSubclass]):
            manifest = {"sites": sites}
            expected = wmn_adapter._adapt_wmn_manifest_python(manifest)
            actual = wmn_adapter.adapt_wmn_manifest(manifest)
            assert actual[0] == expected[0]
            assert list(actual[0]) == list(expected[0])
            assert [(r.name, r.reason) for r in actual[1]] == [
                (r.name, r.reason) for r in expected[1]
            ]

    def test_non_string_name_falls_back_whole(self, rust_on):
        manifest = {"sites": [_variant(name=5)]}
        assert sift_rs.wmn_adapt_manifest(manifest, wmn_adapter._adapt_wmn_site_python) is None
        expected = wmn_adapter._adapt_wmn_manifest_python(manifest)
        assert wmn_adapter.adapt_wmn_manifest(manifest)[0] == expected[0]

    @pytest.mark.parametrize("raw", [{"license": []}, {"sites": "nope"}, {"sites": None}])
    def test_manifest_without_sites_array_raises_the_same(self, rust_on, raw):
        with pytest.raises(ValueError, match="no 'sites' array"):
            wmn_adapter.adapt_wmn_manifest(raw)

    def test_base_exceptions_from_the_fallback_propagate(self):
        def interrupt(entry):
            raise KeyboardInterrupt

        with pytest.raises(KeyboardInterrupt):
            sift_rs.wmn_adapt_manifest({"sites": [_variant(e_code=True)]}, interrupt)

    def test_unexpected_fallback_errors_are_rejections(self):
        def broken(entry):
            raise RuntimeError("boom")

        sites, rejected = sift_rs.wmn_adapt_manifest({"sites": [_variant(e_code=True)]}, broken)
        assert sites == {}
        assert rejected == [("ExampleSite", "unexpected adapter failure: boom")]


def _bodies(rule):
    hit = (rule.get("exists") or {}).get("string") or ""
    miss = (rule.get("missing") or {}).get("string") or ""
    filler = "<html><body>" + "lorem ipsum " * 200
    return [
        None,
        "",
        "unrelated page",
        hit,
        miss,
        f"{filler}{hit}{filler}",
        f"{filler}{miss}",
        f"{hit} and {miss}",
        f"é中 {hit} \U0001f600",
    ]


def _statuses(rule):
    codes = {(rule.get(side) or {}).get("code") for side in ("exists", "missing")}
    return sorted(
        {None, 0, 200, 204, 301, 302, 400, 401, 403, 404, 410, 429, 500, 503} | codes,
        key=lambda code: -1 if code is None else code,
    )


class TestDetection:
    def test_every_site_rule_against_every_response_kind(self, python_adapted):
        reasons = collections.Counter()
        checked = 0
        for name, record in python_adapted[0].items():
            rule = record["detection"]
            for status in _statuses(rule):
                for body in _bodies(rule):
                    expected = _python_verdict(rule, status, body)
                    assert _rust_verdict(rule, status, body) == expected, (name, status, body)
                    reasons[re.sub(r"\d+|None", "N", expected[2])] += 1
                    checked += 1
        assert checked > 90_000
        # Every one of the 15 reason templates in evaluate() was reached.
        assert len(reasons) == 15, sorted(reasons)

    def test_golden_cases(self):
        cases = json.loads((GOLDEN / "detection" / "cases.json").read_text(encoding="utf-8"))
        for case in cases["cases"]:
            exists, confidence, reason = _rust_verdict(case["rule"], case["status"], case["body"])
            assert (exists, confidence.value, reason) == (
                case["verdict"]["exists"],
                case["verdict"]["confidence"],
                case["verdict"]["reason"],
            ), case

    @pytest.mark.parametrize(
        ("rule", "status", "body"),
        [
            ({}, None, None),
            ({"exists": None, "missing": {}}, 200, "x"),
            ({"exists": {"code": 200}}, 200, "body"),
            ({"exists": {"code": 200, "string": None}}, 200, ""),
            ({"exists": {"code": "200", "string": "x"}}, 200, "x"),
            ({"exists": {"code": True, "string": "x"}}, 1, "x"),
            ({"exists": {"code": 200, "string": "x"}}, True, "x"),
            ({"exists": {"code": 200, "string": "x"}}, 200.0, "x"),
            ({"exists": {"code": 2**70, "string": "x"}}, 2**70, "x"),
            ({"exists": {"code": 200, "string": "x"}}, 200, "bad\ud800x"),
            ({"exists": [], "missing": {"code": 404}}, 404, None),
            ({"exists": {"code": 200, "string": 5}}, 200, "5"),
            (_DictSubclass(exists={"code": 200, "string": "x"}), 200, "x"),
        ],
    )
    def test_odd_shapes_agree_through_the_public_function(self, rust_on, rule, status, body):
        def outcome(function):
            try:
                verdict = function(rule, status, body)
                return verdict.exists, verdict.confidence, verdict.reason
            except Exception as error:
                return type(error).__name__, str(error)

        assert outcome(detection.evaluate) == outcome(detection._evaluate_python)

    def test_public_function_returns_python_types(self, rust_on):
        verdict = detection.evaluate(
            {"exists": {"code": 200, "string": "x"}, "missing": {"code": 404, "string": ""}},
            200,
            "x",
        )
        assert isinstance(verdict, detection.Verdict)
        assert verdict.confidence is detection.QueryConfidence.CONFIRMED


def _regex_inputs(seed: int) -> list[str]:
    alphabet = list("abcXYZ019_-.@ +/:\n") + ["é", "ß", "²", "٣", "́", "中", "\U0001f600"]
    rng = random.Random(seed)
    inputs = ["", "\n", "a\n", "a\n\n", "-a", "a-", "a--b", ".a", "a.", " a", "a ", "a b"]
    inputs += ["".join(rng.choice(alphabet) for _ in range(rng.randint(1, 45))) for _ in range(400)]
    return inputs


def _legacy_patterns() -> list[str]:
    data = json.loads((GOLDEN / "regexes.json").read_text(encoding="utf-8"))
    return [entry["pattern"] for entry in data["patterns"]]


class TestRegexCheck:
    @pytest.mark.parametrize("pattern", _legacy_patterns())
    def test_every_legacy_pattern_matches_like_python(self, pattern):
        inputs = _regex_inputs(hash(pattern) & 0xFFFF)
        for site_data in json.loads((GOLDEN / "regexes.json").read_text(encoding="utf-8"))[
            "patterns"
        ]:
            if site_data["pattern"] == pattern:
                inputs += [site["username_claimed"] for site in site_data["sites"]]
        rust = sift_rs.pyregex_search_many(pattern, inputs)
        assert rust is not None, f"{pattern} is not translated"
        python = [re.search(pattern, text) is not None for text in inputs]
        mismatches = [text for text, a, b in zip(inputs, rust, python) if a != b]
        assert not mismatches, mismatches[:5]

    @pytest.mark.parametrize("pattern", [r"^\w$", r"^\d$", r"^[\w@-]+?$", r"^.$"])
    def test_classes_agree_on_every_code_point(self, pattern):
        chars = [chr(cp) for cp in range(sys.maxunicode + 1) if not 0xD800 <= cp <= 0xDFFF]
        rust = sift_rs.pyregex_search_many(pattern, chars)
        python = [re.search(pattern, c) is not None for c in chars]
        differing = [c for c, a, b in zip(chars, rust, python) if a != b]
        # The only allowed difference: code points Python's Unicode database
        # (15.1 for 3.13) does not assign yet, which the regex crate's newer
        # tables do.
        assert all(unicodedata.category(c) == "Cn" for c in differing), [
            hex(ord(c)) for c in differing[:10]
        ]

    @pytest.mark.parametrize(
        "pattern", [r"(?=a)", r"\bx", r"a$b", r"a++", r"(?i)a", r"\s", r"(a)\1"]
    )
    def test_untranslatable_patterns_say_so(self, pattern):
        assert sift_rs.pyregex_search_many(pattern, ["a"]) is None

    @pytest.mark.parametrize("pattern", [r"a**", r"[z-a]", r"[a", "\\"])
    def test_invalid_patterns_raise_like_python(self, pattern):
        with pytest.raises(re.error):
            re.compile(pattern)
        with pytest.raises(ValueError):
            sift_rs.pyregex_search_many(pattern, ["a"])
