"""Stall handling: short first attempt, one full-budget retry, slowest-first order.

Hermetic -- fake fetch callables and the in-memory `db` fixture; no network.
"""

import httpx
import pytest
from playwright.async_api import Error as PlaywrightError

from sift_osint import sherlock
from sift_osint.sherlock import (
    FIRST_ATTEMPT_TIMEOUT_S,
    _fetch_with_retry,
    _is_timeout,
    _slowest_first,
)

FULL_MS = 60_000
FIRST_MS = FIRST_ATTEMPT_TIMEOUT_S * 1000


class ScriptedFetch:
    """Returns or raises each scripted outcome in turn, recording timeouts used."""

    def __init__(self, *outcomes):
        self.outcomes = list(outcomes)
        self.timeouts: list[int] = []

    async def __call__(self, **kwargs):
        self.timeouts.append(kwargs["timeout"])
        outcome = self.outcomes.pop(0)
        if isinstance(outcome, BaseException):
            raise outcome
        return outcome


def test_timeout_detection_matches_both_engines():
    assert _is_timeout(httpx.ReadTimeout("slow"))
    assert _is_timeout(PlaywrightError("Page.goto: Timeout 25000ms exceeded."))
    assert not _is_timeout(httpx.ConnectError("getaddrinfo failed"))
    assert not _is_timeout(PlaywrightError("net::ERR_NAME_NOT_RESOLVED"))
    assert not _is_timeout(ValueError("timeout"))


async def test_timeout_is_retried_once_at_the_full_budget():
    fetch = ScriptedFetch(httpx.ReadTimeout("stalled"), "answer")

    result = await _fetch_with_retry(fetch, {"url": "u", "timeout": FULL_MS})

    assert result == "answer"
    assert fetch.timeouts == [FIRST_MS, FULL_MS]


async def test_second_timeout_is_raised_not_swallowed():
    fetch = ScriptedFetch(httpx.ReadTimeout("one"), httpx.ReadTimeout("two"))

    with pytest.raises(httpx.ReadTimeout, match="two"):
        await _fetch_with_retry(fetch, {"url": "u", "timeout": FULL_MS})

    assert len(fetch.timeouts) == 2


async def test_non_timeout_failure_is_not_retried():
    fetch = ScriptedFetch(httpx.ConnectError("getaddrinfo failed"), "never")

    with pytest.raises(httpx.ConnectError):
        await _fetch_with_retry(fetch, {"url": "u", "timeout": FULL_MS})

    assert fetch.timeouts == [FIRST_MS]


async def test_success_costs_one_short_attempt():
    fetch = ScriptedFetch("answer")

    assert await _fetch_with_retry(fetch, {"url": "u", "timeout": FULL_MS}) == "answer"
    assert fetch.timeouts == [FIRST_MS]


@pytest.mark.parametrize("budget_ms", [FIRST_MS, FIRST_MS - 5000, 1000])
async def test_nothing_to_shorten_when_timeout_is_already_short(budget_ms):
    fetch = ScriptedFetch(httpx.ReadTimeout("stalled"), "never")

    with pytest.raises(httpx.ReadTimeout):
        await _fetch_with_retry(fetch, {"url": "u", "timeout": budget_ms})

    assert fetch.timeouts == [budget_ms]


def test_slowest_first_orders_by_history_and_is_stable_without_it():
    sites = {"fast": {}, "unknown_a": {}, "slow": {}, "unknown_b": {}, "mid": {}}
    latencies = {"fast": 0.3, "slow": 40.0, "mid": 5.0}

    ordered = [name for name, _ in _slowest_first(sites, latencies)]

    assert ordered[:3] == ["slow", "mid", "fast"]
    assert ordered[3:] == ["unknown_a", "unknown_b"]
    assert len(ordered) == len(sites)


async def test_site_latencies_pool_usernames_and_count_timeouts_at_the_budget(db):
    await db.save_result("a", "Steady", status="Claimed", query_time_ms=1.0)
    await db.save_result("b", "Steady", status="Claimed", query_time_ms=3.0)
    await db.save_result(
        "a", "Dead", status="Unknown", query_time_ms=None, error_context="Timeout Error"
    )
    await db.save_result(
        "a", "Broken", status="Unknown", query_time_ms=None, error_context="DNS Error"
    )

    latencies = await db.get_site_latencies(60)

    assert latencies["Steady"] == pytest.approx(2.0)
    assert latencies["Dead"] == pytest.approx(60.0)
    # No elapsed time and not a timeout: nothing to learn, so not listed.
    assert "Broken" not in latencies


@pytest.mark.parametrize("using_browser", [True, False])
@pytest.mark.parametrize("transport", ["browser", "http", "api", None])
def test_timed_out_rows_are_rechecked_on_resume(using_browser, transport):
    row = {
        "status": "Unknown",
        "error_context": "Timeout Error",
        "transport": transport,
    }

    assert sherlock.is_resumable(row, using_browser=using_browser) is False


def test_other_unknown_rows_keep_their_existing_resume_behaviour():
    row = {"status": "Unknown", "error_context": "DNS Error", "transport": "browser"}

    assert sherlock.is_resumable(row, using_browser=True) is True
