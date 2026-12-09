"""The `auto` transport: routing by calibration, escalation, canary, resume.

Hermetic -- scripted fake engines and an in-memory database; no network, and
no Chromium (the "browser" here is a fake engine whose start is counted).
"""

from __future__ import annotations

import asyncio
import io
import sys
from datetime import UTC, datetime, timedelta
from types import SimpleNamespace
from typing import Self

import httpx
import pytest
from rich.console import Console

from sift_osint import sherlock as sherlock_module
from sift_osint.ai_config import (
    CONFIG_VERSION,
    ScanSettings,
    SiftSettings,
    load_settings,
    save_settings,
)
from sift_osint.auto_transport import (
    AutoScanStats,
    RouteReason,
    TieredEngines,
    http_routed_sites,
    route_for,
)
from sift_osint.calibration import CALIBRATION_TTL, manifest_fingerprint
from sift_osint.http_engine import HttpFetchResponse
from sift_osint.notify import QueryNotify, TerminalReporter
from sift_osint.result import QueryStatus
from sift_osint.settings import resolve_runtime_settings
from sift_osint.sherlock import is_resumable, is_resumable_auto

NOW = datetime(2026, 11, 1, 12, 0, tzinfo=UTC)
WAF_BODY = '<html><span id="challenge-error-text">checking</span></html>'


def _site(name: str = "example", **overrides):
    record = {
        "url": f"https://{name}.test/u/{{}}",
        "urlProfile": f"https://{name}.test/u/{{}}",
        "urlMain": f"https://{name}.test/",
        "username_claimed": "alice",
        "known": ["alice"],
        "request_method": "GET",
        "detection": {
            "exists": {"code": 200, "string": "PROFILE"},
            "missing": {"code": 404, "string": "NOPE"},
        },
    }
    record.update(overrides)
    return record


def _calibration(net_info, tier="http", *, at=NOW, known_user="alice", fingerprint=None):
    return {
        "tier": tier,
        "reason": None,
        "detail": None,
        "known_user": known_user,
        "calibrated_at": at.isoformat(),
        "manifest_fingerprint": fingerprint or manifest_fingerprint(net_info),
    }


class FakeEngine:
    """Answers per username from a script; unscripted names answer "absent"."""

    def __init__(self, label: str, script=None, *, fixed_transport=None, fail_start=False):
        self.label = label
        self.script = dict(script or {})
        self.fixed_transport = fixed_transport
        self.fail_start = fail_start
        self.calls: list[str] = []
        self.entered = 0
        self.exited = 0

    async def __aenter__(self):
        if self.fail_start:
            raise RuntimeError(f"{self.label} cannot start")
        self.entered += 1
        return self

    async def __aexit__(self, *exc):
        self.exited += 1
        return False

    def get_request_fn(self, method):
        async def request(**_kwargs):  # pragma: no cover - faked whole
            raise AssertionError("fetch_with_api is faked whole")

        request.method = method
        return request

    async def _answer(self, username):
        self.calls.append(username)
        outcome = self.script.get(username, "absent")
        if outcome == "claimed":
            return HttpFetchResponse(200, "<p>PROFILE</p>", 0.01)
        if outcome == "absent":
            return HttpFetchResponse(404, "<p>NOPE</p>", 0.01)
        if outcome == "undecided":
            return HttpFetchResponse(200, "<p>something else</p>", 0.01)
        if outcome == "waf":
            return HttpFetchResponse(200, WAF_BODY, 0.01)
        if outcome == "error":
            raise httpx.ConnectError("connection refused")
        if outcome == "timeout":
            raise httpx.ReadTimeout("timed out")
        raise AssertionError(f"unknown outcome {outcome!r}")

    async def fetch_with_page(self, url, headers=None, timeout=60000, wait_until=None):
        return await self._answer(url.rsplit("/", 1)[-1])

    async def fetch_with_api(self, request_fn, url, headers=None, timeout=60000,
                             request_payload=None):
        return await self._answer(url.rsplit("/", 1)[-1])


class Harness:
    """A TieredEngines over two scripted fakes, recording which were started."""

    def __init__(self, calibrations, *, http=None, browser=None, browser_fails=False,
                 db=None):
        self.http = FakeEngine("http", http, fixed_transport="http")
        self.browser = FakeEngine("browser", browser, fail_start=browser_fails)
        self.http_built = 0
        self.browser_built = 0
        self.engines = TieredEngines(
            http_engine_factory=self._make_http,
            browser_engine_factory=self._make_browser,
            calibrations=calibrations,
            invalidate=db.delete_calibration if db is not None else None,
            clock=lambda: NOW,
        )

    def _make_http(self):
        self.http_built += 1
        return self.http

    def _make_browser(self):
        self.browser_built += 1
        return self.browser


async def _scan(harness, site_data, username="target", db=None, reporter=None):
    async with harness.engines as engines:
        return await sherlock_module.sherlock(
            username,
            engines,
            db,
            site_data,
            reporter or QueryNotify(),
            timeout=10,
        )


def _status(results, site):
    return results[site]["status"].status


# --------------------------------------------------------------------------
# Routing by calibration state
# --------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("row", "expected"),
    [
        ("http", RouteReason.CALIBRATED_HTTP),
        ("browser", RouteReason.CALIBRATED_BROWSER),
        ("unverified", RouteReason.UNVERIFIED),
        ("mystery-tier", RouteReason.UNVERIFIED),
        ("missing", RouteReason.UNCALIBRATED),
        ("fingerprint", RouteReason.STALE),
        ("expired", RouteReason.STALE),
        ("future", RouteReason.STALE),
        ("garbled", RouteReason.STALE),
    ],
)
def test_route_for_each_calibration_state(row, expected):
    net_info = _site()
    rows = {
        "http": _calibration(net_info, "http"),
        "browser": _calibration(net_info, "browser"),
        "unverified": _calibration(net_info, "unverified"),
        "mystery-tier": _calibration(net_info, "curl"),
        "missing": None,
        "fingerprint": _calibration(net_info, "http", fingerprint="0" * 64),
        "expired": _calibration(
            net_info, "http", at=NOW - CALIBRATION_TTL - timedelta(minutes=1)
        ),
        "future": _calibration(net_info, "http", at=NOW + timedelta(days=1)),
        "garbled": {**_calibration(net_info, "http"), "calibrated_at": "yesterday"},
    }

    assert route_for(rows[row], net_info, now=NOW) is expected


def test_an_edited_rule_makes_an_http_calibration_stop_vouching():
    old = _site()
    edited = _site(detection={"exists": {"code": 200}, "missing": {"code": 404}})
    calibrations = {"example": _calibration(old, "http")}

    assert http_routed_sites(calibrations, {"example": old}, now=NOW) == {"example"}
    assert http_routed_sites(calibrations, {"example": edited}, now=NOW) == set()


async def test_routing_sends_only_fresh_http_sites_over_http(db):
    sites = {name: _site(name) for name in ("fast", "slow", "shaky", "new", "old")}
    calibrations = {
        "fast": _calibration(sites["fast"], "http"),
        "slow": _calibration(sites["slow"], "browser"),
        "shaky": _calibration(sites["shaky"], "unverified"),
        "old": _calibration(sites["old"], "http", at=NOW - timedelta(days=30)),
    }
    harness = Harness(calibrations, http={"alice": "claimed"})

    results = await _scan(harness, sites, db=db)

    assert {name: results[name]["transport"] for name in sites} == {
        "fast": "http",
        "slow": "browser",
        "shaky": "browser",
        "new": "browser",
        "old": "browser",
    }
    stats = harness.engines.stats
    assert (stats.routed_http, stats.routed_browser) == (1, 4)
    assert (stats.calibrated_browser, stats.unverified, stats.uncalibrated, stats.stale) == (
        1, 1, 1, 1,
    )
    # Each fetched once, by the engine its route named.
    assert harness.http.calls.count("target") == 1
    assert harness.browser.calls.count("target") == 4
    # Stored with the transport that produced them.
    stored = await db.get_saved_results("target")
    assert stored["fast"]["transport"] == "http"
    assert stored["slow"]["transport"] == "browser"


# --------------------------------------------------------------------------
# Lazy engine start
# --------------------------------------------------------------------------


async def test_no_browser_is_started_when_every_site_routes_http_and_answers(db):
    sites = {name: _site(name) for name in ("a", "b")}
    calibrations = {name: _calibration(info) for name, info in sites.items()}
    harness = Harness(calibrations, http={"target": "absent", "alice": "claimed"})

    results = await _scan(harness, sites, db=db)

    assert harness.browser_built == 0
    assert harness.engines.started == ["http"]
    assert all(results[name]["transport"] == "http" for name in sites)
    assert all(_status(results, name) is QueryStatus.AVAILABLE for name in sites)


async def test_no_http_engine_is_started_when_nothing_is_calibrated(db):
    """An uncalibrated install scans exactly like --webbrowser."""
    harness = Harness({})

    await _scan(harness, {"a": _site("a")}, db=db)

    assert harness.http_built == 0
    assert harness.engines.started == ["browser"]


async def test_the_browser_starts_when_any_site_needs_it(db):
    sites = {"a": _site("a"), "b": _site("b")}
    harness = Harness(
        {"a": _calibration(sites["a"])}, http={"alice": "claimed"}
    )

    await _scan(harness, sites, db=db)

    assert harness.engines.started == ["http", "browser"]
    assert harness.browser_built == 1


async def test_entering_the_wrapper_starts_nothing_and_exit_closes_what_started(db):
    sites = {"a": _site("a"), "b": _site("b")}
    harness = Harness({"a": _calibration(sites["a"])}, http={"alice": "claimed"})

    async with harness.engines:
        assert harness.http_built == harness.browser_built == 0
        await sherlock_module.sherlock("target", harness.engines, db, sites, QueryNotify(),
                                       timeout=10)

    assert (harness.http.exited, harness.browser.exited) == (1, 1)


async def test_a_browser_that_cannot_start_fails_the_scan_up_front(db):
    """Same failure, and so the same advice, as --webbrowser."""
    harness = Harness({}, browser_fails=True)

    with pytest.raises(RuntimeError, match="cannot start"):
        await _scan(harness, {"a": _site("a")}, db=db)


# --------------------------------------------------------------------------
# Escalation
# --------------------------------------------------------------------------


@pytest.mark.parametrize("outcome", ["undecided", "waf", "error", "timeout"])
async def test_an_unusable_http_answer_is_reasked_in_the_browser(db, outcome):
    site = _site()
    harness = Harness(
        {"example": _calibration(site)},
        http={"target": outcome, "alice": "claimed"},
        browser={"target": "claimed"},
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert _status(results, "example") is QueryStatus.CLAIMED
    assert results["example"]["transport"] == "browser"
    assert harness.browser.calls == ["target"]
    stats = harness.engines.stats
    assert (stats.escalated, stats.escalated_unusable, stats.escalated_canary) == (1, 1, 0)
    # An unusable answer says nothing about the calibration; it stays.
    assert stats.demoted == []
    assert harness.engines.route("example", site) is RouteReason.CALIBRATED_HTTP
    stored = await db.get_saved_results("target")
    assert stored["example"]["transport"] == "browser"


@pytest.mark.parametrize(("outcome", "status"), [
    ("claimed", QueryStatus.CLAIMED),
    ("absent", QueryStatus.AVAILABLE),
])
async def test_a_confident_http_answer_is_accepted(db, outcome, status):
    site = _site()
    harness = Harness(
        {"example": _calibration(site)}, http={"target": outcome, "alice": "claimed"}
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert _status(results, "example") is status
    assert results["example"]["transport"] == "http"
    assert harness.browser_built == 0
    assert harness.engines.stats.escalated == 0


async def test_an_escalation_without_a_browser_keeps_the_http_answer(db):
    """The browser failing to start mid-scan must not cost the site its row."""
    site = _site()
    harness = Harness(
        {"example": _calibration(site)},
        http={"target": "undecided", "alice": "claimed"},
        browser_fails=True,
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert _status(results, "example") is QueryStatus.UNKNOWN
    assert results["example"]["transport"] == "http"
    stats = harness.engines.stats
    assert stats.escalation_failed == 1
    assert "cannot start" in stats.browser_error


async def test_an_http_error_that_cannot_escalate_keeps_its_own_label(db):
    site = _site()
    harness = Harness(
        {"example": _calibration(site)},
        http={"target": "error", "alice": "claimed"},
        browser_fails=True,
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert results["example"]["status"].context == "Connection Error"


# --------------------------------------------------------------------------
# Canary
# --------------------------------------------------------------------------


async def _seeded(db, calibrations):
    for name, row in calibrations.items():
        await db.save_calibration(site_name=name, **{
            key: row[key] for key in (
                "tier", "reason", "detail", "known_user", "calibrated_at",
                "manifest_fingerprint",
            )
        })


async def test_a_claimed_canary_lets_the_http_answer_stand(db):
    site = _site()
    calibrations = {"example": _calibration(site)}
    await _seeded(db, calibrations)
    harness = Harness(calibrations, http={"target": "absent", "alice": "claimed"}, db=db)

    results = await _scan(harness, {"example": site}, db=db)

    assert sorted(harness.http.calls) == ["alice", "target"]
    assert results["example"]["transport"] == "http"
    assert harness.browser_built == 0
    assert "example" in await db.get_calibrations()


async def test_an_absent_canary_demotes_the_site_and_refetches_in_the_browser(db):
    """The cheap method lying again -- the Instagram failure."""
    site = _site()
    calibrations = {"example": _calibration(site)}
    await _seeded(db, calibrations)
    harness = Harness(
        calibrations,
        http={"target": "absent", "alice": "absent"},
        browser={"target": "claimed"},
        db=db,
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert _status(results, "example") is QueryStatus.CLAIMED
    assert results["example"]["transport"] == "browser"
    stats = harness.engines.stats
    assert stats.demoted == ["example"]
    assert (stats.escalated, stats.escalated_canary) == (1, 1)
    # Deleted, not rewritten as browser: nothing proved the browser right.
    assert "example" not in await db.get_calibrations()
    # And this run's copy forgets it too, so the next username routes it to
    # the browser without another canary.
    assert harness.engines.route("example", site) is RouteReason.UNCALIBRATED


async def test_an_absent_canary_demotes_even_a_confident_claimed_answer(db):
    site = _site()
    calibrations = {"example": _calibration(site)}
    harness = Harness(
        calibrations,
        http={"target": "claimed", "alice": "absent"},
        browser={"target": "claimed"},
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert results["example"]["transport"] == "browser"
    assert harness.engines.stats.demoted == ["example"]


@pytest.mark.parametrize("canary", ["undecided", "waf", "error", "timeout"])
async def test_an_inconclusive_canary_escalates_this_scan_only(db, canary):
    site = _site()
    calibrations = {"example": _calibration(site)}
    await _seeded(db, calibrations)
    harness = Harness(
        calibrations,
        http={"target": "absent", "alice": canary},
        browser={"target": "absent"},
        db=db,
    )

    results = await _scan(harness, {"example": site}, db=db)

    assert results["example"]["transport"] == "browser"
    stats = harness.engines.stats
    assert (stats.escalated_canary, stats.demoted) == (1, [])
    assert "example" in await db.get_calibrations()
    assert harness.engines.route("example", site) is RouteReason.CALIBRATED_HTTP


async def test_the_canary_is_skipped_when_the_target_is_the_known_user(db):
    site = _site()
    harness = Harness({"example": _calibration(site)}, http={"alice": "claimed"})

    results = await _scan(harness, {"example": site}, username="alice", db=db)

    assert harness.http.calls == ["alice"]
    assert results["example"]["transport"] == "http"


async def test_a_canary_that_raises_never_aborts_the_scan(db, monkeypatch):
    from sift_osint import auto_transport

    async def exploding_probe(*_args, **_kwargs):
        raise RuntimeError("canary bug")

    monkeypatch.setattr(auto_transport, "probe", exploding_probe)
    sites = {"a": _site("a"), "b": _site("b")}
    harness = Harness(
        {name: _calibration(info) for name, info in sites.items()},
        http={"target": "absent"},
        browser={"target": "absent"},
    )

    results = await _scan(harness, sites, db=db)

    assert set(results) == {"a", "b"}
    assert harness.engines.stats.escalated_canary == 2
    assert harness.engines.stats.demoted == []


async def test_a_demotion_the_database_refuses_still_routes_the_site_away(db):
    site = _site()

    async def refuse(_name):
        raise RuntimeError("disk full")

    harness = Harness(
        {"example": _calibration(site)},
        http={"target": "absent", "alice": "absent"},
        browser={"target": "absent"},
    )
    harness.engines._invalidate = refuse

    results = await _scan(harness, {"example": site}, db=db)

    assert results["example"]["transport"] == "browser"
    assert harness.engines.stats.demoted == ["example"]


# --------------------------------------------------------------------------
# The scan summary line
# --------------------------------------------------------------------------


def _reporter():
    buffer = io.StringIO()
    reporter = TerminalReporter(
        no_color=True,
        console=Console(file=buffer, no_color=True, width=400),
        error_console=Console(file=io.StringIO(), no_color=True),
    )
    return reporter, buffer


async def test_the_summary_line_names_the_mix_and_what_went_wrong(db):
    sites = {name: _site(name) for name in ("ok", "lying", "new", "[old]")}
    calibrations = {
        "ok": _calibration(sites["ok"]),
        # Its known user "bob" is unscripted, so the canary reads ABSENT.
        "lying": _calibration(sites["lying"], known_user="bob"),
        "[old]": _calibration(sites["[old]"], at=NOW - timedelta(days=40)),
    }
    harness = Harness(calibrations, http={"alice": "claimed"})
    reporter, buffer = _reporter()

    await _scan(harness, sites, db=db, reporter=reporter)
    reporter.close()
    output = buffer.getvalue()

    assert "Auto transport: 2 over plain HTTP, 2 in the browser" in output
    assert "1 re-asked in the browser" in output
    assert "1 calibration withdrawn" in output
    assert "lying" in output
    assert "1 never calibrated and 1 with a stale calibration used the browser" in output
    assert "sift-osint calibrate" in output


def test_the_summary_is_quiet_about_what_did_not_happen():
    reporter, buffer = _reporter()

    reporter.auto_transport_summary(AutoScanStats(routed_http=5, routed_browser=0))
    reporter.close()
    output = buffer.getvalue()

    assert "5 over plain HTTP, 0 in the browser" in output
    assert "re-asked" not in output
    assert "calibrate" not in output


def test_site_names_in_the_summary_are_not_read_as_markup():
    reporter, buffer = _reporter()

    reporter.auto_transport_summary(
        AutoScanStats(routed_http=1, demoted=["[bold]Evil[/bold]"])
    )
    reporter.close()

    assert "[bold]Evil[/bold]" in buffer.getvalue()


async def test_explicit_modes_print_no_auto_summary(db):
    calls = []

    class Spy(QueryNotify):
        def auto_transport_summary(self, stats):
            calls.append(stats)

    engine = FakeEngine("http", {"target": "absent"}, fixed_transport="http")
    results = await sherlock_module.sherlock(
        "target", engine, db, {"example": _site()}, Spy(), timeout=10
    )

    assert calls == []
    assert results["example"]["transport"] == "http"


# --------------------------------------------------------------------------
# Resume
# --------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("transport", "status", "routes_http", "expected"),
    [
        ("browser", "Available", False, True),
        ("api", "Available", True, True),
        ("browser", "Claimed", True, True),
        ("http", "Available", True, True),
        ("http", "Unknown", True, True),
        ("http", "Available", False, False),
        ("http", "Unknown", False, False),
        ("http", "WAF", False, False),
        ("http", "Claimed", False, True),
        (None, "Available", False, True),
    ],
)
def test_is_resumable_auto(transport, status, routes_http, expected):
    row = {"transport": transport, "status": status, "error_context": None}

    assert is_resumable_auto(row, site_routes_http=routes_http) is expected


@pytest.mark.parametrize("routes_http", [True, False])
@pytest.mark.parametrize("transport", ["http", "browser"])
def test_a_timeout_is_never_resumable_in_auto(routes_http, transport):
    row = {"transport": transport, "status": "Unknown", "error_context": "Timeout Error"}

    assert is_resumable_auto(row, site_routes_http=routes_http) is False


def test_is_resumable_keeps_its_signature():
    import inspect

    assert set(inspect.signature(is_resumable).parameters) == {"row", "using_browser"}


# --------------------------------------------------------------------------
# Config migration
# --------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("scan_lines", "expected"),
    [
        ("webbrowser = true\n", "browser"),
        ("webbrowser = false\n", "http"),
        ("", "auto"),
        ('transport = "http"\n', "http"),
        ('webbrowser = false\ntransport = "browser"\n', "browser"),
    ],
)
def test_an_older_config_migrates_its_transport(tmp_path, scan_lines, expected):
    path = tmp_path / "config.toml"
    path.write_text(
        "version = 8\n\n"
        "[scan]\n"
        "concurrency = 12\n"
        "nsfw = true\n"
        f"{scan_lines}"
        "\n[output]\n"
        "verbose = true\n"
        'theme = "nord"\n'
        "\n[ai]\n"
        'base_url = "http://127.0.0.1:8080"\n'
        'model = "vendor/m"\n',
        encoding="utf-8",
    )

    loaded = load_settings(path=path, environ={})

    assert loaded.scan.transport == expected
    # Nothing else in the file is touched by the migration.
    assert loaded.scan.concurrency == 12
    assert loaded.scan.nsfw is True
    assert loaded.output.verbose is True
    assert loaded.output.theme == "nord"
    assert loaded.ai is not None and loaded.ai.model == "vendor/m"


def test_a_config_with_no_scan_section_defaults_to_auto(tmp_path):
    path = tmp_path / "config.toml"
    path.write_text("version = 8\n", encoding="utf-8")

    assert load_settings(path=path, environ={}).scan.transport == "auto"


def test_a_migrated_config_is_written_back_in_the_new_shape(tmp_path):
    path = tmp_path / "config.toml"
    path.write_text("version = 8\n[scan]\nwebbrowser = false\ntimeout = 9\n", encoding="utf-8")

    save_settings(load_settings(path=path, environ={}), path=path, environ={})
    text = path.read_text(encoding="utf-8")

    assert f"version = {CONFIG_VERSION}" in text
    assert CONFIG_VERSION == 9
    assert "webbrowser" not in text
    assert 'transport = "http"' in text
    assert "timeout = 9" in text


def test_a_non_boolean_webbrowser_is_refused_not_guessed(tmp_path):
    from sift_osint.ai_config import AIConfigError

    path = tmp_path / "config.toml"
    path.write_text('version = 8\n[scan]\nwebbrowser = "yes"\n', encoding="utf-8")

    with pytest.raises(AIConfigError, match="webbrowser"):
        load_settings(path=path, environ={})


def test_a_fresh_install_defaults_to_auto():
    assert ScanSettings().transport == "auto"
    assert SiftSettings().scan.transport == "auto"


def test_an_unknown_transport_is_refused():
    with pytest.raises(ValueError):
        ScanSettings(transport="carrier-pigeon")


# --------------------------------------------------------------------------
# Flags and precedence
# --------------------------------------------------------------------------


def _resolve(stored, **flags):
    defaults = {
        name: None
        for name in (
            "concurrency", "timeout", "proxy", "nsfw", "webbrowser",
            "no_webbrowser", "auto", "no_color", "verbose",
        )
    }
    return resolve_runtime_settings(stored=stored, **{**defaults, **flags})


@pytest.mark.parametrize(
    ("stored", "flags", "expected"),
    [
        ("auto", {}, ("auto", "default")),
        ("browser", {}, ("browser", "config")),
        ("http", {}, ("http", "config")),
        ("http", {"auto": True}, ("auto", "flag")),
        ("auto", {"webbrowser": True}, ("browser", "flag")),
        ("browser", {"no_webbrowser": True}, ("http", "flag")),
        # A flag naming the default still counts as a flag.
        ("auto", {"auto": True}, ("auto", "flag")),
    ],
)
def test_transport_precedence(stored, flags, expected):
    resolved = _resolve(SiftSettings(scan=ScanSettings(transport=stored)), **flags)

    assert (resolved.transport.value, resolved.transport.source) == expected


def test_the_transport_flags_are_mutually_exclusive(monkeypatch, capsys):
    monkeypatch.setattr(sys, "argv", ["sherlock", "--auto", "--webbrowser", "blue"])

    with pytest.raises(SystemExit):
        asyncio.run(sherlock_module.main())

    assert "not allowed with argument" in capsys.readouterr().err


def test_help_describes_auto_honestly(monkeypatch, capsys):
    monkeypatch.setattr(sys, "argv", ["sherlock", "--help"])

    with pytest.raises(SystemExit):
        asyncio.run(sherlock_module.main())
    text = " ".join(capsys.readouterr().out.split())

    assert "--auto" in text
    assert "sift-osint calibrate" in text
    assert "use the browser" in text


@pytest.mark.parametrize("argv", [
    ["sherlock", "--local", "blue"],
    ["sherlock", "--local", "--auto", "blue"],
])
async def test_main_hands_the_scan_a_tiered_engine_in_auto(monkeypatch, argv):
    """No engine is built by main() itself in auto: the wrapper starts them."""
    built: list[str] = []
    seen: list[object] = []

    class FakeSites:
        def __init__(self, *_args, **_kwargs):
            self.items = [SimpleNamespace(name="Example", information=_site())]

        def __iter__(self):
            return iter(self.items)

        def remove_nsfw_sites(self, **_kwargs):
            pass

    class FakeDB:
        async def get_extraction_model_counts(self, _username):
            return {}

        async def get_saved_results(self, **_kwargs):
            return {}

        async def get_calibrations(self):
            return {}

        async def delete_calibration(self, _name):
            return False

        async def close(self):
            pass

    def _engine(name):
        class Engine:
            fixed_transport = None if name == "browser" else "http"

            def __init__(self, **_kwargs):
                built.append(name)

            async def __aenter__(self) -> Self:
                return self

            async def __aexit__(self, *_args):
                pass

        return Engine

    async def fake_db_create(_path):
        return FakeDB()

    async def fake_scan(**kwargs):
        seen.append(kwargs["engine"])
        return {}

    monkeypatch.setattr(sys, "argv", argv)
    monkeypatch.setattr(
        sherlock_module.requests,
        "get",
        lambda *_a, **_k: SimpleNamespace(
            text=f'{{"tag_name": "v{sherlock_module.__version__}"}}'
        ),
    )
    monkeypatch.setattr(sherlock_module, "SitesInformation", FakeSites)
    monkeypatch.setattr(sherlock_module, "PlaywrightEngine", _engine("browser"))
    monkeypatch.setattr(sherlock_module, "HttpEngine", _engine("http"))
    monkeypatch.setattr(sherlock_module.SiftDB, "create", fake_db_create)
    monkeypatch.setattr(sherlock_module, "sherlock", fake_scan)

    await sherlock_module.main()

    assert built == []
    assert len(seen) == 1 and isinstance(seen[0], TieredEngines)


async def test_main_resumes_http_rows_only_where_http_is_still_proven(monkeypatch):
    """The auto resume rule, wired into main()."""
    sites = {name: _site(name) for name in ("proven", "unproven", "found")}
    calibrations = {"proven": _calibration(sites["proven"], at=datetime.now(UTC))}
    scanned: list[str] = []

    class FakeSites:
        def __init__(self, *_args, **_kwargs):
            self.items = [SimpleNamespace(name=n, information=i) for n, i in sites.items()]

        def __iter__(self):
            return iter(self.items)

        def remove_nsfw_sites(self, **_kwargs):
            pass

    stored = {
        "proven": {"transport": "http", "status": "Available", "error_context": None,
                   "site_url": "u", "status_code": 404},
        "unproven": {"transport": "http", "status": "Available", "error_context": None,
                     "site_url": "u", "status_code": 404},
        "found": {"transport": "http", "status": "Claimed", "error_context": None,
                  "site_url": "u", "status_code": 200},
    }

    class FakeDB:
        async def get_extraction_model_counts(self, _username):
            return {}

        async def get_saved_results(self, **_kwargs):
            return stored

        async def get_calibrations(self):
            return calibrations

        async def delete_calibration(self, _name):
            return False

        async def close(self):
            pass

    async def fake_db_create(_path):
        return FakeDB()

    async def fake_scan(**kwargs):
        scanned.extend(kwargs["site_data"])
        return {}

    monkeypatch.setattr(sys, "argv", ["sherlock", "--local", "--auto", "blue"])
    monkeypatch.setattr(
        sherlock_module.requests,
        "get",
        lambda *_a, **_k: SimpleNamespace(
            text=f'{{"tag_name": "v{sherlock_module.__version__}"}}'
        ),
    )
    monkeypatch.setattr(sherlock_module, "SitesInformation", FakeSites)
    monkeypatch.setattr(sherlock_module.SiftDB, "create", fake_db_create)
    monkeypatch.setattr(sherlock_module, "sherlock", fake_scan)

    await sherlock_module.main()

    assert scanned == ["unproven"]


# --------------------------------------------------------------------------
# The TUI runner
# --------------------------------------------------------------------------


class _Sites:
    def __init__(self, sites):
        self._sites = sites

    def __iter__(self):
        return iter(SimpleNamespace(name=n, information=i) for n, i in self._sites.items())

    def remove_nsfw_sites(self, do_not_remove):
        return None


async def test_the_tui_plan_resumes_by_the_auto_rule(monkeypatch):
    from sift_osint.database import SiftDB, default_database_path
    from sift_osint.tui import runner as runner_module

    sites = {name: _site(name) for name in ("proven", "unproven", "found", "rendered")}
    monkeypatch.setattr(runner_module, "SitesInformation", lambda **_kw: _Sites(sites))

    db = await SiftDB.create(str(default_database_path()))
    try:
        row = _calibration(sites["proven"], at=datetime.now(UTC))
        await db.save_calibration(site_name="proven", **{
            k: row[k] for k in ("tier", "reason", "detail", "known_user",
                                "calibrated_at", "manifest_fingerprint")
        })
        for name, status, transport in (
            ("proven", "Available", "http"),
            ("unproven", "Available", "http"),
            ("found", "Claimed", "http"),
            ("rendered", "Available", "browser"),
        ):
            await db.save_result(
                username="someone", site_name=name, site_url=f"https://{name}.test",
                status=status, transport=transport,
            )
    finally:
        await db.close()

    plan = await runner_module.build_scan_plan(
        username="someone", settings_values={"scan.transport": "auto"}
    )
    browser_plan = await runner_module.build_scan_plan(
        username="someone", settings_values={"scan.transport": "browser"}
    )

    assert set(plan.site_data) == {"unproven"}
    assert set(plan.calibrations) == {"proven"}
    # The browser rule re-checks every unconfirmed http row, proven or not.
    assert set(browser_plan.site_data) == {"proven", "unproven"}


async def test_the_tui_runs_auto_through_the_tiered_engine(monkeypatch):
    import sift_osint.sherlock as sherlock_mod
    from sift_osint.tui import runner as runner_module
    from sift_osint.tui.reporter import TuiReporter

    built: list[str] = []
    seen: list[object] = []

    def _engine(name):
        class Engine:
            fixed_transport = None if name == "browser" else "http"

            def __init__(self, **_kwargs):
                built.append(name)

            async def __aenter__(self):
                return self

            async def __aexit__(self, *_exc):
                return False

        return Engine

    async def scan_spy(**kwargs):
        seen.append(kwargs["engine"])
        return {}

    monkeypatch.setattr(runner_module, "HttpEngine", _engine("http"))
    monkeypatch.setattr(runner_module, "PlaywrightEngine", _engine("browser"))
    monkeypatch.setattr(
        runner_module, "SitesInformation", lambda **_kw: _Sites({"a": _site("a")})
    )
    monkeypatch.setattr(sherlock_mod, "sherlock", scan_spy)

    await runner_module.run_scan_session(
        username="someone", reporter=TuiReporter(), settings_values={}
    )

    assert len(seen) == 1 and isinstance(seen[0], TieredEngines)
    # Entering the wrapper started nothing; the scan decides what it needs.
    assert built == []
