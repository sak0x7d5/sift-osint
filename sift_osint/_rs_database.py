"""The Rust-backed connection `SiftDB` uses when `SIFT_RS` includes `database`.

`sift_rs.Store` is one SQLite connection in Rust (`crates/sift-store`). This
wraps it in the part of aiosqlite's surface `SiftDB` and its tests use --
`await connect`, `execute` as both an awaitable and an async context manager,
`commit`, `rollback`, `close`, `row_factory` -- and adds `op(name, ...)`, which
runs one of `SiftDB`'s operations entirely in Rust.

WHY THIS GRANULARITY. The SQL and its decision logic (the upsert rules, the
stale-extraction clearing, the prune) move to Rust, one call per `SiftDB`
method. The transaction BOUNDARIES stay in `SiftDB`: every Rust operation
leaves its transaction open, and `SiftDB` commits or rolls back exactly where
it always did. That is what keeps cancellation semantics identical -- a task
cancelled while its write is waiting to commit still rolls back -- and what
lets `database.py` keep one method per operation, with a Rust branch inside
the same lock/try/commit/rollback it already has, instead of a second class.

Threading mirrors aiosqlite: each connection owns ONE worker thread, and every
call on it runs there in submission order. The Rust side releases the GIL for
the database work. A coroutine cancelled while its call runs does not stop the
call, exactly as with aiosqlite.

Only `sift_osint._rs` imports `sift_rs`; the `Store` class arrives as an
argument.
"""

from __future__ import annotations

import asyncio
import functools
from collections.abc import Iterable, Mapping, Sequence
from concurrent.futures import ThreadPoolExecutor
from typing import Any

# sqlite3's two binding styles: a dict binds by name, a sequence by position.
_Parameters = Mapping[str, Any] | Sequence[Any] | None


class Row:
    """`sqlite3.Row`'s behaviour: index by position or (case-insensitive) name."""

    __slots__ = ("_columns", "_values")

    def __init__(self, columns: tuple[str, ...], values: tuple[Any, ...]) -> None:
        self._columns = columns
        self._values = values

    def keys(self) -> list[str]:
        return list(self._columns)

    def __getitem__(self, key: int | str | slice) -> Any:
        if isinstance(key, str):
            folded = key.lower()
            for index, column in enumerate(self._columns):
                if column.lower() == folded:
                    return self._values[index]
            raise IndexError("No item with that key")
        return self._values[key]

    def __len__(self) -> int:
        return len(self._values)

    def __iter__(self):
        return iter(self._values)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Row):
            return NotImplemented
        return self._columns == other._columns and self._values == other._values

    def __hash__(self) -> int:
        return hash((self._columns, self._values))

    def __repr__(self) -> str:
        return f"<Row {dict(zip(self._columns, self._values, strict=True))!r}>"


class Cursor:
    """A fully fetched result, with aiosqlite's async cursor methods."""

    def __init__(
        self,
        columns: tuple[str, ...],
        rows: list[tuple[Any, ...]],
        rowcount: int,
        lastrowid: int,
        as_rows: bool,
    ) -> None:
        self._rows = [Row(columns, row) for row in rows] if as_rows else list(rows)
        self._position = 0
        self.rowcount = rowcount
        self.lastrowid = lastrowid
        self.description = (
            tuple((name, None, None, None, None, None, None) for name in columns)
            if columns
            else None
        )

    async def fetchone(self) -> Any:
        if self._position >= len(self._rows):
            return None
        row = self._rows[self._position]
        self._position += 1
        return row

    async def fetchmany(self, size: int = 1) -> list[Any]:
        rows = self._rows[self._position : self._position + size]
        self._position += len(rows)
        return rows

    async def fetchall(self) -> list[Any]:
        rows = self._rows[self._position :]
        self._position = len(self._rows)
        return rows

    async def close(self) -> None:
        return None

    def __aiter__(self):
        return self

    async def __anext__(self) -> Any:
        row = await self.fetchone()
        if row is None:
            raise StopAsyncIteration
        return row


class _PendingCursor:
    """What `execute()` returns: awaitable, and usable as `async with`."""

    def __init__(self, coroutine) -> None:
        self._coroutine = coroutine
        self._cursor: Cursor | None = None

    def __await__(self):
        return self._coroutine.__await__()

    async def __aenter__(self) -> Cursor:
        self._cursor = await self._coroutine
        return self._cursor

    async def __aexit__(self, *_exc: object) -> None:
        if self._cursor is not None:
            await self._cursor.close()


class RustConnection:
    """An aiosqlite-shaped connection whose SQLite is `sift_rs.Store`."""

    def __init__(self, database_path: str, store_class: type) -> None:
        self._database_path = database_path
        self._store_class = store_class
        # Named as aiosqlite names its underlying connection: None until the
        # connection is open, and None again once it is closed.
        self._connection: Any = None
        self._executor = ThreadPoolExecutor(
            max_workers=1, thread_name_prefix="sift-rs-db"
        )
        self.row_factory: Any = None

    # -- running on the connection's thread --------------------------------

    async def _run(self, function, *args: Any) -> Any:
        loop = asyncio.get_running_loop()
        return await loop.run_in_executor(
            self._executor, functools.partial(function, *args)
        )

    def _store(self) -> Any:
        if self._connection is None:
            raise ValueError("no active connection")
        return self._connection

    # -- aiosqlite surface --------------------------------------------------

    def __await__(self):
        return self._open().__await__()

    async def _open(self) -> RustConnection:
        if self._connection is None:
            self._connection = await self._run(
                self._store_class, self._database_path
            )
        return self

    async def _execute(self, sql: str, parameters: _Parameters) -> Cursor:
        store = self._store()
        # Passed through untouched: whether it binds by name (a dict) or by
        # position (any other sequence) is sqlite3's rule, applied in Rust.
        columns, rows, rowcount, lastrowid = await self._run(
            store.execute, sql, parameters
        )
        return Cursor(
            tuple(columns), rows, rowcount, lastrowid, self.row_factory is not None
        )

    def execute(self, sql: str, parameters: _Parameters = None) -> _PendingCursor:
        return _PendingCursor(self._execute(sql, parameters))

    async def executemany(
        self, sql: str, parameters: Iterable[Sequence[Any]]
    ) -> Cursor:
        total = 0
        lastrowid = 0
        for item in parameters:
            cursor = await self._execute(sql, item)
            total += max(cursor.rowcount, 0)
            lastrowid = cursor.lastrowid
        return Cursor((), [], total, lastrowid, False)

    async def commit(self) -> None:
        await self._run(self._store().commit)

    async def rollback(self) -> None:
        await self._run(self._store().rollback)

    async def close(self) -> None:
        if self._connection is None:
            self._executor.shutdown(wait=False)
            return
        store = self._connection
        try:
            await self._run(store.close)
        finally:
            self._connection = None
            self._executor.shutdown(wait=False)

    # -- SiftDB operations ----------------------------------------------------

    async def op(self, name: str, *args: Any) -> Any:
        """Run one `sift_rs.Store` operation on this connection's thread."""
        store = self._store()
        return await self._run(getattr(store, name), *args)
