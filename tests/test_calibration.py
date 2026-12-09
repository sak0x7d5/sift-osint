"""`sift-osint calibrate`: per-site proof of which fetch method answers correctly.

Hermetic -- scripted fake engines and a temporary database; no network.
"""

import asyncio
import io
import json
import random
import sys
from datetime import UTC, datetime, timedelta

import httpx
import pytest
from rich.console import Console

from sift_osint import calibration as calibration_module
from sift_osint import sherlock as sherlock_module
from sift_osint.calibration import (
    CALIBRATION_TTL,
    CalibrationRun,
    UnverifiedReason,
    Verdict,
    absent_username,
    calibrate_sites,
    calibrate_tier,
    combine_tiers,
    is_calibration_fresh,
    known_usernames,
    manifest_fingerprint,
    probe,
    run_calibrate,
    summarize,
)
from sift_osint.database import SiftDB, default_database_path
from sift_osint.http_engine import HttpFetchResponse
from sift_osint.notify import QueryNotify, TerminalReporter
from sift_osint.result import QueryStatus

ABSENT = "*absent*"

WAF_BODY = '<html><span id="challenge-error-text">checking</span></html>'


def _site(**overrides):
    record = {
        "url": "https://example.test/u/{}",
        "urlProfile": "https://example.test/u/{}",
        "urlMain": "https://example.test/",
        "username_claimed": "alice",
        "known": ["alice", "bob"],
        "request_method": "GET",
        "detection": {
            "exists": {"code": 200, "string": "PROFILE"},
            "missing": {"code": 404, "string": "NOPE"},
        },
    }
    record.update(overrides)
    return record


def _post_site():
    return _site(
        url="https://example.test/api/lookup",
        urlProfile="https://example.test/u/{}",
        request_method="POST",
        request_payload='{"u": "{}"}',
        headers={"Content-Type": "application/json"},
    )


class FakeEngine:
    """Answers per username from a script.

    A script value is an outcome name or a list of them, consumed one per call
    (the last one repeats). Random absent names (``zq...``) read ``ABSENT``.
    Unscripted names answer "absent".
    """

    def __init__(self, script=None, fixed_transport="http", hang=()):
        self.script = {
            key: list(value) if isinstance(value, list) else value
            for key, value in (script or {}).items()
        }
        self.fixed_transport = fixed_transport
        self.hang = set(hang)
        self.calls: list[dict] = []
        self.entered = 0

    async def __aenter__(self):
        self.entered += 1
        return self

    async def __aexit__(self, *exc):
        return False

    def get_request_fn(self, method):
        async def request(**kwargs):  # pragma: no cover - never called directly
            raise AssertionError("fetch_with_api is faked whole")

        request.method = method
        return request

    def _next(self, username):
        key = username
        if key not in self.script and username.startswith("zq"):
            key = ABSENT
        value = self.script.get(key, "absent")
        if isinstance(value, list):
            return value.pop(0) if len(value) > 1 else value[0]
        return value

    async def _answer(self, username):
        if username in self.hang:
            await asyncio.Event().wait()
        outcome = self._next(username)
        if outcome == "claimed":
            return HttpFetchResponse(200, "<p>PROFILE</p>", 0.01)
        if outcome == "absent":
            return HttpFetchResponse(404, "<p>NOPE</p>", 0.01)
        if outcome == "undecided":
            return HttpFetchResponse(200, "<p>something else</p>", 0.01)
        if outcome == "blocked":
            return HttpFetchResponse(403, "<p>denied</p>", 0.01)
        if outcome == "waf":
            return HttpFetchResponse(200, WAF_BODY, 0.01)
        if outcome == "error":
            raise httpx.ConnectError("connection refused")
        if outcome == "boom":
            raise RuntimeError("engine bug")
        raise AssertionError(f"unknown outcome {outcome!r}")

    async def fetch_with_page(self, url, headers=None, timeout=60000, wait_until=None):
        username = url.rsplit("/", 1)[-1]
        self.calls.append({"kind": "page", "url": url, "username": username,
                           "headers": headers, "timeout": timeout})
        return await self._answer(username)

    async def fetch_with_api(self, request_fn, url, headers=None, timeout=60000,
                             request_payload=None):
        username = (
            json.loads(request_payload)["u"] if request_payload else url.rsplit("/", 1)[-1]
        )
        self.calls.append({"kind": "api", "url": url, "username": username,
                           "payload": request_payload, "method": request_fn.method,
                           "headers": headers, "timeout": timeout})
        return await self._answer(username)

    def usernames(self):
        return [call["username"] for call in self.calls]


def _rng():
    return random.Random(1234)


def _reporter():
    return TerminalReporter(
        no_color=True,
        console=Console(file=io.StringIO(), no_color=True),
        error_console=Console(file=io.StringIO(), no_color=True),
    )


# --------------------------------------------------------------------------
# Probe: the scan's own question and judgement
# --------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("outcome", "expected"),
    [
        ("claimed", Verdict.CLAIMED),
        ("absent", Verdict.ABSENT),
        ("undecided", Verdict.UNDECIDED),
        ("blocked", Verdict.UNDECIDED),
        ("waf", Verdict.WAF),
        ("error", Verdict.ERROR),
    ],
)
async def test_probe_maps_each_outcome(outcome, expected):
    engine = FakeEngine({"alice": outcome})

    result = await probe(engine, _site(), "alice", 30, site_name="Example")

    assert result.verdict is expected
    assert result.username == "alice"


_SCAN_TO_VERDICT = {
    QueryStatus.CLAIMED: Verdict.CLAIMED,
    QueryStatus.AVAILABLE: Verdict.ABSENT,
    QueryStatus.WAF: Verdict.WAF,
}


@pytest.mark.parametrize("outcome", ["claimed", "absent", "undecided", "blocked", "waf", "error"])
@pytest.mark.parametrize("site_factory", [_site, _post_site], ids=["get", "post"])
@pytest.mark.parametrize("fixed_transport", ["http", None], ids=["http", "browser"])
async def test_probe_agrees_with_the_scan(db, outcome, site_factory, fixed_transport):
    """Calibration must ask and judge exactly what `sherlock()` does."""
    net_info = site_factory()
    scan_engine = FakeEngine({"alice": outcome}, fixed_transport=fixed_transport)
    calib_engine = FakeEngine({"alice": outcome}, fixed_transport=fixed_transport)

    results = await sherlock_module.sherlock(
        "alice", scan_engine, db, {"Example": net_info}, QueryNotify(), timeout=30
    )
    scanned = results["Example"]["status"]
    calibrated = await probe(calib_engine, net_info, "alice", 30, site_name="Example")

    if scanned.status is QueryStatus.UNKNOWN:
        expected = Verdict.ERROR if outcome == "error" else Verdict.UNDECIDED
    else:
        expected = _SCAN_TO_VERDICT[scanned.status]
    assert calibrated.verdict is expected
    # Same request: URL, method, payload, headers, timeout.
    assert calib_engine.calls == scan_engine.calls


async def test_probe_honours_strip_bad_char_and_post_payload():
    engine = FakeEngine({"johndoe": "claimed"})
    net_info = {**_post_site(), "strip_bad_char": "."}

    result = await probe(engine, net_info, "john.doe", 30)

    assert result.verdict is Verdict.CLAIMED
    call = engine.calls[0]
    assert call["kind"] == "api"
    assert call["method"] == "POST"
    assert call["payload"] == '{"u": "johndoe"}'


async def test_probe_rejects_a_name_failing_regex_check_without_fetching():
    engine = FakeEngine()

    result = await probe(engine, _site(regexCheck="^[a-z]+$"), "Alice1", 30)

    assert result.verdict is Verdict.ILLEGAL
    assert engine.calls == []


async def test_probe_never_raises_on_a_bad_site():
    broken = _site()
    del broken["url"]

    result = await probe(FakeEngine(), broken, "alice", 30)
    assert result.verdict is Verdict.ERROR
    assert "KeyError" in result.reason

    result = await probe(FakeEngine({"alice": "boom"}), _site(), "alice", 30)
    assert result.verdict is Verdict.ERROR


# --------------------------------------------------------------------------
# One tier
# --------------------------------------------------------------------------


async def test_tier_passes_with_known_claimed_and_two_distinct_absent_names():
    engine = FakeEngine({"alice": "claimed"})

    outcome = await calibrate_tier(engine, "http", "Example", _site(), 30, _rng())

    assert outcome.passed
    assert outcome.known_user == "alice"
    absent_names = [name for name in engine.usernames() if name.startswith("zq")]
    assert len(absent_names) == 2
    assert len(set(absent_names)) == 2
    assert all(len(name) == 12 for name in absent_names)
    # The first known user answered, so the second was never asked.
    assert "bob" not in engine.usernames()


async def test_alternate_known_user_rescues_a_dead_first_one():
    engine = FakeEngine({"alice": "absent", "bob": "claimed"})

    outcome = await calibrate_tier(engine, "http", "Example", _site(), 30, _rng())

    assert outcome.passed
    assert outcome.known_user == "bob"
    assert engine.usernames().count("alice") == 1


def test_known_usernames_falls_back_to_username_claimed_and_dedupes():
    assert known_usernames({"known": ["a", "b", "a"], "username_claimed": "z"}) == ["a", "b"]
    assert known_usernames({"username_claimed": "z"}) == ["z"]
    assert known_usernames({}) == []


@pytest.mark.parametrize(
    ("script", "reason"),
    [
        ({"alice": "absent", "bob": "absent"}, "absent"),
        ({"alice": "waf", "bob": "waf"}, "blocked"),
        ({"alice": "blocked", "bob": "blocked"}, "blocked"),
        ({"alice": "undecided", "bob": "undecided"}, "undecided"),
        ({"alice": "error", "bob": "error"}, "network_error"),
        ({"alice": "absent", "bob": "waf"}, "blocked"),
        ({"alice": "absent", "bob": "undecided"}, "undecided"),
        ({"alice": "claimed", ABSENT: "claimed"}, "claimed_both"),
        ({"alice": "claimed", ABSENT: "waf"}, "blocked"),
        ({"alice": "claimed", ABSENT: "error"}, "network_error"),
        ({"alice": "claimed", ABSENT: "undecided"}, "undecided"),
    ],
)
async def test_tier_failure_reasons(script, reason):
    outcome = await calibrate_tier(
        FakeEngine(script), "http", "Example", _site(), 30, _rng()
    )

    assert not outcome.passed
    assert outcome.reason == reason
    assert outcome.detail


@pytest.mark.parametrize(
    "script",
    [
        {"alice": "claimed", ABSENT: ["absent", "undecided"]},
        {"alice": "claimed", ABSENT: ["absent", "claimed"]},
        {"alice": ["claimed", "absent"]},
    ],
    ids=["absent-flips", "absent-claimed-later", "known-flips"],
)
async def test_second_round_flip_is_not_a_pass(script):
    outcome = await calibrate_tier(
        FakeEngine(script), "browser", "Example", _site(), 30, _rng()
    )

    assert not outcome.passed
    assert outcome.reason == "unstable"


async def test_regex_check_shapes_the_absent_names():
    engine = FakeEngine({"alice": "claimed"})

    outcome = await calibrate_tier(
        engine, "http", "Example", _site(regexCheck="^[a-z]+$"), 30, _rng()
    )

    assert outcome.passed
    absent_names = [name for name in engine.usernames() if name.startswith("zq")]
    assert absent_names and all(name.isalpha() for name in absent_names)


def test_absent_username_honours_regex_or_gives_up():
    rng = _rng()
    assert absent_username(rng, r"^\w+$").startswith("zq")
    assert absent_username(rng, "^[0-9a-z]{12}$") is not None
    assert absent_username(rng, "^X") is None


async def test_unsatisfiable_or_broken_regex_check_is_undecided_not_raised():
    for regex in ("^X", "("):
        outcome = await calibrate_tier(
            FakeEngine({"alice": "claimed"}), "http", "Example",
            _site(regexCheck=regex), 30, _rng(),
        )
        assert not outcome.passed
        assert outcome.reason == "undecided"


async def test_a_site_with_no_known_user_is_undecided():
    outcome = await calibrate_tier(
        FakeEngine(), "http", "Example", _site(known=[], username_claimed=None), 30, _rng()
    )
    assert outcome.reason == "undecided"


# --------------------------------------------------------------------------
# Combining tiers
# --------------------------------------------------------------------------


def _outcome(tier, passed, reason=None, known_user=None):
    return calibration_module.TierOutcome(
        tier=tier, passed=passed, reason=reason, detail=f"{tier} detail",
        known_user=known_user,
    )


@pytest.mark.parametrize(
    ("http_reason", "browser_reason", "expected"),
    [
        ("absent", "absent", "absent_everywhere"),
        ("absent", "blocked", "blocked"),
        ("blocked", "absent", "blocked"),
        ("network_error", "undecided", "undecided"),
        ("unstable", "absent", "unstable"),
        ("blocked", "claimed_both", "claimed_both"),
        ("blocked", "blocked", "blocked"),
    ],
)
def test_combine_reason_for_unverified(http_reason, browser_reason, expected):
    tier, reason, detail, known_user = combine_tiers(
        _outcome("http", False, http_reason), _outcome("browser", False, browser_reason)
    )
    assert tier == "unverified"
    assert reason == expected
    assert "http: http detail" in detail and "browser: browser detail" in detail
    assert known_user is None


def test_combine_prefers_the_cheapest_pass():
    assert combine_tiers(_outcome("http", True, known_user="a"), None)[0] == "http"
    assert combine_tiers(
        _outcome("http", False, "absent"), _outcome("browser", True, known_user="b")
    )[::3] == ("browser", "b")


# --------------------------------------------------------------------------
# Fingerprint and freshness
# --------------------------------------------------------------------------


def test_fingerprint_tracks_detection_relevant_fields_only():
    base = _site()
    assert manifest_fingerprint(base) == manifest_fingerprint(dict(reversed(base.items())))
    assert manifest_fingerprint(base) == manifest_fingerprint({**base, "category": "other"})
    for change in (
        {"url": "https://example.test/v2/{}"},
        {"urlProbe": "https://example.test/api/{}"},
        {"headers": {"X": "1"}},
        {"request_method": "POST"},
        {"request_payload": "{}"},
        {"strip_bad_char": "."},
        {"known": ["carol"]},
        {"detection": {**base["detection"], "exists": {"code": 200, "string": "NEW"}}},
    ):
        assert manifest_fingerprint({**base, **change}) != manifest_fingerprint(base), change


def test_fresh_requires_matching_fingerprint_and_age_within_ttl():
    net_info = _site()
    now = datetime(2026, 11, 4, 12, 0, tzinfo=UTC)
    row = {
        "manifest_fingerprint": manifest_fingerprint(net_info),
        "calibrated_at": (now - timedelta(days=13)).isoformat(),
    }

    assert is_calibration_fresh(row, net_info, now=now)
    assert not is_calibration_fresh(row, _site(url="https://other.test/{}"), now=now)
    assert not is_calibration_fresh(row, net_info, now=now + timedelta(days=2))
    assert is_calibration_fresh(
        {**row, "calibrated_at": (now - CALIBRATION_TTL).isoformat()}, net_info, now=now
    )
    assert not is_calibration_fresh(
        {**row, "calibrated_at": (now + timedelta(hours=1)).isoformat()}, net_info, now=now
    )
    assert not is_calibration_fresh({**row, "calibrated_at": "garbage"}, net_info, now=now)
    assert not is_calibration_fresh(None, net_info, now=now)


def test_the_httpx_fingerprint_is_the_legacy_hash_unchanged():
    """Calibrations stored before the Rust client existed must stay valid for
    the Python engine: with httpx's (empty) tag the hash is byte-for-byte the
    old one."""
    import hashlib

    net_info = _site()
    legacy = hashlib.sha256(
        json.dumps(
            {key: net_info.get(key) for key in calibration_module.FINGERPRINT_KEYS},
            sort_keys=True, ensure_ascii=True, separators=(",", ":"), default=str,
        ).encode("ascii")
    ).hexdigest()
    assert manifest_fingerprint(net_info, http_client="") == legacy


@pytest.mark.parametrize(
    ("made_by", "read_by"),
    [("", "sift-net/reqwest-rustls"), ("sift-net/reqwest-rustls", "")],
    ids=["python-made-read-by-rust", "rust-made-read-by-python"],
)
def test_a_calibration_from_one_http_client_is_stale_for_the_other(
    monkeypatch, made_by, read_by
):
    """Toggling the Rust HTTP client re-tests every site rather than trusting
    a proof the other client earned: the two are served different pages by
    some sites (measured: httpx is challenged where rustls is not)."""
    from sift_osint.auto_transport import RouteReason, route_for

    net_info = _site()
    now = datetime(2026, 11, 4, 12, 0, tzinfo=UTC)
    row = {
        "tier": "http",
        "manifest_fingerprint": manifest_fingerprint(net_info, http_client=made_by),
        "calibrated_at": (now - timedelta(days=1)).isoformat(),
    }

    monkeypatch.setattr(calibration_module, "http_client_tag", lambda: made_by)
    assert is_calibration_fresh(row, net_info, now=now)
    assert route_for(row, net_info, now=now) is RouteReason.CALIBRATED_HTTP

    monkeypatch.setattr(calibration_module, "http_client_tag", lambda: read_by)
    assert not is_calibration_fresh(row, net_info, now=now)
    # Stale routes to the browser: the accurate fallback, until re-tested.
    assert route_for(row, net_info, now=now) is RouteReason.STALE


async def test_calibrate_stores_the_fingerprint_of_the_client_it_used(db, monkeypatch):
    monkeypatch.setattr(calibration_module, "http_client_tag", lambda: "tag-x")
    await _calibrate(db, {"Example": _site()}, {"alice": "claimed"})
    stored = (await db.get_calibrations())["Example"]
    assert stored["manifest_fingerprint"] == manifest_fingerprint(_site(), http_client="tag-x")
    assert stored["manifest_fingerprint"] != manifest_fingerprint(_site(), http_client="")


# --------------------------------------------------------------------------
# Storage
# --------------------------------------------------------------------------


async def test_calibration_round_trips_and_upserts(db):
    await db.save_calibration(
        site_name="Example", tier="http", manifest_fingerprint="f1",
        calibrated_at="2026-11-04T12:00:00+00:00", known_user="bob",
    )
    await db.save_calibration(
        site_name="Other", tier="unverified", reason="blocked", detail="waf",
        manifest_fingerprint="f2", calibrated_at="2026-11-04T12:00:00+00:00",
    )

    stored = await db.get_calibrations()
    assert stored["Example"]["tier"] == "http"
    assert stored["Example"]["known_user"] == "bob"
    assert stored["Other"]["reason"] == "blocked"

    await db.save_calibration(
        site_name="Example", tier="browser", manifest_fingerprint="f3",
        calibrated_at="2026-11-05T12:00:00+00:00",
    )
    stored = await db.get_calibrations()
    assert len(stored) == 2
    assert stored["Example"]["tier"] == "browser"
    assert stored["Example"]["known_user"] is None
    assert stored["Example"]["manifest_fingerprint"] == "f3"


async def test_calibration_table_is_created_idempotently(tmp_path):
    path = str(tmp_path / "twice.db")
    first = await SiftDB.create(path)
    await first.save_calibration(
        site_name="Example", tier="http", manifest_fingerprint="f",
        calibrated_at="2026-11-04T12:00:00+00:00",
    )
    await first.close()
    second = await SiftDB.create(path)
    try:
        assert "Example" in await second.get_calibrations()
    finally:
        await second.close()


# --------------------------------------------------------------------------
# A whole run
# --------------------------------------------------------------------------


class Factory:
    def __init__(self, engine=None, fail=None):
        self.engine = engine
        self.fail = fail
        self.made = 0

    def __call__(self):
        self.made += 1
        if self.fail is not None:
            raise self.fail
        return self.engine


async def _calibrate(db, sites, http_script, browser_script=None, browser_fail=None):
    http = FakeEngine(http_script, fixed_transport="http")
    browser_factory = Factory(
        FakeEngine(browser_script or {}, fixed_transport=None), fail=browser_fail
    )
    run = await calibrate_sites(
        sites,
        db=db,
        reporter=_reporter(),
        http_engine_factory=Factory(http),
        browser_engine_factory=browser_factory,
        timeout=30,
        rng=_rng(),
        clock=lambda: datetime(2026, 11, 4, 12, 0, tzinfo=UTC),
    )
    return run, browser_factory


async def test_http_pass_never_starts_the_browser(db):
    run, browser = await _calibrate(db, {"Example": _site()}, {"alice": "claimed"})

    assert run.results["Example"].tier == "http"
    assert browser.made == 0
    stored = await db.get_calibrations()
    assert stored["Example"]["tier"] == "http"
    assert stored["Example"]["known_user"] == "alice"
    assert stored["Example"]["manifest_fingerprint"] == manifest_fingerprint(_site())
    assert stored["Example"]["calibrated_at"] == "2026-11-04T12:00:00+00:00"


async def test_http_lie_escalates_to_a_browser_pass(db):
    run, browser = await _calibrate(
        db, {"Instagram": _site()},
        http_script={"alice": "absent", "bob": "absent"},
        browser_script={"alice": "claimed"},
    )

    result = run.results["Instagram"]
    assert result.tier == "browser"
    assert result.tiers["http"].reason == "absent"
    assert browser.made == 1
    assert (await db.get_calibrations())["Instagram"]["tier"] == "browser"


@pytest.mark.parametrize(
    ("http_script", "browser_script", "reason"),
    [
        ({"alice": "waf", "bob": "waf"}, {"alice": "waf", "bob": "waf"}, "blocked"),
        ({}, {}, "absent_everywhere"),
        ({"alice": "undecided", "bob": "undecided"},
         {"alice": "undecided", "bob": "undecided"}, "undecided"),
        ({"alice": "error", "bob": "error"}, {"alice": "error", "bob": "error"},
         "network_error"),
        ({}, {"alice": "claimed", ABSENT: ["absent", "undecided"]}, "unstable"),
        ({"alice": "claimed", ABSENT: "claimed"},
         {"alice": "claimed", ABSENT: "claimed"}, "claimed_both"),
    ],
)
async def test_both_tiers_fail_records_unverified_with_reason(
    db, http_script, browser_script, reason
):
    run, _ = await _calibrate(db, {"Rotted": _site()}, http_script, browser_script)

    assert run.results["Rotted"].tier == "unverified"
    assert run.results["Rotted"].reason == reason
    stored = (await db.get_calibrations())["Rotted"]
    assert stored["tier"] == "unverified"
    assert stored["reason"] == reason
    assert stored["known_user"] is None
    assert summarize(run)["unverified"] == {reason: ["Rotted"]}


async def test_unavailable_browser_leaves_escalated_sites_uncalibrated(db):
    run, _ = await _calibrate(
        db, {"Fast": _site(), "Slow": _site(known=["carol"])},
        http_script={"alice": "claimed", "carol": "absent"},
        browser_fail=RuntimeError("no chromium"),
    )

    assert run.results["Fast"].tier == "http"
    assert run.not_calibrated == ["Slow"]
    assert "no chromium" in run.browser_error
    assert set(await db.get_calibrations()) == {"Fast"}


async def test_one_bad_site_does_not_cost_the_run_the_others(db):
    broken = _site()
    del broken["url"]
    run, _ = await _calibrate(
        db, {"Good": _site(), "Broken": broken}, {"alice": "claimed"}, {}
    )

    assert run.results["Good"].tier == "http"
    assert run.results["Broken"].tier == "unverified"
    # A rule that cannot even be built is not a network problem.
    assert run.results["Broken"].reason == "undecided"


async def test_summary_lists_alternate_rescues(db):
    run, _ = await _calibrate(
        db, {"BIGO Live": _site()}, {"alice": "absent", "bob": "claimed"}
    )

    summary = summarize(run)
    assert summary["counts"] == {"http": 1, "browser": 0, "unverified": 0}
    assert summary["alternate_known_user"] == [
        {"site": "BIGO Live", "known_primary": "alice", "known_user": "bob"}
    ]


# --------------------------------------------------------------------------
# The command
# --------------------------------------------------------------------------


async def test_calibrate_is_intercepted_before_the_scan_parser(monkeypatch):
    seen = {}

    async def fake_run_calibrate(argv):
        seen["argv"] = argv
        return 7

    monkeypatch.setattr(calibration_module, "run_calibrate", fake_run_calibrate)
    monkeypatch.setattr(sys, "argv", ["sift-osint", "calibrate", "--site", "GitHub"])

    assert await sherlock_module.main() == 7
    assert seen["argv"] == ["--site", "GitHub"]


async def test_calibrate_json_is_ascii_and_parseable(capsys):
    sites = {"Ünïcode Site": _site(), "Rotted": _site(known=["carol"])}
    http = FakeEngine({"alice": "claimed"})
    browser = FakeEngine({}, fixed_transport=None)

    code = await run_calibrate(
        ["--json"],
        site_data=sites,
        http_engine_factory=Factory(http),
        browser_engine_factory=Factory(browser),
        rng=_rng(),
    )

    out = capsys.readouterr().out
    assert code == 0
    assert out.isascii()
    assert "\\u00dc" in out
    payload = json.loads(out)
    assert payload["counts"] == {"http": 1, "browser": 0, "unverified": 1}
    assert payload["unverified"] == {"absent_everywhere": ["Rotted"]}
    by_site = {entry["site"]: entry for entry in payload["sites"]}
    assert by_site["Ünïcode Site"]["tier"] == "http"
    assert set(by_site["Rotted"]["tiers"]) == {"http", "browser"}
    for key in ("alternate_known_user", "not_calibrated", "interrupted",
                "unverified_by_reason", "calibrated"):
        assert key in payload

    # Written to the resolved database (SIFT_DB, isolated per test).
    db = await SiftDB.create(str(default_database_path()))
    try:
        assert set(await db.get_calibrations()) == {"Ünïcode Site", "Rotted"}
    finally:
        await db.close()


async def test_calibrate_prints_rule_health_and_narrows_by_site(capsys):
    sites = {
        "GitHub": _site(url="https://gh.test/{}", urlProfile="https://gh.test/{}"),
        "Other": _site(),
    }
    http = FakeEngine({"alice": "claimed"})

    code = await run_calibrate(
        ["--site", "github", "--site", "Nope", "--no-color"],
        site_data=sites,
        http_engine_factory=Factory(http),
        browser_engine_factory=Factory(fail=AssertionError("not needed")),
        rng=_rng(),
    )

    out = capsys.readouterr().out
    assert code == 0
    assert "RULE HEALTH" in out
    assert "http 1 · browser 0 · unverified 0" in out
    assert "'Nope'" in out
    assert http.calls and all(call["url"].startswith("https://gh.test/") for call in http.calls)


async def test_calibrate_with_no_matching_site_fails(capsys):
    code = await run_calibrate(
        ["--site", "Nope", "--no-color"],
        site_data={"GitHub": _site()},
        http_engine_factory=Factory(fail=AssertionError("never")),
        browser_engine_factory=Factory(fail=AssertionError("never")),
    )
    assert code == 1


async def test_interrupted_calibration_keeps_finished_sites_and_exits_130():
    sites = {"Done": _site(), "Stuck": _site(known=["stuck"])}
    http = FakeEngine({"alice": "claimed"}, hang={"stuck"})

    task = asyncio.create_task(run_calibrate(
        ["--json"],
        site_data=sites,
        http_engine_factory=Factory(http),
        browser_engine_factory=Factory(fail=AssertionError("never")),
        rng=_rng(),
    ))

    db_path = str(default_database_path())
    stored = {}
    for _ in range(300):
        await asyncio.sleep(0.01)
        probe_db = await SiftDB.create(db_path)
        try:
            stored = await probe_db.get_calibrations()
        finally:
            await probe_db.close()
        if "Done" in stored:
            break
    assert "Done" in stored

    task.cancel()
    assert await task == 130

    probe_db = await SiftDB.create(db_path)
    try:
        assert set(await probe_db.get_calibrations()) == {"Done"}
    finally:
        await probe_db.close()


def test_calibration_run_defaults_are_empty():
    run = CalibrationRun()
    assert summarize(run)["counts"] == {"http": 0, "browser": 0, "unverified": 0}
    assert UnverifiedReason.BLOCKED == "blocked"
