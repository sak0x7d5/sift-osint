"""Python and the Rust port of content_extraction, side by side.

What the port CLAIMS, and so what is asserted here:

- Everything the module does itself -- empty, breach and missing-page
  checks, the JSON profile reader, the HTMLParser metadata pass, title
  branding, deduplication, formatting, the 18,000-character cap -- matches
  Python exactly, every field of the diagnostics. That is checked through
  `content_extraction_inspect_supplied`, which takes trafilatura's results
  from the caller, so the same trafilatura output goes into both sides.
- Bodies that never reach trafilatura (empty, breach, JSON) match through the
  production entry point too.

What it does NOT claim: that trafilatura-rust reproduces Python trafilatura.
It does not (fast mode only, html5ever instead of lxml), which is why
`content_extraction` is not in `sift_rs.features()` and `SIFT_RS=all` leaves
it on Python. The last test pins that.

All fixtures are synthetic. Skipped without the `sift_rs` extension.
"""

from __future__ import annotations

import dataclasses
import json
import random

import pytest

sift_rs = pytest.importorskip("sift_rs")
if not hasattr(sift_rs, "content_extraction_inspect"):
    pytest.skip("this sift_rs build predates the extraction port", allow_module_level=True)

import test_content_extraction as module_tests

from sift_osint import _rs
from sift_osint import content_extraction as ce

# --- fixtures ----------------------------------------------------------------

MASTODON = module_tests.MASTODON_ACCOUNT_JSON
SECOND = module_tests.SECOND_ACCOUNT_JSON

NON_HTML_CASES = [
    ("", ""),
    ("   \n\t", ""),
    ("\x1c　", ""),
    ("combo_dump device_id malware_path top_passwords", ""),
    ("<p>INFOSTEALER</p> STEALER_FAMILY", ""),
    (MASTODON, "7ghost"),
    (module_tests._search_response(MASTODON, SECOND), "7ghost"),
    (module_tests._search_response(MASTODON, SECOND), "erikhalvorsen"),
    (module_tests._search_response(MASTODON), "7ghost"),
    (module_tests._search_response(MASTODON, SECOND), ""),
    ('{"error":"Record not found"}', "x"),
    ("[]", "x"),
    ("{}", "x"),
    ("{not json", "x"),
    ("[1, 2,]", "x"),
    ('  {"a": "b"} trailing', "x"),
    ('{"a": NaN, "b": Infinity, "c": -Infinity, "u": "one", "v": "two"}', "x"),
    (('{"username":"dana","display_name":"Dana Reyes","note":"Photographer. dana.example/hero.png",'
     '"avatar":"https://cdn.example/a/b.PNG?x=1","banner":"x.JİPG"}'), "dana"),
    # Noise by shape: timestamps, opaque ids, uuids (any case), asset URLs.
    (('{"a":"2024-01-02","b":"2024-01-02T03:04:05.123+01:00","c":"12345","d":"DEADBEEFDEADBEEF",'
     '"e":"0F8FAD5B-D9CB-469F-A165-70867728950E","f":"name","g":"١٢٣٤","h":"bio"}'), ""),
    # Name/value rows, label prefixes, and depth limits.
    (('{"username":"x","display_name":"X","fields":[{"Name":"site","value":"x.example"},'
     '{"key":"","label":"lbl","value":"v"},{"name":0,"key":"k","value":"kv"},'
     '{"name":"n","value":5}],"meta":{"a":{"b":{"c":{"d":"too deep"},"e":"kept"}}},'
     '"tags":[["nested", ["deeper", ["deepest"]]]]}'), "x"),
    # Duplicate keys: first position, last value.
    ('{"username":"a","display_name":"first","username":"b"}', "b"),
    # HTML fragments inside JSON strings: breaks, entities, invisible spans.
    (('{"username":"u","note":"<p>One&amp;Two</p><br/>Three<div>Four</div>&lt;b&gt;'
     '<script>x</script><!-- c --><li>Five</li><h3>Six</h3>"}'), "u"),
    ('{"username":"u","display_name":"<b>bold</b> &notit; &#x1F600; &#0; &#128;"}', "u"),
    # Search response where the token appears only in a federated handle.
    (('{"accounts":[{"acct":"dana@one.example","display_name":"A"},'
     '{"acct":"other@two.example","display_name":"B"}]}'), "Dana"),
    # Over 60 fields in one record, and a record past the character cap.
    ("{" + ",".join(f'"k{i}":"value {i}"' for i in range(80)) + "}", ""),
    ('{"username":"u","bio":"' + "word " * 5000 + '"}', "u"),
    ('{"username":"u","bio":"' + "line\\n" * 4000 + '"}', "u"),
]

HTML_CASES = [
    module_tests.INSTAGRAM_HTML,
    module_tests.STEAM_HTML,
    "<html><body></body></html>",
    "<title>404 - Page Not Found</title>",
    "<title>User Not Found | Example</title><main>x</main>",
    "<title>Profıle has been deleted - Example</title>",
    "<title>Why profiles sometimes show user not found</title>",
    "Avery Stone\nSecurity researcher and entrepreneur",
    "profile-start\n" + ("x" * 30_000) + "\nprofile-end",
    '<html><head><meta name="description" content="Security researcher"><body><main>Unclosed',
    # Attribute tolerance: unquoted, unclosed quotes, repeated =, entities.
    ('<meta name=description content=Plain><meta property="og:title" content==="odd">'
    '<meta name="twitter:creator" content= "@x><meta property="" name="author" content="A &amp B">'),
    '<META PROPERTY="OG:DESCRIPTION" CONTENT="Upper &amp;case &ampx &notit;">',
    ('<meta property="profile:first_name" content="Ana"><meta property="profile:last_name" content="Lee">'
    '<meta property="profile:username" content="ana"><meta property="profile:z_z" content="z">'),
    # Title in pieces, in CDATA, self-closing, and with entities.
    "<title>Ana &amp; <b>Lee</b></title><script><title>not this</title></script>",
    "<title/>after<title>Real</title>",
    # Icon titles inside <svg>, and a second page title.
    "<svg><title>bellicon</title></svg><title>Real</title><svg/><title>Second</title>",
    "<title>404 - Page Not Found</title><svg><title>bellicon</title></svg>",
    "<style>p{}</style><title>T&#x41;&#65;&#x110000;</title>",
    # Quoted biography split, with curly quotes.
    '<meta name="description" content="10 Followers - Ana on Site: “Line one\nLine two”">',
    '<meta name="description" content="No quote: here\nSecond line">',
    # Dedup: description repeated across og/twitter, title repeated, URLs.
    ('<title>Same</title><meta property="og:title" content="same">'
    '<meta name="description" content="https://Example.com/path/">'
    '<meta property="og:description" content="https://example.com/path">'),
    # Markup soup the tokenizer must survive identically.
    "<!DOCTYPE html><![CDATA[ x ]]><?pi?><!bogus><a <b>< c</a></>&",
    "<p>a</p><img src=x/><br/>text &amp; more <!-- unclosed",
    "<title>x</title><a href='y' title=\"z\"/ data-x=\"1\" / >tail",
]


def _diag(result) -> tuple:
    return dataclasses.astuple(result) if dataclasses.is_dataclass(result) else tuple(result)


def _python(text: str, user: str = "", site: str = "", url: str | None = None) -> tuple:
    return _diag(
        ce._inspect_profile_content_python(
            text, searched_username=user, site_name=site, site_url=url
        )
    )


def _python_trafilatura(text: str):
    """What Python's trafilatura returns for `text`, as the module reads it."""
    try:
        extracted = ce.extract(text, output_format="markdown", favor_recall=True)
    except ValueError:
        extracted = None
    try:
        fallback = ce.html2txt(text)
    except ValueError:
        fallback = None
    try:
        document = ce.extract_metadata(text)
    except ValueError:
        document = None
    metadata = None
    if document is not None:
        values = document.as_dict()
        metadata = (values.get("title"), values.get("description"), values.get("author"))
    return extracted, fallback, metadata


def _supplied(text, user, site, url, trafilatura) -> tuple | None:
    outcome = sift_rs.content_extraction_inspect_supplied(text, user, site, url, *trafilatura)
    return None if outcome is None else tuple(outcome)


# --- the claims ---------------------------------------------------------------


@pytest.mark.parametrize(("text", "user"), NON_HTML_CASES, ids=[f"body{i}" for i in range(len(NON_HTML_CASES))])
def test_bodies_that_skip_trafilatura_match_exactly(text, user):
    rust = sift_rs.content_extraction_inspect(text, user, "", None)
    assert rust is not None
    assert tuple(rust) == _python(text, user)


@pytest.mark.parametrize("text", HTML_CASES, ids=[f"html{i}" for i in range(len(HTML_CASES))])
@pytest.mark.parametrize(
    ("site", "url"),
    [("", None), ("Steam", "https://steamcommunity.com/id/7ghost/"), ("Example", "http://www.example.com")],
)
def test_module_logic_matches_given_the_same_trafilatura_output(text, site, url):
    expected = _python(text, "7ghost", site, url)
    assert _supplied(text, "7ghost", site, url, _python_trafilatura(text)) == expected


@pytest.mark.parametrize(
    ("title", "site_name", "site_url", "expected"),
    [
        ("Steam Community :: Erik", "Steam", "https://steamcommunity.com/id/7ghost/", "Erik"),
        ("Hana Okonkwo (@tallowbird) - Pinbase", "Pinbase", "https://pinbase.example/t", "Hana Okonkwo (@tallowbird)"),
        ("Erik T. Halvorsen (@7ghost) • Instagram photos and videos", "Instagram", "https://instagram.com/7ghost", "Erik T. Halvorsen (@7ghost)"),
        ("dev.to: 7ghost's profile", "DEV", "https://dev.to/7ghost", "7ghost's profile"),
        ("Erik - Interest Group", "Pinterest", "https://pinterest.com/erik", "Erik - Interest Group"),
        ("Profile - Home", "Steam", "https://steamcommunity.com/", "Profile - Home"),
        ("Live at 19:00 - Pinbase", "Pinbase", None, None),
        ("  Erik 3:1 ratio | Steam  ", "Pinbase", None, None),
        ("Erik · STRASSE — Straße", "Straße", "https://WWW.Strasse.Example:8080/", None),
        ("a::b||c - d", "", None, None),
    ],
)
def test_strip_site_branding_matches(title, site_name, site_url, expected):
    python = ce.strip_site_branding(title, site_name=site_name, site_url=site_url)
    if expected is not None:
        assert python == expected
    assert sift_rs.content_extraction_strip_site_branding(title, site_name, site_url) == python


def test_value_errors_are_raised_where_python_raises():
    # urlsplit refuses an unbalanced IPv6 netloc; Python lets that escape.
    with pytest.raises(ValueError) as python_error:
        ce.strip_site_branding("A - B", site_name="x", site_url="http://[::1")
    with pytest.raises(ValueError) as rust_error:
        sift_rs.content_extraction_strip_site_branding("A - B", "x", "http://[::1")
    assert str(rust_error.value) == str(python_error.value)

    text = "<title>&#" + "1" * 5000 + ";</title>"
    with pytest.raises(ValueError):
        _python(text)
    with pytest.raises(ValueError):
        _supplied(text, "", "", None, (None, None, None))


@pytest.mark.parametrize(
    "text",
    [
        "[" * 100_000 + "]" * 100_000,  # deeper than the Rust reader models
        '{"username": "\\ud800", "x": "y"}',  # a lone surrogate
        "lone \ud800 surrogate in the page",  # not representable as UTF-8
    ],
    ids=["deep-json", "json-lone-surrogate", "page-lone-surrogate"],
)
def test_out_of_model_input_is_handed_back_to_python(text):
    assert sift_rs.content_extraction_inspect(text, "dana", "", None) is None


# --- randomised differential checks --------------------------------------------

_SOUP = [
    "<", ">", "</", "/>", "<!--", "-->", "<!", "<?", "&", "&amp;", "&lt", "&#", "&#x", ";", "=", '"',
    "'", " ", "\n", "\t", "\x0b", "　", "a", "B", "title", "TITLE", "meta", "script", "style",
    "br", "p", "div", "li", "name", "property", "content", "description", "og:title",
    "twitter:description", "profile:x", "<title>", "</title>", "<script>", "</script>", "</ſcript>",
    "<meta ", ' content="', ' name="', "İ", "ſ", "x", "404", "not found", "User",
    ": “", "•", " | ", " - ", "::", "https://Ex.com/", "<![CDATA[", "]]>", "<!DOCTYPE",
]


def _soup(rng: random.Random, size: int) -> str:
    return "".join(rng.choice(_SOUP) for _ in range(size))


def test_random_markup_through_the_metadata_parser(monkeypatch):
    """The tokenizer and everything after it, with trafilatura stubbed out.

    Python's trafilatura calls are replaced by fixed answers and the same
    answers are handed to Rust, so any difference is the module's own.
    """
    rng = random.Random(20261115)
    for _ in range(1500):
        text = _soup(rng, rng.randint(1, 60))
        main = rng.choice([None, "", "Main\n\n\n text  ", _soup(rng, 10)])
        fallback = rng.choice([None, "", "Fallback text"])
        meta = rng.choice([None, (None, None, None), ("Title | Steam", "desc", "A B"), (_soup(rng, 5), None, "x")])

        class _Doc:
            def __init__(self, values):
                self._values = values

            def as_dict(self):
                return dict(zip(("title", "description", "author"), self._values))

        monkeypatch.setattr(ce, "extract", lambda *_a, _v=main, **_k: _v)
        monkeypatch.setattr(ce, "html2txt", lambda *_a, _v=fallback, **_k: _v)
        monkeypatch.setattr(
            ce,
            "extract_metadata",
            lambda *_a, _v=meta, **_k: _Doc(_v if _v is not None else (None, None, None)),
        )
        supplied = (main, fallback, meta if meta is not None else (None, None, None))
        try:
            expected = _python(text, "x", "Steam", "https://steamcommunity.com/")
        except ValueError:
            with pytest.raises(ValueError):
                _supplied(text, "x", "Steam", "https://steamcommunity.com/", supplied)
            continue
        assert _supplied(text, "x", "Steam", "https://steamcommunity.com/", supplied) == expected, text


def test_random_json_records_with_html_fragments():
    rng = random.Random(7)
    for _ in range(1500):
        record = {
            "username": rng.choice(["dana", "Dana", "dına", _soup(rng, 3)]),
            "display_name": _soup(rng, rng.randint(0, 25)),
            "note": _soup(rng, rng.randint(0, 40)),
            "fields": [
                {"name": _soup(rng, 3), "value": _soup(rng, 6)} for _ in range(rng.randint(0, 3))
            ],
            rng.choice(["a", "b", "c"]): rng.choice(["2024-01-01", "12345", "x.png", True, None, 0, [], {}]),
        }
        document = rng.choice([record, [record, record], {"accounts": [record, dict(record, username="z")]}])
        text = json.dumps(document, ensure_ascii=rng.random() < 0.5)
        try:
            expected = _python(text, "dana")
        except ValueError:
            with pytest.raises(ValueError):
                sift_rs.content_extraction_inspect(text, "dana", "", None)
            continue
        rust = sift_rs.content_extraction_inspect(text, "dana", "", None)
        assert rust is not None and tuple(rust) == expected, text


# --- the switch ------------------------------------------------------------------


def test_content_extraction_stays_on_python_until_it_reaches_parity(monkeypatch):
    """The Phase 5 gate was not met, so the module is not announced."""

    assert "content_extraction" not in sift_rs.features()
    monkeypatch.setenv("SIFT_RS", "all")
    _rs.reset_cache()
    try:
        assert not _rs.rust_enabled("content_extraction")
        calls = []
        monkeypatch.setattr(
            sift_rs, "content_extraction_inspect", lambda *a: calls.append(a), raising=False
        )
        ce.inspect_profile_content(module_tests.INSTAGRAM_HTML)
        assert calls == []
    finally:
        _rs.reset_cache()
