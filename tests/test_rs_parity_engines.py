"""The fetch engines on Python and on Rust, against the same local server.

The rest of the suite proves little about the Rust engines: `test_http_engine`
swaps the client for an httpx mock, and the `PlaywrightEngine` lifecycle tests
inject a fake browser (which, by design, keeps them on the Python path). This
file drives the REAL classes -- `HttpEngine` and `PlaywrightEngine` -- once
with `SIFT_RS` off and once with it naming the engine, and compares what the
scan would see: status, text, final URL, the headers the server received,
redirects, the stored error label (`await_response`), timeouts, and
cancellation. Hermetic: one threaded http.server on 127.0.0.1. The browser
cases skip when the CloakBrowser binary is not installed.
"""

from __future__ import annotations

import asyncio
import gzip
import json
import os
import socket
import sys
import threading
import time
from collections.abc import Callable
from contextlib import asynccontextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest

sift_rs = pytest.importorskip("sift_rs")

from sift_osint import _rs
from sift_osint.http_engine import HttpEngine
from sift_osint.playwright_engine import PlaywrightEngine
from sift_osint.sherlock import await_response

# --------------------------------------------------------------------------
# The server
# --------------------------------------------------------------------------

JS_PAGE = (
    b"<!doctype html><html><head><title>js</title></head><body><div id=root></div>"
    b"<script>document.addEventListener('DOMContentLoaded',()=>{"
    b"document.getElementById('root').textContent='rendered-dcl'});"
    b"window.addEventListener('load',()=>{document.body.append('rendered-load')});"
    b"</script></body></html>"
)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    log: list[dict]

    def log_message(self, *_args) -> None:
        pass

    def _send(self, status: int, body: bytes = b"", headers: tuple = ()) -> None:
        self.send_response(status)
        for name, value in headers:
            self.send_header(name, value)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        # A HEAD answer carries the GET's headers and no body. Writing one on
        # a keep-alive connection puts stray bytes before the next response,
        # which the next request then reads as a malformed status line.
        if self.command != "HEAD":
            self.wfile.write(body)

    def _record(self) -> None:
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length) if length else b""
        self.log.append(
            {
                "method": self.command,
                "path": self.path,
                "headers": list(self.headers.items()),
                "body": body,
            }
        )

    def _route(self) -> None:
        self._record()
        path = self.path.split("?")[0]
        html = (("Content-Type", "text/html; charset=utf-8"),)
        if path.startswith("/hops/"):
            left = int(path.rsplit("/", 1)[1])
            if left == 0:
                return self._send(200, b"<html><body>landed</body></html>", html)
            return self._send(302, b"", (("Location", f"/hops/{left - 1}"),))
        if path in ("/echo", "/landing"):
            return self._send(200, b"<html><body>ok</body></html>", html)
        if path == "/r302":
            return self._send(302, b"", (("Location", "/landing"),))
        if path == "/r307":
            return self._send(307, b"", (("Location", "/landing"),))
        if path == "/setcookie":
            return self._send(
                302, b"", (("Location", "/landing"), ("Set-Cookie", "sid=abc; Path=/"))
            )
        if path == "/latin1":
            return self._send(200, b"caf\xe9 \x80", (("Content-Type", "text/plain; charset=ISO-8859-1"),))
        if path == "/sjis":
            return self._send(200, b"\x83e\x83X\x83g", (("Content-Type", "text/plain; charset=shift_jis"),))
        if path == "/badutf8":
            return self._send(200, b"a\xffb", (("Content-Type", "text/plain"),))
        if path == "/nocharset":
            return self._send(200, "naïve".encode(), (("Content-Type", "text/plain"),))
        if path == "/gzip":
            return self._send(
                200,
                gzip.compress("zipped é".encode()),
                (("Content-Type", "text/plain; charset=utf-8"), ("Content-Encoding", "gzip")),
            )
        if path == "/badgzip":
            return self._send(200, b"not gzip", (("Content-Encoding", "gzip"),))
        if path == "/js":
            return self._send(200, JS_PAGE, html)
        if path == "/stall":
            time.sleep(4)
            return self._send(200, b"late", html)
        if path == "/garbage":
            self.wfile.write(b"THIS IS NOT HTTP\r\n\r\n")
            self.close_connection = True
            return None
        if path == "/truncated":
            self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort")
            self.close_connection = True
            return None
        return self._send(404, b"<html><body>missing</body></html>", html)

    do_GET = _route
    do_POST = _route
    do_PUT = _route
    do_HEAD = _route


@pytest.fixture(scope="module")
def server():
    log: list[dict] = []
    handler = type("LoggedHandler", (Handler,), {"log": log})
    httpd = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    httpd.daemon_threads = True
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{httpd.server_address[1]}", log
    finally:
        httpd.shutdown()
        httpd.server_close()


@pytest.fixture(scope="module")
def refused_url() -> str:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    return f"http://127.0.0.1:{port}/"


# --------------------------------------------------------------------------
# Running one engine on one backend
# --------------------------------------------------------------------------


@asynccontextmanager
async def backend(engine_factory: Callable, *, rust: bool, feature: str):
    """Enter an engine with the switch on or off; the decision is taken at
    `__aenter__`, so the switch is restored right after."""
    previous = os.environ.get("SIFT_RS")
    if rust:
        os.environ["SIFT_RS"] = feature
    else:
        os.environ.pop("SIFT_RS", None)
    _rs.reset_cache()
    try:
        engine = engine_factory()
        await engine.__aenter__()
    finally:
        if previous is None:
            os.environ.pop("SIFT_RS", None)
        else:
            os.environ["SIFT_RS"] = previous
        _rs.reset_cache()
    try:
        yield engine
    finally:
        await engine.__aexit__(None, None, None)


async def outcome(coroutine) -> tuple:
    """What the scan keeps of one fetch: the response and the stored label."""
    response, label, _text = await await_response(asyncio.ensure_future(coroutine))
    if response is None:
        return (None, label)
    return (response.status, response.text, label)


def received(log: list[dict], since: int) -> list[dict]:
    return log[since:]


def lowered(headers: list[tuple[str, str]]) -> list[tuple[str, str]]:
    return [(name.lower(), value) for name, value in headers]


# --------------------------------------------------------------------------
# http_engine
# --------------------------------------------------------------------------


@asynccontextmanager
async def http_engine(rust: bool):
    async with backend(lambda: HttpEngine(concurrency=4), rust=rust, feature="http_engine") as engine:
        if rust:
            assert type(engine.client).__name__ == "RustHttpClient"
        else:
            assert type(engine.client).__name__ == "AsyncClient"
        yield engine


async def both_http(fn):
    """Run `fn(engine)` on Python then Rust; return the two results."""
    results = []
    for rust in (False, True):
        async with http_engine(rust) as engine:
            results.append(await fn(engine))
    return results


async def test_http_page_fetches_match(server):
    base, _log = server
    for path in ("/echo", "/latin1", "/sjis", "/badutf8", "/nocharset", "/gzip", "/hops/20", "/r302", "/missing"):
        python, rust = await both_http(
            lambda e, p=path: outcome(e.fetch_with_page(url=base + p, headers={"X-Site": "1"}))
        )
        assert python == rust, path


async def test_http_sends_the_same_headers_in_the_same_order(server):
    base, log = server

    async def fetch(engine):
        start = len(log)
        await engine.fetch_with_page(url=base + "/echo", headers={"Accept": "application/json", "X-Site": "1"})
        return received(log, start)[0]

    python, rust = await both_http(fetch)
    assert lowered(python["headers"]) == lowered(rust["headers"])
    # Known difference: hyper title-cases names; httpx writes them as given.
    assert [n for n, _ in python["headers"]] == [
        "Host", "Accept-Encoding", "Connection", "User-Agent", "Accept-Language",
        "Upgrade-Insecure-Requests", "Accept", "X-Site",
    ]


async def test_http_final_url_and_redirect_rewrites_match(server):
    base, log = server

    async def via_request_fn(engine, method, path, payload):
        start = len(log)
        response = await engine.get_request_fn(method)(url=base + path, timeout=5000, data=payload)
        seen = received(log, start)
        return (
            response.status_code,
            str(response.url),
            response.text,
            [(s["method"], s["path"], s["body"]) for s in seen],
        )

    for method, path, payload in (
        ("POST", "/r302", "user=x"),
        ("POST", "/r307", "user=x"),
        ("PUT", "/r307", {"user": "x", "n": [1, 2.5, None]}),
        ("GET", "/hops/3", None),
        ("HEAD", "/echo", None),
    ):
        python, rust = await both_http(lambda e, m=method, p=path, d=payload: via_request_fn(e, m, p, d))
        assert python == rust, (method, path)


async def test_http_payload_bodies_and_types_match(server):
    base, log = server

    async def post(engine, headers, payload):
        start = len(log)
        await engine.fetch_with_api(
            request_fn=engine.get_request_fn("POST"),
            url=base + "/echo",
            headers=headers,
            request_payload=payload,
        )
        seen = received(log, start)[0]
        return lowered(seen["headers"]), seen["body"]

    for headers, payload in (
        ({"Content-Type": "application/x-www-form-urlencoded"}, "username=blue"),
        ({}, {"username": "blué"}),
        ({}, None),
    ):
        python, rust = await both_http(lambda e, h=headers, d=payload: post(e, h, d))
        assert python == rust, payload


async def test_http_cookies_carry_over_on_both(server):
    base, log = server

    async def cookies(engine):
        start = len(log)
        await engine.fetch_with_page(url=base + "/setcookie")
        await engine.fetch_with_page(url=base + "/echo")
        return [{k.lower(): v for k, v in s["headers"]}.get("cookie") for s in received(log, start)]

    python, rust = await both_http(cookies)
    assert python == rust == [None, "sid=abc", "sid=abc"]


async def test_http_failures_get_the_same_labels(server, refused_url):
    base, _log = server
    cases = {
        "too many redirects": (base + "/hops/21", 5000),
        "refused": (refused_url, 5000),
        "not http": (base + "/garbage", 5000),
        "truncated": (base + "/truncated", 5000),
        "bad gzip": (base + "/badgzip", 5000),
        "timeout": (base + "/stall", 500),
        "invalid url": ("http://[::1/", 5000),
        "unsupported scheme": ("ftp://127.0.0.1/", 5000),
    }
    for name, (url, timeout) in cases.items():
        python, rust = await both_http(
            lambda e, u=url, t=timeout: outcome(e.fetch_with_page(url=u, timeout=t))
        )
        assert python == rust, (name, python, rust)
        assert python[0] is None, name


async def test_http_cancellation_and_reuse_match(server):
    base, _log = server

    async def cancel_then_reuse(engine):
        task = asyncio.ensure_future(engine.fetch_with_page(url=base + "/stall"))
        await asyncio.sleep(0.3)
        task.cancel()
        try:
            await task
            cancelled = False
        except asyncio.CancelledError:
            cancelled = True
        after = await engine.fetch_with_page(url=base + "/echo")
        return cancelled, after.status, after.text

    python, rust = await both_http(cancel_then_reuse)
    assert python == rust == (True, 200, "<html><body>ok</body></html>")


async def test_http_close_with_a_request_in_flight_does_not_hang(server):
    base, _log = server
    async with http_engine(rust=True) as engine:
        task = asyncio.ensure_future(engine.fetch_with_page(url=base + "/stall"))
        await asyncio.sleep(0.2)
        await engine.client.aclose()
        _response, label, _text = await asyncio.wait_for(await_response(task), 2)
    assert label == "Unknown Error"


# --------------------------------------------------------------------------
# playwright_engine
# --------------------------------------------------------------------------


def _browser_installed() -> bool:
    try:
        from cloakbrowser import binary_info

        return bool(sift_rs.BrowserEngine.installed_executable()) and binary_info()["installed"]
    except Exception:
        return False


needs_browser = pytest.mark.skipif(
    not _browser_installed(), reason="the CloakBrowser binary is not installed"
)


@asynccontextmanager
async def browser_engine(rust: bool):
    async with backend(lambda: PlaywrightEngine(concurrency=4), rust=rust, feature="playwright_engine") as engine:
        assert (type(engine.context).__name__ == "RustContext") is rust
        yield engine


async def both_browsers(fn):
    results = []
    for rust in (False, True):
        async with browser_engine(rust) as engine:
            results.append(await fn(engine))
    return results


@needs_browser
async def test_browser_pages_match(server):
    base, log = server

    async def pages(engine):
        out = []
        for path, wait in (
            ("/echo", "domcontentloaded"),
            ("/js", "domcontentloaded"),
            ("/js", "load"),
            ("/r302", "domcontentloaded"),
            ("/missing", "domcontentloaded"),
        ):
            start = len(log)
            response = await engine.fetch_with_page(
                url=base + path, headers={"X-Site": "1"}, wait_until=wait, timeout=10000
            )
            seen = received(log, start)
            main = [s for s in seen if s["path"] in (path, "/landing")]
            out.append(
                (
                    path,
                    wait,
                    response.status,
                    response.text,
                    sorted(n.lower() for n, _ in main[-1]["headers"]),
                    dict(lowered(main[-1]["headers"])).get("x-site"),
                )
            )
        return out

    python, rust = await both_browsers(pages)
    assert python == rust


@needs_browser
async def test_browser_api_requests_match_where_playwright_is_measured(server):
    base, log = server

    async def api(engine):
        out = []
        for method, path, payload, headers in (
            ("GET", "/echo", None, {}),
            ("POST", "/echo", "user=x", {"Content-Type": "application/x-www-form-urlencoded"}),
            ("POST", "/echo", {"user": "x"}, {}),
            ("POST", "/r302", "user=x", {}),
            ("HEAD", "/echo", None, {}),
        ):
            start = len(log)
            response = await engine.fetch_with_api(
                engine.get_request_fn(method),
                url=base + path,
                headers=headers,
                timeout=10000,
                request_payload=payload,
            )
            seen = received(log, start)
            last = dict(lowered(seen[-1]["headers"]))
            out.append(
                (
                    method,
                    path,
                    response.status,
                    response.text,
                    [(s["method"], s["path"], s["body"]) for s in seen],
                    last.get("content-type"),
                    last.get("user-agent") is not None,
                )
            )
        return out

    python, rust = await both_browsers(api)
    assert python == rust


@needs_browser
async def test_browser_failures_get_the_same_labels(server, refused_url):
    base, _log = server

    async def failures(engine):
        return [
            await outcome(engine.fetch_with_page(url=refused_url, timeout=10000, wait_until="domcontentloaded")),
            await outcome(engine.fetch_with_page(url=base + "/stall", timeout=1500, wait_until="domcontentloaded")),
            await outcome(
                engine.fetch_with_api(engine.get_request_fn("GET"), url=refused_url, timeout=10000)
            ),
            await outcome(
                engine.fetch_with_api(engine.get_request_fn("GET"), url=base + "/stall", timeout=1500)
            ),
        ]

    python, rust = await both_browsers(failures)
    assert [o[-1] for o in python] == [o[-1] for o in rust]
    assert [o[-1] for o in rust] == ["Playwright Error", "Timeout Error", "Playwright Error", "Timeout Error"]


@needs_browser
async def test_browser_cancellation_and_reuse_match(server):
    base, _log = server

    async def cancel_then_reuse(engine):
        task = asyncio.ensure_future(
            engine.fetch_with_page(url=base + "/stall", timeout=10000, wait_until="domcontentloaded")
        )
        await asyncio.sleep(0.5)
        task.cancel()
        try:
            await task
            cancelled = False
        except asyncio.CancelledError:
            cancelled = True
        after = await engine.fetch_with_page(url=base + "/echo", wait_until="domcontentloaded")
        return cancelled, after.status

    python, rust = await both_browsers(cancel_then_reuse)
    assert python == rust == (True, 200)


@needs_browser
async def test_rust_browser_close_with_fetches_in_flight_leaves_no_process(server):
    base, _log = server
    async with browser_engine(rust=True) as engine:
        # Captured BEFORE close: close() takes the engine, after which the
        # handle reports no processes whether or not they really died.
        pids = engine.context._engine.process_ids()
        assert pids
        assert all(_alive(pid) for pid in pids)
        tasks = [
            asyncio.ensure_future(
                engine.fetch_with_page(url=base + "/stall", timeout=10000, wait_until="domcontentloaded")
            )
            for _ in range(3)
        ]
        await asyncio.sleep(0.5)
    # __aexit__ closed it with three fetches running.
    results = await asyncio.wait_for(asyncio.gather(*tasks, return_exceptions=True), 5)
    assert all(isinstance(r, Exception) for r in results)
    deadline = time.monotonic() + 10
    while any(_alive(pid) for pid in pids) and time.monotonic() < deadline:
        await asyncio.sleep(0.2)
    assert [pid for pid in pids if _alive(pid)] == []


def _alive(pid: int) -> bool:
    """Whether a process is still running, without signalling it."""
    if sys.platform == "win32":
        import ctypes

        kernel32 = ctypes.windll.kernel32
        handle = kernel32.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION
        if not handle:
            return False
        try:
            code = ctypes.c_ulong()
            if not kernel32.GetExitCodeProcess(handle, ctypes.byref(code)):
                return False
            return code.value == 259  # STILL_ACTIVE
        finally:
            kernel32.CloseHandle(handle)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def test_rust_launcher_refuses_to_download(monkeypatch):
    """A missing binary is an error with instructions, never a download."""
    from sift_osint._rs_engines import RustBrowserLauncher

    class FakeEngine:
        @staticmethod
        def installed_executable():
            return None

        @staticmethod
        def pinned_version():
            return "1.2.3"

        @staticmethod
        def cache_dir():
            return "C:/nowhere"

    fake = type("FakeRust", (), {"BrowserEngine": FakeEngine})
    with pytest.raises(RuntimeError, match="never downloads it"):
        RustBrowserLauncher(fake).require_installed()


def test_json_payload_encoding_matches_httpx():
    import httpx

    from sift_osint._rs_engines import _json_dumps

    value = {"user": "blué", "n": [1, 2.5, None, True], "s": "a\u2028\n"}
    assert _json_dumps(value).encode() == httpx.Request("POST", "http://x/", json=value).content
    assert json.loads(_json_dumps(value)) == value


# --------------------------------------------------------------------------
# Proxies: a dead proxy's label, and the system proxy httpx would use
# --------------------------------------------------------------------------


@pytest.mark.parametrize("scheme", ["http", "socks5", "socks5h"])
async def test_a_dead_proxy_gets_the_same_label(refused_url, scheme):
    port = refused_url.rsplit(":", 1)[1].strip("/")
    proxy = f"{scheme}://127.0.0.1:{port}"
    labels = []
    for rust in (False, True):
        factory = lambda p=proxy: HttpEngine(concurrency=2, proxy=p)
        async with backend(factory, rust=rust, feature="http_engine") as engine:
            labels.append(
                [
                    (await outcome(engine.fetch_with_page(url=url, timeout=5000)))[-1]
                    for url in ("http://example.test/", "https://example.test/")
                ]
            )
    assert labels[0] == labels[1] == ["Connection Error", "Connection Error"]


def _patch_system_proxy(monkeypatch, proxies):
    """What `urllib.request.getproxies()` returns -- on Windows, the registry."""
    import httpx._utils

    monkeypatch.setattr(httpx._utils, "getproxies", lambda: dict(proxies))


async def test_the_system_proxy_is_used_exactly_where_httpx_uses_it(
    server, refused_url, monkeypatch
):
    """A proxy only the OS knows about (no env var) must be honoured.

    reqwest reads only environment variables, so before this the Rust engine
    went DIRECT for a Windows user whose proxy is set in Settings.
    """
    base, _log = server
    port = refused_url.rsplit(":", 1)[1].strip("/")
    _patch_system_proxy(
        monkeypatch,
        {"http": f"127.0.0.1:{port}", "https": f"127.0.0.1:{port}", "no": "127.0.0.1,.internal.test"},
    )
    results = []
    for rust in (False, True):
        async with backend(lambda: HttpEngine(concurrency=2), rust=rust, feature="http_engine") as engine:
            results.append(
                [
                    # NO_PROXY'd: direct, so the local server answers.
                    await outcome(engine.fetch_with_page(url=base + "/echo", timeout=5000)),
                    # Everything else: the (dead) system proxy.
                    (await outcome(engine.fetch_with_page(url="http://example.test/", timeout=5000)))[-1],
                ]
            )
    assert results[0] == results[1]
    assert results[1][0][0] == 200
    assert results[1][1] == "Connection Error"


def test_the_route_table_is_httpx_own(monkeypatch):
    from sift_osint._rs_engines import httpx_proxy_routes

    _patch_system_proxy(
        monkeypatch,
        {"http": "proxy.test:3128", "all": "socks5://s.test:1080", "no": "localhost,.corp.test,10.0.0.1"},
    )
    routes = httpx_proxy_routes(None)
    assert ("http", "", None, "http://proxy.test:3128") in routes
    assert ("", "", None, "socks5://s.test:1080") in routes
    assert ("", "*.corp.test", None, None) in routes
    # Most specific first: host-pinned NO_PROXY entries before the catch-alls.
    assert routes.index(("", "*.corp.test", None, None)) < routes.index(("", "", None, "socks5://s.test:1080"))
    # An explicit --proxy replaces the environment entirely, as in httpx.
    assert httpx_proxy_routes("http://p.test:1") == [("", "", None, "http://p.test:1")]
    _patch_system_proxy(monkeypatch, {"http": "proxy.test:3128", "no": "*"})
    assert httpx_proxy_routes(None) == []


# --------------------------------------------------------------------------
# The async bridge
# --------------------------------------------------------------------------


async def test_a_panic_while_delivering_a_result_still_settles_the_future():
    with pytest.raises(RuntimeError, match="sift_rs panicked"):
        await asyncio.wait_for(sift_rs._debug_delivery_panic(), 5)


async def test_rust_http_then_a_slow_browser_phase_finishes(server, db):
    """The hang the review saw (Rust HTTP, then the Python browser) traced to
    Playwright's driver going silent on three live sites -- it reproduced with
    PYTHON HTTP too. This pins the Rust half: after the Rust engine closes,
    nothing it leaves behind stops a slow browser phase from finishing."""
    import io

    from rich.console import Console

    from sift_osint.calibration import calibrate_sites
    from sift_osint.http_engine import HttpFetchResponse
    from sift_osint.notify import TerminalReporter

    base, _log = server

    class SlowBrowser:
        fixed_transport = None

        async def __aenter__(self):
            return self

        async def __aexit__(self, *exc):
            return False

        def get_request_fn(self, method):
            return method

        async def fetch_with_page(self, url, headers=None, timeout=60000, wait_until=None):
            await asyncio.sleep(0.3)
            name = url.rsplit("/", 1)[-1]
            return HttpFetchResponse(*((404, "<p>NOPE</p>") if name.startswith("zq") else (200, "<p>PROFILE</p>")), 0.3)

    site = {
        "url": base + "/u/{}",
        "urlProfile": base + "/u/{}",
        "urlMain": base + "/",
        "username_claimed": "alice",
        "known": ["alice"],
        "request_method": "GET",
        "detection": {"exists": {"code": 200, "string": "PROFILE"}, "missing": {"code": 404, "string": "NOPE"}},
    }
    sites = {f"Site{i}": dict(site) for i in range(6)}
    os.environ["SIFT_RS"] = "http_engine"
    _rs.reset_cache()
    try:
        reporter = TerminalReporter(
            no_color=True,
            console=Console(file=io.StringIO(), no_color=True),
            error_console=Console(file=io.StringIO(), no_color=True),
        )
        run = await asyncio.wait_for(
            calibrate_sites(
                sites,
                db=db,
                reporter=reporter,
                http_engine_factory=lambda: HttpEngine(concurrency=4),
                browser_engine_factory=SlowBrowser,
                timeout=5,
            ),
            60,
        )
    finally:
        os.environ.pop("SIFT_RS", None)
        _rs.reset_cache()
    # The local server never shows the marker, so every site escalated, and
    # the slow browser proved each one.
    assert {r.tier for r in run.results.values()} == {"browser"}


def test_the_http_client_tag_follows_the_switch(monkeypatch):
    from sift_osint.http_engine import RUST_HTTP_CLIENT_TAG, http_client_tag

    monkeypatch.setenv("SIFT_RS", "http_engine")
    _rs.reset_cache()
    assert http_client_tag() == RUST_HTTP_CLIENT_TAG
    monkeypatch.delenv("SIFT_RS")
    _rs.reset_cache()
    assert http_client_tag() == ""


# --------------------------------------------------------------------------
# SOCKS: no hostname is ever resolved locally
# --------------------------------------------------------------------------


@pytest.fixture
def socks_stub():
    """A SOCKS5 stub recording each CONNECT's (address type, address) --
    1 = IPv4, 3 = domain name, 4 = IPv6 -- then answering the HTTP request
    itself, so nothing is forwarded and nothing is resolved."""
    import ipaddress
    import socketserver

    seen: list[tuple[int, str]] = []

    class Socks(socketserver.BaseRequestHandler):
        def handle(self):
            conn = self.request
            conn.settimeout(10)

            def take(n):
                data = b""
                while len(data) < n:
                    chunk = conn.recv(n - len(data))
                    if not chunk:
                        raise ConnectionError
                    data += chunk
                return data

            try:
                _version, count = take(2)
                take(count)
                conn.sendall(b"\x05\x00")
                atyp = take(4)[3]
                if atyp == 1:
                    address = str(ipaddress.IPv4Address(take(4)))
                elif atyp == 3:
                    address = take(take(1)[0]).decode()
                else:
                    address = str(ipaddress.IPv6Address(take(16)))
                take(2)
                seen.append((atyp, address))
                conn.sendall(b"\x05\x00\x00\x01\x00\x00\x00\x00\x00\x00")
                data = b""
                while b"\r\n\r\n" not in data:
                    chunk = conn.recv(4096)
                    if not chunk:
                        return
                    data += chunk
                body = b"<html><body>via-socks</body></html>"
                conn.sendall(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n"
                    + f"Content-Length: {len(body)}\r\n\r\n".encode() + body
                )
            except (ConnectionError, OSError):
                pass

    server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Socks)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        yield f"127.0.0.1:{server.server_address[1]}", seen
    finally:
        server.shutdown()
        server.server_close()


@pytest.mark.parametrize("scheme", ["socks5", "socks5h"])
async def test_the_http_engine_hands_a_socks_proxy_the_hostname_on_both(socks_stub, scheme):
    stub, seen = socks_stub
    per_backend = []
    for rust in (False, True):
        seen.clear()
        factory = lambda: HttpEngine(concurrency=2, proxy=f"{scheme}://{stub}")
        async with backend(factory, rust=rust, feature="http_engine") as engine:
            for target in ("http://a.test/x", "http://localhost:9/x"):
                response = await engine.fetch_with_page(url=target, timeout=10000)
                assert "via-socks" in response.text
        per_backend.append(list(seen))
    assert per_backend[0] == per_backend[1] == [(3, "a.test"), (3, "localhost")]


@needs_browser
async def test_the_browser_api_path_hands_a_socks_proxy_the_hostname_on_both(socks_stub):
    stub, seen = socks_stub
    per_backend = []
    for rust in (False, True):
        seen.clear()
        factory = lambda: PlaywrightEngine(concurrency=2, proxy={"server": f"socks5://{stub}"})
        async with backend(factory, rust=rust, feature="playwright_engine") as engine:
            for target in ("http://a.test/x", "http://localhost:9/x"):
                response = await engine.fetch_with_api(engine.get_request_fn("GET"), url=target, timeout=10000)
                assert "via-socks" in response.text
        per_backend.append(list(seen))
    assert per_backend[0] == per_backend[1] == [(3, "a.test"), (3, "localhost")]


# --------------------------------------------------------------------------
# httpx's proxy rules, the edge cases
# --------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("no_proxy", "target"),
    [
        ("127.0.0.1", "http://0x7f.1:{port}/x"),
        ("127.0.0.1", "http://2130706433:{port}/x"),
        ("::1", "http://[0:0:0:0:0:0:0:1]:{port}/x"),
        ("xn--bcher-kva.test", "http://xn--bcher-kva.test/x"),
        ("127.0.0.1", "http://127.0.0.1:{port}/x"),
    ],
)
async def test_no_proxy_compares_the_host_as_httpx_writes_it(
    server, refused_url, monkeypatch, no_proxy, target
):
    """httpx matches NO_PROXY against the host as written: `0x7f.1` is not
    `127.0.0.1` to it, so it goes to the proxy (here a dead one)."""
    base, _log = server
    dead = refused_url.rsplit(":", 1)[1].strip("/")
    _patch_system_proxy(monkeypatch, {"http": f"127.0.0.1:{dead}", "no": no_proxy})
    url = target.format(port=base.rsplit(":", 1)[1])
    labels = []
    for rust in (False, True):
        async with backend(lambda: HttpEngine(concurrency=2), rust=rust, feature="http_engine") as engine:
            labels.append((await outcome(engine.fetch_with_page(url=url, timeout=5000)))[-1])
    assert labels[0] == labels[1], labels


@pytest.mark.parametrize("proxy", ["socks4://127.0.0.1:1080", "socks://127.0.0.1:1080", "ftp://127.0.0.1:21"])
async def test_a_proxy_httpx_refuses_is_refused_the_same_way(monkeypatch, proxy):
    _patch_system_proxy(monkeypatch, {"all": proxy})
    errors = []
    for rust in (False, True):
        with pytest.raises(ValueError) as raised:
            async with backend(lambda: HttpEngine(concurrency=2), rust=rust, feature="http_engine"):
                pass
        errors.append((type(raised.value), str(raised.value)))
    assert errors[0] == errors[1]
    assert "Unknown scheme for proxy URL" in errors[1][1]


async def test_a_stalled_https_proxy_is_a_connect_timeout_on_both():
    """An `https://` proxy that never completes its TLS handshake: httpx
    raises ConnectTimeout, and so must Rust."""
    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    listener.listen(8)
    port = listener.getsockname()[1]
    try:
        results = []
        for rust in (False, True):
            factory = lambda: HttpEngine(concurrency=2, proxy=f"https://127.0.0.1:{port}")
            async with backend(factory, rust=rust, feature="http_engine") as engine:
                _response, label, text = await await_response(
                    asyncio.ensure_future(engine.fetch_with_page(url="http://a.test/x", timeout=1500))
                )
                results.append((label, (text or "").split(":", 1)[0]))
    finally:
        listener.close()
    assert results[0] == results[1] == ("Timeout Error", "ConnectTimeout")
