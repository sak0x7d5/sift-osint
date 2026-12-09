"""Python faces of the Rust fetch engines, used when `SIFT_RS` asks for them.

`http_engine` -> `sift_rs.HttpClient` (`crates/sift-net`), behind
`RustHttpClient`: the two methods of `httpx.AsyncClient` that `HttpEngine`
calls, `request(...)` and `aclose()`. `HttpEngine` keeps everything else --
its semaphore, timing, payload rules, response record -- so both backends run
the same engine code.

`playwright_engine` -> `sift_rs.BrowserEngine` (`crates/sift-browser`), behind
`RustBrowserLauncher` and the objects it returns: the slice of Playwright's
browser / context / page / request-context API that `PlaywrightEngine` uses.
Again the engine's own lifecycle code (startup cleanup, the cancellation
callback, both closers) runs unchanged; only the objects underneath differ. A
page fetch is ONE call into Rust: `goto` opens the tab, navigates, reads the
rendered DOM and closes the tab, and `content()` returns what it read.

ERRORS are raised as the class the Python backend raises for the same failure
-- httpx's for the HTTP engine, Playwright's (with Playwright's wording) for
the browser -- because `await_response` in `sherlock.py` labels a failure from
its class and its words, and that label is stored.

`SIFT_RS_TRACE=1` prints one line to stderr when each Rust engine starts and
when it closes (with how many requests it served), so a run can prove which
backend it used rather than assume it.

Only `sift_osint._rs` imports `sift_rs`; the module arrives as an argument.
"""

from __future__ import annotations

import json
import os
import sys
from types import ModuleType
from typing import Any

import httpx
from playwright.async_api import Error as PlaywrightError
from playwright.async_api import TimeoutError as PlaywrightTimeoutError

TRACE_ENV = "SIFT_RS_TRACE"


def _trace(message: str) -> None:
    if os.environ.get(TRACE_ENV):
        try:
            print(f"sift_rs: {message}", file=sys.stderr, flush=True)
        except Exception:
            pass


# --------------------------------------------------------------------------
# http_engine
# --------------------------------------------------------------------------

# sift_net::ErrorKind name -> the httpx class httpx raises for that failure.
_HTTPX_ERRORS: dict[str, type[Exception]] = {
    "timeout": httpx.ReadTimeout,
    "connect_timeout": httpx.ConnectTimeout,
    "too_many_redirects": httpx.TooManyRedirects,
    "proxy": httpx.ProxyError,
    "dns": httpx.ConnectError,
    "tls": httpx.ConnectError,
    "connect": httpx.ConnectError,
    "read": httpx.ReadError,
    "protocol": httpx.RemoteProtocolError,
    "decode": httpx.DecodingError,
    "unsupported_protocol": httpx.UnsupportedProtocol,
    "invalid_url": httpx.InvalidURL,
    "invalid_proxy": ValueError,
    "other": httpx.TransportError,
}


def _httpx_error(error: BaseException, method: str, url: str) -> Exception:
    kind, message = (list(error.args) + ["other", str(error)])[:2]
    if kind == "closed":
        return RuntimeError(message)
    cls = _HTTPX_ERRORS.get(kind, httpx.TransportError)
    if cls is httpx.InvalidURL or cls is ValueError:
        return cls(message)
    return cls(message, request=httpx.Request(method, url))


def httpx_proxy_routes(proxy: str | None) -> list[tuple[str, str, int | None, str | None]]:
    """httpx's proxy mount table, resolved by httpx's own code.

    `httpx.AsyncClient(proxy=proxy)` mounts `proxy` for `all://`; with no proxy
    (and `trust_env=True`, its default) it mounts what
    `get_environment_proxies()` finds -- which goes through
    `urllib.request.getproxies()` and therefore, on Windows and macOS, the
    SYSTEM proxy too -- with NO_PROXY entries mounted as "direct". Mounts are
    tried most specific first (`URLPattern`'s ordering) and the first match
    decides.

    Resolving this here and handing Rust the finished table is the point:
    reqwest left to its own devices reads only environment variables, so a
    proxy set only in Windows' settings would have sent the Rust engine's
    requests DIRECT while the Python engine's went through the proxy.

    Every proxy is checked with `httpx.Proxy`, as the httpx client checks it
    on construction, so a scheme httpx refuses (`socks4://`, `socks://`, ...)
    raises the same `ValueError` with the same message, before anything is
    sent -- rather than reaching a client that would accept it.

    Returns `(scheme, host, port, proxy-or-None)` per mount, in match order.
    """
    from httpx._utils import URLPattern, get_environment_proxies

    mounts: dict[str, str | None] = (
        {"all://": proxy} if proxy is not None else get_environment_proxies()
    )
    for value in mounts.values():
        if value is not None:
            httpx.Proxy(value)
    patterns = sorted(
        ((URLPattern(key), value) for key, value in mounts.items()),
        key=lambda item: item[0],
    )
    return [
        (pattern.scheme, pattern.host, pattern.port, value) for pattern, value in patterns
    ]


class RustHttpResponse:
    """What `HttpEngine._perform` reads off a response, plus the final URL."""

    __slots__ = ("headers", "status_code", "text", "url")

    def __init__(self, status_code: int, url: str, headers: list, text: str) -> None:
        self.status_code = status_code
        self.url = url
        self.headers = headers
        self.text = text


class RustHttpClient:
    """`httpx.AsyncClient`'s `request` / `aclose`, on `sift_rs.HttpClient`."""

    def __init__(
        self,
        rust: ModuleType,
        *,
        headers: dict[str, str],
        proxy: str | None,
        max_idle: int,
    ) -> None:
        self._net_error = rust.NetError
        self.routes = httpx_proxy_routes(proxy)
        self._client = rust.HttpClient(
            [(str(k), str(v)) for k, v in headers.items()],
            self.routes,
            max_idle,
        )
        self.requests = 0
        _trace(f"http_engine on Rust (sift_rs {getattr(rust, '__version__', '?')})")

    async def request(
        self,
        method: str,
        url: str,
        *,
        timeout: float,
        headers: dict | None = None,
        json: Any = None,
        content: Any = None,
    ) -> RustHttpResponse:
        # httpx's own URL parsing, so a malformed URL fails with httpx's
        # InvalidURL exactly where the Python backend fails, and the URL sent
        # is the one httpx would have normalised it to.
        url = str(httpx.URL(url))
        body: bytes | None = None
        is_json = False
        if json is not None:
            # httpx 0.28's encode_json, byte for byte.
            body = _json_dumps(json).encode("utf-8")
            is_json = True
        elif content is not None:
            body = content.encode("utf-8") if isinstance(content, str) else bytes(content)
        request_headers = [(str(k), str(v)) for k, v in (headers or {}).items()]
        self.requests += 1
        try:
            status, final_url, response_headers, text = await self._client.request(
                method, url, request_headers, body, is_json, float(timeout)
            )
        except self._net_error as error:
            raise _httpx_error(error, method, url) from None
        return RustHttpResponse(status, final_url, response_headers, text)

    async def aclose(self) -> None:
        await self._client.aclose()
        _trace(f"http_engine on Rust closed after {self.requests} requests")


def _json_dumps(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False)


# --------------------------------------------------------------------------
# playwright_engine
# --------------------------------------------------------------------------


def _playwright_error(error: BaseException, *, api: str, url: str) -> Exception:
    """A `sift_rs.BrowserError` as the Playwright exception, in its words."""
    kind, message = (list(error.args) + ["cdp", str(error)])[:2]
    if kind == "timeout":
        return PlaywrightTimeoutError(f"{api}: Timeout {message}ms exceeded.")
    if kind == "navigation":
        suffix = f" at {url}" if message.startswith("net::") else ""
        return PlaywrightError(f"{api}: {message}{suffix}")
    if kind == "crashed":
        return PlaywrightError(f"{api}: Navigation failed because page crashed!")
    if kind in ("detached", "closed"):
        return PlaywrightError(f"{api}: Target page, context or browser has been closed")
    if kind == "unsupported_method":
        return RuntimeError(message)
    if kind == "cdp":
        return PlaywrightError(f"{api}: Protocol error: {message}")
    return PlaywrightError(f"{api}: {message}")


def _is_json_content_type(headers: dict | None) -> bool:
    for name, value in (headers or {}).items():
        if str(name).lower() == "content-type":
            return str(value).split(";")[0].strip().lower() == "application/json"
    return False


def _is_json_parsable(value: str) -> bool:
    def reject(constant: str) -> Any:
        raise json.JSONDecodeError(f"{constant} is not valid JSON", constant, 0)

    try:
        json.loads(value, parse_constant=reject)
        return True
    except json.JSONDecodeError:
        return False


def _api_payload(data: Any, headers: dict | None) -> tuple[bytes | None, str]:
    """Playwright's `data=` rules (`APIRequestContext._inner_fetch`)."""
    if data is None:
        return None, "bytes"
    if isinstance(data, str):
        if _is_json_content_type(headers):
            text = data if _is_json_parsable(data) else _json_dumps(data)
            return text.encode("utf-8"), "json"
        return data.encode("utf-8"), "bytes"
    if isinstance(data, (bytes, bytearray)):
        return bytes(data), "bytes"
    if isinstance(data, (dict, list, int, float, bool)):
        try:
            return _json_dumps(data).encode("utf-8"), "json"
        except ValueError as error:
            raise PlaywrightError(str(error)) from None
    raise PlaywrightError("Unexpected 'data' type")


class RustPageResponse:
    """The page response: `.status` and `.url`; the engine adds the rest."""

    def __init__(self, status: int, url: str) -> None:
        self.status = status
        self.url = url
        self.ok = 200 <= status < 300


class RustApiResponse:
    def __init__(self, status: int, url: str, text: str) -> None:
        self.status = status
        self.url = url
        self.ok = 200 <= status < 300
        self._text = text

    async def text(self) -> str:
        return self._text


class RustPage:
    """One fetch's page. The tab exists only inside `goto`."""

    def __init__(self, context: RustContext) -> None:
        self._context = context
        self._headers: dict[str, str] = {}
        self._content = ""
        self._closed = False

    async def set_extra_http_headers(self, headers: dict) -> None:
        self._headers = {str(k): str(v) for k, v in headers.items()}

    async def goto(
        self,
        url: str,
        *,
        wait_until: str | None = None,
        timeout: float | None = None,
    ) -> RustPageResponse | None:
        engine = self._context.require_engine()
        self._context.requests += 1
        try:
            result = await engine.fetch_with_page(url, self._headers, timeout, wait_until)
        except self._context.browser_error as error:
            raise _playwright_error(error, api="Page.goto", url=url) from None
        finally:
            # Rust closed the tab, whatever happened.
            self._closed = True
        if result is None:
            return None
        status, final_url, text = result
        self._content = text
        return RustPageResponse(status, final_url)

    async def content(self) -> str:
        return self._content

    def is_closed(self) -> bool:
        return self._closed

    async def close(self) -> None:
        self._closed = True


class RustApiRequest:
    """`context.request`: get / head / post / put, as Playwright spells them."""

    def __init__(self, context: RustContext) -> None:
        self._context = context

    async def _fetch(self, method: str, url: str, timeout, headers, data) -> RustApiResponse:
        engine = self._context.require_engine()
        headers = {str(k): str(v) for k, v in (headers or {}).items()}
        body, body_kind = _api_payload(data, headers)
        self._context.requests += 1
        try:
            status, final_url, text = await engine.fetch_with_api(
                method, url, headers, timeout, body, body_kind
            )
        except self._context.browser_error as error:
            raise _playwright_error(
                error, api=f"APIRequestContext.{method.lower()}", url=url
            ) from None
        return RustApiResponse(status, final_url, text)

    async def get(self, url: str, *, timeout=None, headers=None, data=None, **_: Any):
        return await self._fetch("GET", url, timeout, headers, data)

    async def head(self, url: str, *, timeout=None, headers=None, data=None, **_: Any):
        return await self._fetch("HEAD", url, timeout, headers, data)

    async def post(self, url: str, *, timeout=None, headers=None, data=None, **_: Any):
        return await self._fetch("POST", url, timeout, headers, data)

    async def put(self, url: str, *, timeout=None, headers=None, data=None, **_: Any):
        return await self._fetch("PUT", url, timeout, headers, data)


class RustContext:
    """The browser context; owns the running `sift_rs.BrowserEngine`."""

    def __init__(self, engine: Any, browser_error: type[BaseException]) -> None:
        self._engine = engine
        self.browser_error = browser_error
        self.request = RustApiRequest(self)
        self.requests = 0
        self._closed = False
        pids = ", ".join(str(pid) for pid in engine.process_ids()[:1]) or "?"
        _trace(f"playwright_engine on Rust (browser pid {pids})")

    def require_engine(self) -> Any:
        if self._closed:
            raise PlaywrightError("Target page, context or browser has been closed")
        return self._engine

    async def new_page(self) -> RustPage:
        self.require_engine()
        return RustPage(self)

    def is_closed(self) -> bool:
        return self._closed

    async def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        await self._engine.close()
        _trace(f"playwright_engine on Rust closed after {self.requests} requests")


class RustBrowser:
    """Holds the launch settings; the browser really starts in `new_context`,
    because the Rust engine takes its proxy at launch, as one call."""

    def __init__(self, rust: ModuleType, *, headless: bool, concurrency: int) -> None:
        self._rust = rust
        self._headless = headless
        self._concurrency = concurrency
        self._context: RustContext | None = None

    async def new_context(self, *, ignore_https_errors: bool = True, proxy: dict | None = None):
        # Certificate errors are always ignored by the Rust engine, as this
        # caller always asks.
        server = (proxy or {}).get("server")
        try:
            engine = await self._rust.BrowserEngine.launch(
                self._headless, self._concurrency, server
            )
        except self._rust.BrowserError as error:
            message = error.args[1] if len(error.args) > 1 else str(error)
            raise RuntimeError(message) from None
        self._context = RustContext(engine, self._rust.BrowserError)
        return self._context

    async def close(self) -> None:
        # Closing the context closed the browser; this covers a context that
        # was created but not closed through the engine.
        context, self._context = self._context, None
        if context is not None:
            await context.close()


class RustBrowserLauncher:
    def __init__(self, rust: ModuleType) -> None:
        self._rust = rust

    def require_installed(self) -> None:
        """Fail with instructions if the pinned browser is not on disk.

        The Rust engine never downloads it: the download needs the user's
        consent to the binary's license, and a scan neither asks for it nor
        assumes it. The Python engine's installer is the supported way to get
        it, once.
        """
        engine = self._rust.BrowserEngine
        try:
            installed = engine.installed_executable()
        except Exception as error:
            raise RuntimeError(f"cannot check for the CloakBrowser binary: {error}") from None
        if installed is None:
            raise RuntimeError(
                f"CloakBrowser {engine.pinned_version()} is not installed in "
                f"{engine.cache_dir()}. The Rust browser engine never downloads it. "
                "Run sift-osint once with the Python browser engine (SIFT_RS unset, "
                "or without playwright_engine in it) to install it, then try again."
            )

    async def launch(self, *, headless: bool, concurrency: int) -> RustBrowser:
        return RustBrowser(self._rust, headless=headless, concurrency=concurrency)
