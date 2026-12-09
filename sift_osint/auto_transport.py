"""The `auto` transport: each site fetched by the cheapest method proven for it.

`sift-osint calibrate` records, per site, which fetch method answered it
correctly (a known account CLAIMED, a random name ABSENT, twice). This module is
the scan's side of that: it routes a site to plain HTTP only while that proof is
current, and to the browser in every other case -- a site calibrated `browser`,
`unverified`, never calibrated, calibrated too long ago, or calibrated against a
rule that has since changed. An install that never ran `calibrate` therefore
scans exactly like `--webbrowser`.

Proof goes stale between calibrations, so an HTTP-routed site is watched while
it is scanned:

- **Escalation.** An HTTP answer that decided nothing (undecided, a WAF page, an
  error or a timeout) is not an answer. The site is refetched in the browser and
  the browser's answer is the one recorded.
- **Canary.** Alongside the real username, the site's calibrated known user is
  probed over HTTP. Still CLAIMED: the method still works, the real answer
  stands. Now ABSENT: the cheap method is lying again (the Instagram failure),
  so the real username is refetched in the browser and the site's calibration
  is deleted, which routes it to the browser until `calibrate` retests it.
  Anything else: the canary could not tell, so this one scan uses the browser
  and the calibration is left alone.

Every row records the transport that ACTUALLY produced its answer, so a row
fetched over HTTP says "http" and one the browser re-answered says "browser"
(or "api"), exactly as the explicit modes record them.

Both engines are started lazily: plain HTTP only if some site routes there, the
browser only if some site routes there or an escalation needs it. A scan whose
every site is calibrated `http` and answers cleanly never starts Chromium.
"""

from __future__ import annotations

import asyncio
from collections.abc import Awaitable, Callable, Mapping
from contextlib import AsyncExitStack
from dataclasses import dataclass, field
from datetime import datetime
from enum import StrEnum
from typing import Any, Self

from sift_osint.calibration import (
    TIER_BROWSER,
    TIER_HTTP,
    Verdict,
    is_calibration_fresh,
    probe,
)
from sift_osint.result import QueryStatus
from sift_osint.sherlock import (
    await_response,
    build_site_probe,
    classify_response,
)
from sift_osint.wmn_adapter import normalize_username

EngineFactory = Callable[[], Any]


class RouteReason(StrEnum):
    """Why a site went where it went. Only CALIBRATED_HTTP goes to plain HTTP."""

    CALIBRATED_HTTP = "calibrated_http"
    CALIBRATED_BROWSER = "calibrated_browser"
    UNVERIFIED = "unverified"
    UNCALIBRATED = "uncalibrated"
    # A row exists but no longer vouches for the site: older than the TTL, an
    # unreadable timestamp, or a manifest rule that changed since it was tested.
    STALE = "stale"


def route_for(
    row: Mapping[str, Any] | None,
    net_info: Mapping[str, Any],
    *,
    now: datetime | None = None,
) -> RouteReason:
    """Route one site from its stored calibration row (or the lack of one)."""
    if not row:
        return RouteReason.UNCALIBRATED
    if not is_calibration_fresh(row, net_info, now=now):
        return RouteReason.STALE
    tier = row.get("tier")
    if tier == TIER_HTTP:
        return RouteReason.CALIBRATED_HTTP
    if tier == TIER_BROWSER:
        return RouteReason.CALIBRATED_BROWSER
    # `unverified`, or a tier name this build does not know. Neither is proof
    # that the cheap method works, so neither earns it.
    return RouteReason.UNVERIFIED


def http_routed_sites(
    calibrations: Mapping[str, Mapping[str, Any]],
    site_data: Mapping[str, Mapping[str, Any]],
    *,
    now: datetime | None = None,
) -> set[str]:
    """The sites in `site_data` that `auto` would fetch over plain HTTP now."""
    return {
        name
        for name, net_info in site_data.items()
        if route_for(calibrations.get(name), net_info, now=now)
        is RouteReason.CALIBRATED_HTTP
    }


class EscalationReason(StrEnum):
    # The HTTP answer to the real username decided nothing.
    UNUSABLE = "unusable"
    # The canary could not confirm the known user either way.
    CANARY_INCONCLUSIVE = "canary_inconclusive"
    # The canary decided the known user ABSENT: the cheap method lies again.
    CANARY_ABSENT = "canary_absent"


@dataclass(slots=True)
class AutoScanStats:
    """What `auto` did during one `sherlock()` call, for the summary line."""

    routed_http: int = 0
    routed_browser: int = 0
    calibrated_browser: int = 0
    unverified: int = 0
    uncalibrated: int = 0
    stale: int = 0
    # Sites that started on HTTP and were answered by the browser instead.
    escalated: int = 0
    escalated_unusable: int = 0
    escalated_canary: int = 0
    # Sites whose canary read the known user ABSENT; their calibration is gone.
    demoted: list[str] = field(default_factory=list)
    # Escalations that could not happen because the browser would not start.
    # Those sites keep their HTTP answer, as `--no-webbrowser` would have.
    escalation_failed: int = 0
    browser_error: str | None = None

    def count(self, reason: RouteReason) -> None:
        if reason is RouteReason.CALIBRATED_HTTP:
            self.routed_http += 1
            return
        self.routed_browser += 1
        if reason is RouteReason.CALIBRATED_BROWSER:
            self.calibrated_browser += 1
        elif reason is RouteReason.UNVERIFIED:
            self.unverified += 1
        elif reason is RouteReason.UNCALIBRATED:
            self.uncalibrated += 1
        elif reason is RouteReason.STALE:
            self.stale += 1


@dataclass(slots=True)
class SiteRoute:
    """The transport a site's answer came from. Updated if it escalates."""

    reason: RouteReason
    transport: str
    escalated: EscalationReason | None = None


_USABLE = frozenset({QueryStatus.CLAIMED, QueryStatus.AVAILABLE})


class TieredEngines:
    """Both engines behind one object, choosing per site from calibration.

    `sherlock()` recognises it by `is_tiered` and asks it for each site's probe
    instead of calling `build_site_probe` on one engine. It is an async context
    manager like the engines it wraps; entering it starts neither of them.
    """

    is_tiered = True
    # Never read by `build_site_probe`, which only ever sees the wrapped
    # engines. Present so code that inspects an engine's transport sees "the
    # transport is decided per site", which is the truth.
    fixed_transport = None

    def __init__(
        self,
        *,
        http_engine_factory: EngineFactory,
        browser_engine_factory: EngineFactory,
        calibrations: Mapping[str, Mapping[str, Any]],
        invalidate: Callable[[str], Awaitable[Any]] | None = None,
        clock: Callable[[], datetime] | None = None,
    ) -> None:
        self._http_factory = http_engine_factory
        self._browser_factory = browser_engine_factory
        # A private copy: a demotion removes the site here as well as in the
        # database, so a later username in the same run routes it to the browser.
        self.calibrations: dict[str, Mapping[str, Any]] = dict(calibrations)
        self._invalidate = invalidate
        self._clock = clock
        self._stack: AsyncExitStack | None = None
        self._http: Any = None
        self._browser: Any = None
        self._browser_failure: BaseException | None = None
        self._http_lock = asyncio.Lock()
        self._browser_lock = asyncio.Lock()
        self.stats = AutoScanStats()
        # Every started engine, in start order; for tests and diagnostics.
        self.started: list[str] = []

    async def __aenter__(self) -> Self:
        self._stack = AsyncExitStack()
        await self._stack.__aenter__()
        return self

    async def __aexit__(self, exc_type, exc, tb) -> bool:
        stack, self._stack = self._stack, None
        self._http = None
        self._browser = None
        if stack is None:
            return False
        # The stack exits every engine it entered, newest first, and keeps
        # going when one of them fails -- the same both-closers guarantee as
        # `_close_ai_service_and_db`. The exception is passed through so each
        # engine's cancellation callback still fires on an interrupted scan.
        await stack.__aexit__(exc_type, exc, tb)
        return False

    @property
    def browser_started(self) -> bool:
        return self._browser is not None

    @property
    def http_started(self) -> bool:
        return self._http is not None

    def _now(self) -> datetime | None:
        return self._clock() if self._clock is not None else None

    def route(self, site_name: str, net_info: Mapping[str, Any]) -> RouteReason:
        return route_for(self.calibrations.get(site_name), net_info, now=self._now())

    def http_routed(self, site_data: Mapping[str, Mapping[str, Any]]) -> set[str]:
        return http_routed_sites(self.calibrations, site_data, now=self._now())

    async def http(self) -> Any:
        async with self._http_lock:
            if self._http is None:
                if self._stack is None:
                    raise RuntimeError("TieredEngines used outside its context manager")
                self._http = await self._stack.enter_async_context(self._http_factory())
                self.started.append("http")
            return self._http

    async def browser(self) -> Any:
        """Start the browser once. A failed start is remembered and re-raised."""
        async with self._browser_lock:
            if self._browser is not None:
                return self._browser
            if self._browser_failure is not None:
                raise self._browser_failure
            if self._stack is None:
                raise RuntimeError("TieredEngines used outside its context manager")
            try:
                self._browser = await self._stack.enter_async_context(
                    self._browser_factory()
                )
            except Exception as error:
                self._browser_failure = error
                raise
            self.started.append("browser")
            return self._browser

    async def prepare_scan(
        self,
        site_data: Mapping[str, Mapping[str, Any]],
    ) -> dict[str, RouteReason]:
        """Route every site of one scan and start the engines it needs.

        Called by `sherlock()` before any site task exists, with the sites it
        is about to fetch. The browser is started HERE when any site routes to
        it, so a browser that cannot start fails the scan up front with the
        same `BrowserUnavailable` -- and the same advice -- as `--webbrowser`,
        rather than as one inconclusive row per site. Escalations later in the
        scan start it on demand.
        """
        self.stats = AutoScanStats()
        routes = {name: self.route(name, info) for name, info in site_data.items()}
        for reason in routes.values():
            self.stats.count(reason)
        if any(reason is RouteReason.CALIBRATED_HTTP for reason in routes.values()):
            await self.http()
        if any(reason is not RouteReason.CALIBRATED_HTTP for reason in routes.values()):
            await self.browser()
        return routes

    def site_probe(
        self,
        *,
        site_name: str,
        net_info: Mapping[str, Any],
        site_username: str,
        timeout: int,
        wants_profile_body: bool,
        route: RouteReason | None = None,
    ) -> tuple[SiteRoute, Awaitable[Any]]:
        """``(route, coroutine)`` for one site, shaped like `build_site_probe`.

        The coroutine resolves to the response the consumer judges, or raises
        what the fetch raised, so `await_response` handles it unchanged. The
        transport that produced it is on `route.transport` once it is done.
        """
        reason = route if route is not None else self.route(site_name, net_info)
        if reason is RouteReason.CALIBRATED_HTTP:
            site_route = SiteRoute(reason=reason, transport="http")
            calibration = self.calibrations.get(site_name) or {}
            return site_route, self._http_first(
                site_route,
                site_name=site_name,
                net_info=net_info,
                site_username=site_username,
                timeout=timeout,
                wants_profile_body=wants_profile_body,
                known_user=calibration.get("known_user"),
            )
        site_route = SiteRoute(reason=reason, transport="browser")
        return site_route, self._on_browser(
            site_route,
            net_info=net_info,
            site_username=site_username,
            timeout=timeout,
            wants_profile_body=wants_profile_body,
        )

    async def _on_browser(self, site_route, *, net_info, site_username, timeout,
                          wants_profile_body):
        engine = await self.browser()
        transport, coroutine = build_site_probe(
            engine=engine,
            net_info=net_info,
            site_username=site_username,
            timeout=timeout,
            wants_profile_body=wants_profile_body,
        )
        site_route.transport = transport
        return await coroutine

    async def _canary(self, engine, net_info, known_user, timeout, site_name):
        """The known user over HTTP. Any failure is "could not tell", never fatal."""
        try:
            result = await probe(engine, net_info, known_user, timeout, site_name=site_name)
        except asyncio.CancelledError:
            raise
        except Exception:
            return Verdict.ERROR
        return result.verdict

    async def _demote(self, site_name: str) -> None:
        self.calibrations.pop(site_name, None)
        self.stats.demoted.append(site_name)
        if self._invalidate is None:
            return
        try:
            await self._invalidate(site_name)
        except asyncio.CancelledError:
            raise
        except Exception:
            # The in-memory copy is already gone, so this run routes the site to
            # the browser regardless. A database that refused the delete costs
            # the NEXT run one more canary, not this run its scan.
            pass

    async def _http_first(self, site_route, *, site_name, net_info, site_username,
                          timeout, wants_profile_body, known_user):
        http_engine = await self.http()
        _transport, real_coroutine = build_site_probe(
            engine=http_engine,
            net_info=net_info,
            site_username=site_username,
            timeout=timeout,
            wants_profile_body=wants_profile_body,
        )
        real = asyncio.ensure_future(real_coroutine)

        canary: asyncio.Future | None = None
        if known_user and normalize_username(
            known_user, net_info.get("strip_bad_char")
        ) != site_username:
            canary = asyncio.ensure_future(
                self._canary(http_engine, net_info, known_user, timeout, site_name)
            )

        try:
            response, error_text, _exception_text = await await_response(real)
            try:
                status, _confidence, _context = classify_response(
                    site_name=site_name,
                    detection_rule=net_info.get("detection"),
                    response=response,
                    error_text=error_text,
                )
            except Exception:
                status = QueryStatus.UNKNOWN
            canary_verdict = await canary if canary is not None else None
        finally:
            for future in (real, canary):
                if future is not None and not future.done():
                    future.cancel()
            pending = [future for future in (real, canary) if future is not None]
            await asyncio.gather(*pending, return_exceptions=True)

        escalate: EscalationReason | None = None
        if canary_verdict is Verdict.ABSENT:
            await self._demote(site_name)
            escalate = EscalationReason.CANARY_ABSENT
        elif status not in _USABLE:
            escalate = EscalationReason.UNUSABLE
        elif canary_verdict is not None and canary_verdict is not Verdict.CLAIMED:
            escalate = EscalationReason.CANARY_INCONCLUSIVE

        if escalate is None:
            # `await real` returns the response, or re-raises the fetch's own
            # exception for `await_response` to label -- the same object the
            # explicit http mode would have handed the consumer.
            return await real

        try:
            browser_engine = await self.browser()
        except Exception as error:
            self.stats.escalation_failed += 1
            if self.stats.browser_error is None:
                self.stats.browser_error = f"{type(error).__name__}: {error}"
            return await real

        self.stats.escalated += 1
        if escalate is EscalationReason.UNUSABLE:
            self.stats.escalated_unusable += 1
        else:
            self.stats.escalated_canary += 1
        site_route.escalated = escalate
        transport, coroutine = build_site_probe(
            engine=browser_engine,
            net_info=net_info,
            site_username=site_username,
            timeout=timeout,
            wants_profile_body=wants_profile_body,
        )
        site_route.transport = transport
        return await coroutine


__all__ = [
    "AutoScanStats",
    "EscalationReason",
    "RouteReason",
    "SiteRoute",
    "TieredEngines",
    "http_routed_sites",
    "route_for",
]
