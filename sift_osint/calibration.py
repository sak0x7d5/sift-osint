"""Prove, per site, which fetch method answers it correctly.

`sift-osint calibrate` asks every site two questions it already knows the
answer to: does a username the manifest lists as existing come back CLAIMED, and
does a random username that cannot exist come back ABSENT? A fetch method
("tier") is trusted for a site only when it gets both right, twice in a row with
two different random names. The cheapest tier that passes is recorded; a site no
tier passes is recorded as `unverified`, with a machine-readable reason.

Why both questions, and why twice:

- A CLAIMED known user alone proves nothing on a site that answers every name
  with the same page (`claimed_both`).
- The plain-HTTP tier can LIE confidently: Instagram, Scribd and Teespring
  decide a real account ABSENT without a browser. Only the known-user probe
  exposes that, which is why a cheap tier is never trusted on the absent
  control alone.
- Chromium and Wayback-archive rules flip between runs. One good round is not
  evidence of a working rule; two in a row is the minimum (`unstable`).

Every probe goes through the scan's own request building and judgement
(`build_site_probe`, `await_response`, `classify_response`), so a tier that
passes here passed on the exact question the scan asks.

Nothing here edits the manifest. When `known[0]` is dead but a later known user
works, that user is stored with the calibration instead.
"""

from __future__ import annotations

import asyncio
import hashlib
import json
import random
import re
import string
from argparse import ArgumentParser
from collections.abc import Callable, Mapping, Sequence
from contextlib import AsyncExitStack, aclosing
from dataclasses import dataclass, field
from datetime import UTC, datetime, timedelta
from enum import StrEnum
from typing import Any

from rich.console import Console

from sift_osint.ai_config import ai_config_path, load_settings_or_default
from sift_osint.database import SiftDB, default_database_path
from sift_osint.http_engine import HttpEngine, http_client_tag
from sift_osint.notify import TerminalReporter
from sift_osint.playwright_engine import PlaywrightEngine
from sift_osint.result import QueryStatus
from sift_osint.settings import resolve_value
from sift_osint.sherlock import (
    await_response,
    build_site_probe,
    classify_response,
    concurrency_check,
    proxy_check,
    timeout_check,
)
from sift_osint.sites import SitesInformation
from sift_osint.wmn_adapter import normalize_username

# A calibration older than this is re-tested. Not a user setting: sites change
# their pages on their own schedule, and a knob here would only let someone
# trust a stale answer for longer.
CALIBRATION_TTL = timedelta(days=14)

# How many consecutive clean rounds a tier needs. Two is the minimum that
# catches a rule which flips between runs.
STABILITY_ROUNDS = 2

ABSENT_PREFIX = "zq"
ABSENT_SUFFIX_LENGTH = 10

# A response with one of these statuses that the rule could not decide is a
# block, not a rule problem: the site refused to answer the question at all.
BLOCKING_STATUSES = frozenset({401, 403, 429, 503})

TIER_HTTP = "http"
TIER_BROWSER = "browser"
TIER_UNVERIFIED = "unverified"

# The tier-level reason a known user was decided ABSENT. Not a site-level
# reason: on its own it may be a cheap tier lying, and only becomes
# `absent_everywhere` when every tier tried says so.
TIER_REASON_ABSENT = "absent"

# Marks an ERROR verdict raised by calibration's own code rather than by the
# fetch: the scan's `await_response` labels never start with it.
PROBE_FAILED_PREFIX = "probe failed: "

# Every key of a site record that changes which request is made or how its
# answer is judged. A change to any of them makes a stored calibration stale.
# `known` and `username_claimed` are included because they decide which user
# calibration tested with: a manifest that adds a known user should get the
# chance to rescue a site whose only listed user had died.
FINGERPRINT_KEYS = (
    "url",
    "urlProbe",
    "urlProfile",
    "request_method",
    "request_payload",
    "headers",
    "strip_bad_char",
    "regexCheck",
    "detection",
    "known",
    "username_claimed",
)


class Verdict(StrEnum):
    """What one probe concluded."""

    CLAIMED = "claimed"
    ABSENT = "absent"
    UNDECIDED = "undecided"
    WAF = "waf"
    ERROR = "error"
    # The username fails the site's own `regexCheck`, so nothing was fetched.
    # The scan reports these as ILLEGAL; kept apart here for the same reason.
    ILLEGAL = "illegal"


class UnverifiedReason(StrEnum):
    """Why no tier earned a site. Stable strings: they are stored and emitted."""

    # WAF fingerprint, or an undecided response with a blocking status.
    BLOCKED = "blocked"
    # Every tier decided every known user ABSENT: a dead rule, or every listed
    # account gone. A probe cannot tell those apart.
    ABSENT_EVERYWHERE = "absent_everywhere"
    UNDECIDED = "undecided"
    NETWORK_ERROR = "network_error"
    # A tier passed one round and failed the next.
    UNSTABLE = "unstable"
    # The random absent name came back CLAIMED: the rule cannot discriminate.
    CLAIMED_BOTH = "claimed_both"


@dataclass(frozen=True, slots=True)
class ProbeVerdict:
    verdict: Verdict
    username: str
    reason: str | None = None
    http_status: int | None = None

    def as_dict(self) -> dict[str, Any]:
        return {
            "verdict": str(self.verdict),
            "username": self.username,
            "reason": self.reason,
            "http_status": self.http_status,
        }


@dataclass(slots=True)
class TierOutcome:
    tier: str
    passed: bool
    reason: str | None = None
    detail: str | None = None
    known_user: str | None = None
    probes: list[ProbeVerdict] = field(default_factory=list)

    def as_dict(self) -> dict[str, Any]:
        return {
            "passed": self.passed,
            "reason": self.reason,
            "detail": self.detail,
            "known_user": self.known_user,
            "probes": [probe.as_dict() for probe in self.probes],
        }


@dataclass(slots=True)
class SiteCalibration:
    site_name: str
    tier: str
    reason: str | None
    detail: str | None
    known_user: str | None
    known_primary: str | None
    calibrated_at: str
    manifest_fingerprint: str
    tiers: dict[str, TierOutcome] = field(default_factory=dict)

    @property
    def alternate_rescued(self) -> bool:
        """A later known user earned the site because the first did not answer."""
        return (
            self.tier != TIER_UNVERIFIED
            and self.known_user is not None
            and self.known_user != self.known_primary
        )

    def as_dict(self) -> dict[str, Any]:
        return {
            "site": self.site_name,
            "tier": self.tier,
            "reason": self.reason,
            "detail": self.detail,
            "known_user": self.known_user,
            "known_primary": self.known_primary,
            "alternate_rescued": self.alternate_rescued,
            "calibrated_at": self.calibrated_at,
            "manifest_fingerprint": self.manifest_fingerprint,
            "tiers": {name: outcome.as_dict() for name, outcome in self.tiers.items()},
        }


# --------------------------------------------------------------------------
# Pure helpers
# --------------------------------------------------------------------------


def manifest_fingerprint(
    net_info: Mapping[str, Any],
    *,
    http_client: str | None = None,
) -> str:
    """Hash the detection-relevant part of a site record.

    Canonical JSON (sorted keys, ASCII) so the same rule hashes the same on
    every machine and dict order never matters. A key that is absent hashes as
    null, which keeps an added `urlProbe` from colliding with the old rule.

    `http_client` (default: the client this process's `HttpEngine` uses) is
    part of what was proven: a calibration made with one HTTP client does not
    vouch for the other, so toggling the Rust client re-tests every site
    rather than routing it over a client that may be served a challenge page.
    httpx's tag is empty and adds nothing, so its fingerprints are unchanged.
    """
    relevant: dict[str, Any] = {key: net_info.get(key) for key in FINGERPRINT_KEYS}
    tag = http_client_tag() if http_client is None else http_client
    if tag:
        relevant["http_client"] = tag
    canonical = json.dumps(
        relevant, sort_keys=True, ensure_ascii=True, separators=(",", ":"),
        default=str,
    )
    return hashlib.sha256(canonical.encode("ascii")).hexdigest()


def is_calibration_fresh(
    row: Mapping[str, Any] | None,
    net_info: Mapping[str, Any],
    *,
    now: datetime | None = None,
    ttl: timedelta = CALIBRATION_TTL,
) -> bool:
    """Whether a stored calibration still vouches for this site record.

    Fresh means: the rule it tested is the rule in hand, and it was tested no
    longer than `ttl` ago. A timestamp that cannot be read, or one in the future,
    is stale -- re-testing costs a few requests, trusting a wrong answer costs a
    missed account.
    """
    if not row:
        return False
    if row.get("manifest_fingerprint") != manifest_fingerprint(net_info):
        return False
    try:
        calibrated_at = datetime.fromisoformat(str(row.get("calibrated_at")))
    except (TypeError, ValueError):
        return False
    if calibrated_at.tzinfo is None:
        calibrated_at = calibrated_at.replace(tzinfo=UTC)
    age = (now or datetime.now(UTC)) - calibrated_at
    return timedelta(0) <= age <= ttl


def known_usernames(net_info: Mapping[str, Any]) -> list[str]:
    """The manifest's known users in order, falling back to `username_claimed`."""
    seen: dict[str, None] = {}
    for name in net_info.get("known") or []:
        if isinstance(name, str) and name:
            seen.setdefault(name, None)
    if not seen:
        claimed = net_info.get("username_claimed")
        if isinstance(claimed, str) and claimed:
            seen[claimed] = None
    return list(seen)


_ABSENT_ALPHABETS = (
    string.ascii_lowercase + string.digits,
    string.ascii_lowercase,
    string.digits,
)
_ABSENT_ATTEMPTS_PER_ALPHABET = 32


def absent_username(
    rng: random.Random,
    regex_check: str | None = None,
    *,
    avoid: Sequence[str] = (),
) -> str | None:
    """A random username that cannot plausibly exist: 'zq' + 10 of [a-z0-9].

    Honours the site's `regexCheck`: a name the site would reject is never
    fetched by the scan, so it cannot serve as a negative control. Falls back to
    letters-only and digits-only suffixes for rules that forbid mixing them.
    Returns None when no candidate satisfies the rule -- raises `re.error` only
    if the rule itself does not compile, which the caller treats as a bad rule.
    """
    pattern = re.compile(regex_check) if regex_check else None
    for alphabet in _ABSENT_ALPHABETS:
        for _ in range(_ABSENT_ATTEMPTS_PER_ALPHABET):
            name = ABSENT_PREFIX + "".join(
                rng.choice(alphabet) for _ in range(ABSENT_SUFFIX_LENGTH)
            )
            if name in avoid:
                continue
            if pattern is None or pattern.search(name) is not None:
                return name
    return None


def _probe_class(probe: ProbeVerdict) -> str:
    """Collapse one probe into the reason vocabulary."""
    if probe.verdict is Verdict.ABSENT:
        return TIER_REASON_ABSENT
    if probe.verdict is Verdict.CLAIMED:
        return str(UnverifiedReason.CLAIMED_BOTH)
    if probe.verdict is Verdict.WAF:
        return str(UnverifiedReason.BLOCKED)
    if probe.verdict is Verdict.ERROR:
        # A probe that could not even be built (a malformed rule) failed before
        # the network was involved; calling that a network error would send
        # the reader looking at the wrong thing.
        if (probe.reason or "").startswith(PROBE_FAILED_PREFIX):
            return str(UnverifiedReason.UNDECIDED)
        return str(UnverifiedReason.NETWORK_ERROR)
    if probe.verdict is Verdict.UNDECIDED and probe.http_status in BLOCKING_STATUSES:
        return str(UnverifiedReason.BLOCKED)
    return str(UnverifiedReason.UNDECIDED)


def _known_failure_reason(probes: Sequence[ProbeVerdict]) -> str:
    """Why no known user came back CLAIMED on one tier.

    One class when every known user agrees. Mixed answers mean the rule does
    not behave the same way twice, so a block (the actionable cause) wins, and
    anything else is undecided.
    """
    classes = {_probe_class(probe) for probe in probes}
    if len(classes) == 1:
        return classes.pop()
    if str(UnverifiedReason.BLOCKED) in classes:
        return str(UnverifiedReason.BLOCKED)
    return str(UnverifiedReason.UNDECIDED)


def _describe(probe: ProbeVerdict) -> str:
    text = f"{probe.username!r} {probe.verdict}"
    if probe.http_status is not None:
        text = f"{text} (HTTP {probe.http_status})"
    if probe.reason:
        text = f"{text}: {probe.reason}"
    return text


def combine_tiers(
    http: TierOutcome,
    browser: TierOutcome | None,
) -> tuple[str, str | None, str | None, str | None]:
    """``(tier, reason, detail, known_user)`` for a site from its tier outcomes.

    The cheapest passing tier wins. With no pass, the reason is chosen so it
    points at the cause:

    - `unstable` if any tier passed once and then failed -- the rule works
      sometimes, which is a different repair from a rule that never works;
    - `claimed_both` if any tier saw the random name claimed;
    - `absent_everywhere` only if EVERY tier decided every known user absent
      (one tier alone saying so may be that tier lying);
    - otherwise the browser's reason, being the most capable tier, unless it
      was "absent" -- then the cheaper tier's.
    """
    if http.passed:
        return TIER_HTTP, None, http.detail, http.known_user
    if browser is not None and browser.passed:
        return TIER_BROWSER, None, browser.detail, browser.known_user

    tried = [outcome for outcome in (browser, http) if outcome is not None]
    detail = "; ".join(f"{outcome.tier}: {outcome.detail}" for outcome in reversed(tried))
    reasons = [outcome.reason for outcome in tried]

    if str(UnverifiedReason.UNSTABLE) in reasons:
        return TIER_UNVERIFIED, str(UnverifiedReason.UNSTABLE), detail, None
    if str(UnverifiedReason.CLAIMED_BOTH) in reasons:
        return TIER_UNVERIFIED, str(UnverifiedReason.CLAIMED_BOTH), detail, None
    if all(reason == TIER_REASON_ABSENT for reason in reasons):
        return TIER_UNVERIFIED, str(UnverifiedReason.ABSENT_EVERYWHERE), detail, None
    for reason in reasons:
        if reason != TIER_REASON_ABSENT:
            return TIER_UNVERIFIED, reason, detail, None
    return TIER_UNVERIFIED, str(UnverifiedReason.UNDECIDED), detail, None  # pragma: no cover


# --------------------------------------------------------------------------
# Probing
# --------------------------------------------------------------------------


async def probe(
    engine: Any,
    net_info: Mapping[str, Any],
    username: str,
    timeout: float,
    *,
    site_name: str = "",
) -> ProbeVerdict:
    """One probe of one site for one username, judged exactly as the scan would.

    Never raises except on cancellation: one malformed rule must not cost the
    run its other sites.
    """
    try:
        regex_check = net_info.get("regexCheck")
        if regex_check and re.search(regex_check, username) is None:
            return ProbeVerdict(
                Verdict.ILLEGAL, username, "username rejected by the site's regexCheck"
            )

        site_username = normalize_username(username, net_info.get("strip_bad_char"))
        _transport, coroutine = build_site_probe(
            engine=engine,
            net_info=net_info,
            site_username=site_username,
            timeout=timeout,
            wants_profile_body=False,
        )
        task = asyncio.ensure_future(coroutine)
        response, error_text, _exception_text = await await_response(task)
        status, _confidence, context = classify_response(
            site_name=site_name,
            detection_rule=net_info.get("detection"),
            response=response,
            error_text=error_text,
        )
    except asyncio.CancelledError:
        raise
    except Exception as error:
        return ProbeVerdict(
            Verdict.ERROR,
            username,
            f"{PROBE_FAILED_PREFIX}{type(error).__name__}: {error}",
        )

    http_status = getattr(response, "status", None) if response is not None else None
    if not isinstance(http_status, int):
        http_status = None

    if error_text is not None:
        return ProbeVerdict(Verdict.ERROR, username, error_text, http_status)
    if status is QueryStatus.CLAIMED:
        return ProbeVerdict(Verdict.CLAIMED, username, None, http_status)
    if status is QueryStatus.AVAILABLE:
        return ProbeVerdict(Verdict.ABSENT, username, None, http_status)
    if status is QueryStatus.WAF:
        return ProbeVerdict(Verdict.WAF, username, "WAF fingerprint matched", http_status)
    return ProbeVerdict(Verdict.UNDECIDED, username, context, http_status)


async def calibrate_tier(
    engine: Any,
    tier: str,
    site_name: str,
    net_info: Mapping[str, Any],
    timeout: float,
    rng: random.Random,
) -> TierOutcome:
    """Run the pass/fail test for one site on one tier.

    Round 1: known users in manifest order until one is CLAIMED, alongside the
    first random absent name. Rounds 2..STABILITY_ROUNDS: the user that worked
    and a fresh absent name, concurrently. Every round must be CLAIMED + ABSENT.
    Never raises except on cancellation.
    """
    outcome = TierOutcome(tier=tier, passed=False)
    try:
        return await _calibrate_tier(engine, outcome, site_name, net_info, timeout, rng)
    except asyncio.CancelledError:
        raise
    except Exception as error:
        outcome.passed = False
        outcome.reason = str(UnverifiedReason.UNDECIDED)
        outcome.detail = f"calibration failed: {type(error).__name__}: {error}"
        return outcome


async def _calibrate_tier(engine, outcome, site_name, net_info, timeout, rng):
    knowns = known_usernames(net_info)
    if not knowns:
        outcome.reason = str(UnverifiedReason.UNDECIDED)
        outcome.detail = "the manifest lists no known username"
        return outcome

    regex_check = net_info.get("regexCheck")
    used_absent: list[str] = []

    def next_absent() -> str | None:
        name = absent_username(rng, regex_check, avoid=used_absent)
        if name is not None:
            used_absent.append(name)
        return name

    def run(username: str) -> asyncio.Future[ProbeVerdict]:
        return asyncio.ensure_future(
            probe(engine, net_info, username, timeout, site_name=site_name)
        )

    first_absent = next_absent()
    if first_absent is None:
        outcome.reason = str(UnverifiedReason.UNDECIDED)
        outcome.detail = "no random username satisfies the site's regexCheck"
        return outcome

    absent_task = run(first_absent)
    known_probes: list[ProbeVerdict] = []
    working: str | None = None
    try:
        for username in knowns:
            result = await run(username)
            known_probes.append(result)
            outcome.probes.append(result)
            if result.verdict is Verdict.CLAIMED:
                working = username
                break
        absent_result = await absent_task
    finally:
        if not absent_task.done():
            absent_task.cancel()
            await asyncio.gather(absent_task, return_exceptions=True)
    outcome.probes.append(absent_result)

    if working is None:
        outcome.reason = _known_failure_reason(known_probes)
        outcome.detail = "no known user came back claimed: " + ", ".join(
            _describe(result) for result in known_probes
        )
        return outcome

    outcome.known_user = working
    if absent_result.verdict is not Verdict.ABSENT:
        outcome.reason = _probe_class(absent_result)
        outcome.detail = (
            f"known user {working!r} claimed, but the absent control "
            f"{_describe(absent_result)}"
        )
        return outcome

    for round_number in range(2, STABILITY_ROUNDS + 1):
        absent_name = next_absent()
        if absent_name is None:
            outcome.reason = str(UnverifiedReason.UNDECIDED)
            outcome.detail = "no second random username satisfies the site's regexCheck"
            return outcome
        known_result, absent_result = await asyncio.gather(
            run(working), run(absent_name)
        )
        outcome.probes.extend([known_result, absent_result])
        if (
            known_result.verdict is not Verdict.CLAIMED
            or absent_result.verdict is not Verdict.ABSENT
        ):
            outcome.reason = str(UnverifiedReason.UNSTABLE)
            outcome.detail = (
                f"passed round 1, then round {round_number} gave "
                f"{_describe(known_result)} and {_describe(absent_result)}"
            )
            return outcome

    outcome.passed = True
    outcome.detail = (
        f"known user {working!r} claimed and random names absent in "
        f"{STABILITY_ROUNDS} rounds"
    )
    return outcome


# --------------------------------------------------------------------------
# Running a calibration
# --------------------------------------------------------------------------


EngineFactory = Callable[[], Any]


@dataclass(slots=True)
class CalibrationRun:
    results: dict[str, SiteCalibration] = field(default_factory=dict)
    # Sites that needed the browser when it could not be started. Not stored:
    # an untested site must stay uncalibrated, not be recorded as unverified.
    not_calibrated: list[str] = field(default_factory=list)
    browser_error: str | None = None
    interrupted: bool = False


def _now_iso(clock: Callable[[], datetime]) -> str:
    return clock().astimezone(UTC).isoformat(timespec="seconds")


async def _run_tier_tasks(
    engine: Any,
    tier: str,
    sites: Mapping[str, Mapping[str, Any]],
    timeout: float,
    rng: random.Random,
):
    """Yield ``(site_name, TierOutcome)`` as each site finishes on one tier."""
    tasks = {
        asyncio.ensure_future(
            calibrate_tier(engine, tier, name, net_info, timeout, rng)
        ): name
        for name, net_info in sites.items()
    }
    try:
        async for finished in asyncio.as_completed(tasks):
            yield tasks[finished], await finished
    finally:
        for task in tasks:
            if not task.done():
                task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)


async def calibrate_sites(
    site_data: Mapping[str, Mapping[str, Any]],
    *,
    db: SiftDB,
    reporter: TerminalReporter,
    http_engine_factory: EngineFactory,
    browser_engine_factory: EngineFactory,
    timeout: float,
    rng: random.Random | None = None,
    clock: Callable[[], datetime] = lambda: datetime.now(UTC),
    run: CalibrationRun | None = None,
) -> CalibrationRun:
    """Calibrate every site in `site_data`, cheapest tier first.

    Every site is tried on plain HTTP. Only the ones that fail are escalated to
    the browser, and Chromium is started only if there is at least one. Each
    site's result is written the moment it is final, so an interrupted run keeps
    everything decided before the interruption.

    Pass a `run` to keep the partial results if this is cancelled.
    """
    rng = rng or random.SystemRandom()
    run = run if run is not None else CalibrationRun()

    async def finish(name: str, http: TierOutcome, browser: TierOutcome | None) -> None:
        net_info = site_data[name]
        tier, reason, detail, known_user = combine_tiers(http, browser)
        knowns = known_usernames(net_info)
        result = SiteCalibration(
            site_name=name,
            tier=tier,
            reason=reason,
            detail=detail,
            known_user=known_user,
            known_primary=knowns[0] if knowns else None,
            calibrated_at=_now_iso(clock),
            manifest_fingerprint=manifest_fingerprint(net_info),
            tiers={http.tier: http, **({browser.tier: browser} if browser else {})},
        )
        await db.save_calibration(
            site_name=name,
            tier=tier,
            reason=reason,
            detail=detail,
            known_user=known_user,
            calibrated_at=result.calibrated_at,
            manifest_fingerprint=result.manifest_fingerprint,
        )
        run.results[name] = result
        _report_site(reporter, result)

    escalate: dict[str, TierOutcome] = {}
    reporter.active(f"Calibrating {len(site_data)} sites over plain HTTP")
    # aclosing: `async for` does not close a generator it leaves early, so a
    # failure in the loop body would otherwise leave every site task running.
    async with (
        http_engine_factory() as http_engine,
        aclosing(_run_tier_tasks(http_engine, TIER_HTTP, site_data, timeout, rng)) as stream,
    ):
        async for name, outcome in stream:
            if outcome.passed:
                await finish(name, outcome, None)
            else:
                escalate[name] = outcome

    if not escalate:
        return run

    reporter.active(
        f"Escalating {len(escalate)} sites to the browser",
        detail="plain HTTP could not prove them",
    )
    async with AsyncExitStack() as stack:
        try:
            browser_engine = await stack.enter_async_context(browser_engine_factory())
        except Exception as error:
            run.browser_error = f"{type(error).__name__}: {error}"
            run.not_calibrated = sorted(escalate, key=str.lower)
            reporter.failure(
                "The browser could not be started; sites that need it were not calibrated",
                detail=run.browser_error,
            )
            return run

        stream = await stack.enter_async_context(aclosing(_run_tier_tasks(
            browser_engine,
            TIER_BROWSER,
            {name: site_data[name] for name in escalate},
            timeout,
            rng,
        )))
        async for name, outcome in stream:
            await finish(name, escalate[name], outcome)

    return run


# --------------------------------------------------------------------------
# Reporting
# --------------------------------------------------------------------------


def _report_site(reporter: TerminalReporter, result: SiteCalibration) -> None:
    # The reporter builds Text(), so manifest-derived names cannot be read as
    # Rich markup.
    if result.tier == TIER_UNVERIFIED:
        reporter.warning(f"{result.site_name}: unverified", detail=result.reason)
        reporter.debug(f"{result.site_name}: {result.detail}")
        return
    detail = f"known user {result.known_user}"
    if result.alternate_rescued:
        detail = f"{detail}; {result.known_primary} did not answer"
    reporter.success(f"{result.site_name}: {result.tier}", detail=detail)


def summarize(run: CalibrationRun) -> dict[str, Any]:
    """The RULE HEALTH figures, as plain data for both output surfaces."""
    results = sorted(run.results.values(), key=lambda item: item.site_name.lower())
    counts = {TIER_HTTP: 0, TIER_BROWSER: 0, TIER_UNVERIFIED: 0}
    unverified: dict[str, list[str]] = {}
    alternates = []
    for result in results:
        counts[result.tier] = counts.get(result.tier, 0) + 1
        if result.tier == TIER_UNVERIFIED:
            unverified.setdefault(result.reason or "undecided", []).append(result.site_name)
        elif result.alternate_rescued:
            alternates.append(
                {
                    "site": result.site_name,
                    "known_primary": result.known_primary,
                    "known_user": result.known_user,
                }
            )
    return {
        "calibrated": len(results),
        "counts": counts,
        "unverified_by_reason": {reason: len(names) for reason, names in unverified.items()},
        "unverified": unverified,
        "alternate_known_user": alternates,
        "not_calibrated": list(run.not_calibrated),
        "browser_error": run.browser_error,
        "interrupted": run.interrupted,
    }


def report_rule_health(reporter: TerminalReporter, run: CalibrationRun) -> None:
    summary = summarize(run)
    counts = summary["counts"]
    reporter.info(
        "RULE HEALTH",
        detail=f"{summary['calibrated']} sites calibrated"
        + ("; interrupted, results so far kept" if run.interrupted else ""),
    )
    reporter.info(
        f"http {counts[TIER_HTTP]} · browser {counts[TIER_BROWSER]} · "
        f"unverified {counts[TIER_UNVERIFIED]}"
    )
    for reason in UnverifiedReason:
        names = summary["unverified"].get(str(reason))
        if names:
            reporter.warning(f"unverified, {reason}: {len(names)}")
            reporter.hint(", ".join(names))
    if summary["alternate_known_user"]:
        reporter.info(
            f"{len(summary['alternate_known_user'])} sites passed only with a later "
            "known user (the first listed did not answer)"
        )
        reporter.hint(
            ", ".join(
                f"{entry['site']} ({entry['known_user']} instead of {entry['known_primary']})"
                for entry in summary["alternate_known_user"]
            )
        )
    if summary["not_calibrated"]:
        reporter.warning(
            f"{len(summary['not_calibrated'])} sites not calibrated: the browser "
            "was unavailable"
        )
        reporter.hint(", ".join(summary["not_calibrated"]))


def as_json(run: CalibrationRun) -> str:
    payload = summarize(run)
    payload["sites"] = [
        result.as_dict()
        for result in sorted(run.results.values(), key=lambda item: item.site_name.lower())
    ]
    # ensure_ascii for the reason `show --json` sets it: redirected stdout on
    # Windows is cp1252, and site names and known users are not all in it.
    return json.dumps(payload, ensure_ascii=True, indent=2, sort_keys=True)


# --------------------------------------------------------------------------
# Command
# --------------------------------------------------------------------------


DEFAULT_CALIBRATION_TIMEOUT_S = 30


def build_calibrate_parser() -> ArgumentParser:
    parser = ArgumentParser(
        prog="sift-osint calibrate",
        description=(
            "Test every site rule against ground truth: a username the manifest "
            "lists as existing must be found, and a random one must not, twice in "
            "a row. Records the cheapest fetch method that passes for each site "
            "(plain HTTP, else the browser) and reports which rules are broken. "
            "Writes only the calibration table, never scan results."
        ),
    )
    parser.add_argument(
        "--site",
        action="append",
        metavar="SITE_NAME",
        dest="site_list",
        default=[],
        help="Calibrate only the named site. Repeat for more than one.",
    )
    parser.add_argument(
        "--concurrency",
        type=concurrency_check,
        default=None,
        help="Requests in flight at once (Default: the scan setting).",
    )
    parser.add_argument(
        "--timeout",
        type=timeout_check,
        default=DEFAULT_CALIBRATION_TIMEOUT_S,
        help=(
            "Seconds to wait for each request "
            f"(Default: {DEFAULT_CALIBRATION_TIMEOUT_S})."
        ),
    )
    parser.add_argument(
        "--nsfw",
        action="store_true",
        default=None,
        help="Include NSFW sites (Default: the scan setting).",
    )
    parser.add_argument(
        "--json",
        action="store_true",
        dest="as_json",
        default=False,
        help=(
            "Emit machine-readable JSON on stdout. Progress still goes to stderr."
        ),
    )
    parser.add_argument(
        "--verbose",
        "-v",
        action="store_true",
        default=False,
        help="Show why each unverified site failed.",
    )
    parser.add_argument(
        "--no-color",
        action="store_true",
        default=False,
        help="Don't color terminal output.",
    )
    return parser


def select_sites(
    site_data_all: Mapping[str, Mapping[str, Any]],
    requested: Sequence[str],
) -> tuple[dict[str, Mapping[str, Any]], list[str]]:
    """Narrow to `--site` names, case-insensitively like the scan's `--site`."""
    if not requested:
        return dict(site_data_all), []
    selected: dict[str, Mapping[str, Any]] = {}
    missing: list[str] = []
    for wanted in requested:
        matches = [name for name in site_data_all if name.lower() == wanted.lower()]
        if not matches:
            missing.append(wanted)
        for name in matches:
            selected[name] = site_data_all[name]
    return selected, missing


async def run_calibrate(
    argv: Sequence[str],
    *,
    http_engine_factory: EngineFactory | None = None,
    browser_engine_factory: EngineFactory | None = None,
    site_data: Mapping[str, Mapping[str, Any]] | None = None,
    rng: random.Random | None = None,
) -> int:
    """Entry point for `sift-osint calibrate`. Factories exist for tests."""
    parser = build_calibrate_parser()
    args = parser.parse_args(list(argv))

    # With --json, stdout carries only the JSON, so progress goes to stderr.
    console = (
        Console(stderr=True, highlight=False, no_color=args.no_color)
        if args.as_json
        else None
    )
    reporter = TerminalReporter(
        no_color=args.no_color, verbose=args.verbose, console=console
    )

    stored, stored_error = load_settings_or_default()
    if stored_error:
        reporter.warning("Saved settings could not be read; using defaults", detail=stored_error)
    scan_defaults = type(stored.scan)()
    concurrency = resolve_value(
        flag=args.concurrency, config=stored.scan.concurrency, default=scan_defaults.concurrency
    )
    nsfw = resolve_value(flag=args.nsfw, config=stored.scan.nsfw, default=scan_defaults.nsfw)
    proxy = resolve_value(flag=None, config=stored.scan.proxy, default=scan_defaults.proxy)
    reporter.settings_from_config(
        {
            name: resolved.value
            for name, resolved in (
                ("concurrency", concurrency),
                ("nsfw sites", nsfw),
                ("proxy", proxy),
            )
            if resolved.source == "config"
        },
        config_path=ai_config_path(),
    )

    scan_proxy: str | None = None
    if proxy.value is not None:
        try:
            scan_proxy = proxy_check(proxy.value)
        except Exception as error:
            reporter.fatal(str(error))
            return 2

    if site_data is None:
        try:
            sites = SitesInformation()
        except Exception as error:
            reporter.fatal("Unable to load site definitions", detail=type(error).__name__)
            return 1
        if not nsfw.value:
            sites.remove_nsfw_sites(do_not_remove=args.site_list)
        site_data = {site.name: site.information for site in sites}

    selected, missing = select_sites(site_data, args.site_list)
    if missing:
        reporter.warning(
            f"Requested sites were not found: {', '.join(repr(name) for name in missing)}"
        )
    if not selected:
        reporter.fatal("None of the requested sites are available")
        return 1

    if http_engine_factory is None:
        def http_engine_factory():
            return HttpEngine(concurrency=concurrency.value, proxy=scan_proxy)
    if browser_engine_factory is None:
        def browser_engine_factory():
            return PlaywrightEngine(
                concurrency=concurrency.value,
                headless=True,
                proxy={"server": scan_proxy} if scan_proxy else None,
                status_callback=reporter.browser_status,
            )

    database_path = default_database_path()
    reporter.debug(f"Using database at {database_path}")
    db = await SiftDB.create(str(database_path))
    run = CalibrationRun()
    try:
        await calibrate_sites(
            selected,
            db=db,
            reporter=reporter,
            http_engine_factory=http_engine_factory,
            browser_engine_factory=browser_engine_factory,
            timeout=args.timeout,
            rng=rng,
            run=run,
        )
    except (asyncio.CancelledError, KeyboardInterrupt):
        run.interrupted = True
    finally:
        await db.close()

    if args.as_json:
        # Plain print, never reporter.raw(): Rich word-wraps to terminal width
        # and would break a long string across lines, producing invalid JSON.
        print(as_json(run))
    else:
        report_rule_health(reporter, run)
    reporter.close()

    if run.interrupted:
        # Same exit code as an interrupted scan. Every site decided before the
        # interruption is already in the database.
        return 130
    return 0


__all__ = [
    "CALIBRATION_TTL",
    "STABILITY_ROUNDS",
    "CalibrationRun",
    "ProbeVerdict",
    "SiteCalibration",
    "TierOutcome",
    "UnverifiedReason",
    "Verdict",
    "absent_username",
    "calibrate_sites",
    "calibrate_tier",
    "combine_tiers",
    "is_calibration_fresh",
    "known_usernames",
    "manifest_fingerprint",
    "probe",
    "run_calibrate",
    "summarize",
]
