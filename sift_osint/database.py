from __future__ import annotations

import asyncio
import contextlib
import json
import os
import sqlite3
from collections.abc import Collection, Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import aiosqlite
from platformdirs import user_data_path

from sift_osint import _rs
from sift_osint._rs_database import RustConnection
from sift_osint.legacy import APP_NAME, LEGACY_APP_NAME, env_value, prefer_existing
from sift_osint.result import QueryStatus

DB_FILENAME = "sift-osint.db"
LEGACY_DB_FILENAME = "sherlock.db"

MEMORY_DATABASE = ":memory:"

# The version of the database format, kept in the file's own `user_version`.
# Must equal `SCHEMA_VERSION` in crates/sift-store/src/db.rs, which says when to
# raise it: only for a change an older build would get wrong.
SCHEMA_VERSION = 1


class NewerDatabaseError(RuntimeError):
    """The database was written by a build newer than this one.

    Refused rather than opened, because this build cannot know what changed and
    would write rows the newer one reads wrongly.
    """

    def __init__(self) -> None:
        super().__init__(
            "This database was written by a newer version of sift-osint. "
            "Update sift-osint to open it."
        )


def default_database_path(environ: Mapping[str, str] | None = None) -> Path:
    """Resolve where results are stored.

    The database follows the user, not the working directory. Extractions and
    synthesised profiles are cached in it and keyed by username, so a relative
    path would start a fresh, empty database every time the tool was invoked
    from a different directory -- silently discarding that cache and scattering
    scan data across the filesystem.

    `SIFT_DB` overrides the location, mirroring `SIFT_CONFIG` in
    ai_config.
    """
    environment = os.environ if environ is None else environ
    override = env_value(environment, "DB")
    if override:
        return Path(override).expanduser()
    return prefer_existing(
        user_data_path(APP_NAME, appauthor=False) / DB_FILENAME,
        user_data_path(LEGACY_APP_NAME, appauthor=False) / LEGACY_DB_FILENAME,
    )


@dataclass(frozen=True, slots=True)
class AIExtractionJob:
    site_id: int
    username: str
    site_name: str
    response_text: str
    # The profile URL this response came from. Content extraction needs the
    # host to recognise the site's own branding in a page title, which the
    # display name alone does not cover: "Steam" does not contain "Community",
    # but `steamcommunity.com` does.
    site_url: str | None = None


@dataclass(frozen=True, slots=True)
class AIProfileEvidenceRecord:
    site_id: int
    site_name: str
    site_url: str | None
    scanned_at: str | None
    ai_extraction: str | None
    ai_extraction_contract_hash: str | None
    # Which username the row belongs to. Only set by the person query: a
    # username's own evidence is all one username, and leaving it None there
    # keeps that path exactly as it was.
    username: str | None = None


@dataclass(frozen=True, slots=True)
class SiteExtractionRecord:
    """One claimed site and whatever Pass 1 made of it.

    A superset of `AIProfileEvidenceRecord` and NOT a replacement for it: that
    one is the input to Pass 2 and is hashed, so it stays exactly as wide as
    synthesis needs. This one is for reading, and carries the two fields that
    make an extraction reviewable rather than merely present -- which model
    produced it, and the reasoning it produced on the way.

    Every field after `site_name` is nullable, and each None means something
    different: no extraction at all (never analysed), no model (row predates the
    column), no reasoning (row predates it, or the model reasons natively and
    was sent the variant prompt that has no such field).
    """

    site_id: int
    site_name: str
    site_url: str | None
    scanned_at: str | None
    ai_extraction: str | None
    ai_extraction_contract_hash: str | None
    ai_extraction_model: str | None
    ai_extraction_reasoning: str | None

    @property
    def facts(self) -> dict[str, list[str]]:
        """The extraction as a dict, or empty if there is nothing readable.

        Parsed here rather than at the call site so a row whose JSON is corrupt
        degrades to "no facts" instead of taking down whatever is drawing it.
        A stored extraction is model output that was valid when written; it is
        not a promise about what is on disk months later.
        """
        if not self.ai_extraction:
            return {}
        try:
            parsed = json.loads(self.ai_extraction)
        except (TypeError, ValueError):
            return {}
        if not isinstance(parsed, dict):
            return {}
        return {
            str(key): [str(item) for item in value]
            for key, value in parsed.items()
            if isinstance(value, list) and value
        }

    @property
    def fact_count(self) -> int:
        """How many individual values were extracted, not how many keys.

        The number someone judges a model by is how much it found, and one key
        holding four values is four facts. Counting keys would make a model that
        found four emails look identical to one that found a single name.
        """
        return sum(len(values) for values in self.facts.values())

    @property
    def analysed(self) -> bool:
        """Whether Pass 1 ever wrote a verdict for this site.

        Distinct from having facts. An analysed page that yielded nothing is a
        result; a page never sent to a model is a gap, and the two must not
        render the same way.
        """
        return self.ai_extraction is not None


@dataclass(frozen=True, slots=True)
class ProfileSummaryCache:
    profile_summary: str | None
    input_hash: str | None
    updated_at: str | None


@dataclass(frozen=True, slots=True)
class StoredUsernameOverview:
    """What the database already holds for one username."""

    total_sites: int
    claimed_sites: int
    last_scanned_at: str | None


@dataclass(frozen=True, slots=True)
class StoredUsernameListing:
    """One line of "what is in this database", for a picker.

    Carries `has_profile` rather than the profile itself: the list exists to be
    chosen from, and pass-two summaries are large enough that loading every one
    of them to draw a sidebar would read the whole table off disk to show a
    column of names.
    """

    username: str
    total_sites: int
    claimed_sites: int
    last_scanned_at: str | None
    has_profile: bool


@dataclass(frozen=True, slots=True)
class StoredPersonListing:
    """One person: a named group of stored usernames, for the picker.

    The counts are sums over the linked usernames' results. `usernames` is in
    link order so the list draws the same way every time it loads.
    """

    name: str
    usernames: tuple[str, ...]
    total_sites: int
    claimed_sites: int
    last_scanned_at: str | None
    has_profile: bool


# How hard to wait out a lock sqlite refuses to wait out itself. Two rounds of
# backoff, so ~1.1s in total before giving up rather than ~0.2s.
#
# The first budget was derived on Linux, where 8 connections creating one
# database at once measured 0 failures in 40 rounds. Windows failed it: NTFS
# takes mandatory locks and its file operations are slower, so the losers of
# the race need longer than Linux losers do. Retrying costs nothing when there
# is no contention -- the loop exits on the first attempt -- so the budget is
# sized for the slowest platform rather than the fastest.
_LOCK_RETRY_ATTEMPTS = 8
_LOCK_RETRY_BASE_SECONDS = 0.03


def _rust_store_class() -> type | None:
    """`sift_rs.Store` when the database runs on Rust, else None.

    Decided per connection, at connect time. With the switch on, every method
    below runs its SQL in Rust (`crates/sift-store`) through `RustConnection`,
    while the transaction boundaries -- the lock, the commit, the rollback on
    any failure or cancellation -- stay exactly where they are in this file.
    See `_rs_database` for why that is the split.
    """
    if not _rs.rust_enabled("database"):
        return None
    module = _rs.rust_module()
    return getattr(module, "Store", None) if module is not None else None


def connection_class() -> type:
    """The connection class `SiftDB.connect` will use right now."""
    return RustConnection if _rust_store_class() is not None else aiosqlite.Connection


class SiftDB:
    def __init__(self, database_path: str) -> None:
        self.database_path = database_path
        self.db: aiosqlite.Connection | None = None
        self._write_lock = asyncio.Lock()

    @classmethod
    async def create(cls, database_path: str) -> SiftDB:
        self = cls(database_path)
        await self.connect()
        return self

    async def connect(self) -> None:
        if self.db is not None:
            return

        # A user data directory does not exist until something writes to it,
        # and sqlite will not create intermediate directories itself.
        if self.database_path != MEMORY_DATABASE:
            Path(self.database_path).parent.mkdir(parents=True, exist_ok=True)

        store_class = _rust_store_class()
        connection: aiosqlite.Connection | RustConnection = (
            RustConnection(self.database_path, store_class)
            if store_class is not None
            else aiosqlite.connect(self.database_path)
        )
        self.db = connection

        try:
            await connection
            connection.row_factory = aiosqlite.Row
            if isinstance(connection, RustConnection):
                # The same four PRAGMAs, in the same order, with the same
                # WAL retry -- `Store::configure` in crates/sift-store.
                await connection.op("configure")
                await self._initialize_tables()
                return
            await connection.execute("PRAGMA foreign_keys = ON")
            # sqlite only marks deleted rows as free space, which leaves a
            # deleted person's pages readable in the file. This overwrites
            # them. It answers with a row, so the cursor is closed: an unread
            # one keeps an old view of the database open.
            async with connection.execute("PRAGMA secure_delete = ON") as cursor:
                await cursor.fetchall()
            # More than one connection to this file is open at a time -- the
            # results pane loads its listing on one while a delete writes on
            # another, and a scan writes while the pane reads. Under the
            # default rollback journal a reader blocks a writer's COMMIT, and
            # with no busy timeout sqlite does not wait: it raises
            # "database is locked" immediately. That is not theoretical, it is
            # `delete_username` failing mid-transaction with the usernames row
            # already deleted and the results rows not.
            #
            # WAL is the fix rather than a longer timeout, because a timeout
            # only converts the error into a stall -- the UI would freeze for
            # the length of whatever read is in flight. Under WAL readers and
            # one writer proceed concurrently and neither waits.
            #
            # The timeout stays as well, for the case WAL does not cover: two
            # WRITERS still serialise, so a scan saving results while a delete
            # commits needs somewhere to wait.
            #
            # Not applicable to `:memory:`, which has no file to journal --
            # sqlite reports "memory" back and ignores the request, so this is
            # left unguarded rather than special-cased.
            #
            # busy_timeout goes FIRST so that nothing below it can hit a lock
            # with no willingness to wait: switching journal mode takes a brief
            # exclusive lock, and `_initialize_tables()` runs DDL, which is a
            # write, so two connections opening at once do contend. At the
            # default timeout of zero the second one would fail rather than
            # wait. This ordering is a precaution reasoned from the locking
            # rules, not a fix for an observed failure -- both orders passed
            # the suite repeatedly, so do not read it as load-bearing.
            await connection.execute("PRAGMA busy_timeout = 5000")
            await self._enable_wal(connection)
            await self._initialize_tables()
        except BaseException as exc:
            try:
                await connection.rollback()
            except BaseException as cleanup_error:
                exc.add_note(
                    "Database rollback during connection cleanup also failed: "
                    f"{cleanup_error!r}"
                )

            try:
                await connection.close()
            except BaseException as cleanup_error:
                exc.add_note(
                    "Database close during connection cleanup also failed: "
                    f"{cleanup_error!r}"
                )
            finally:
                if self.db is connection:
                    self.db = None

            raise

    async def close(self) -> None:
        if self.db is not None:
            await self.db.close()
            self.db = None

    @staticmethod
    async def _enable_wal(connection: aiosqlite.Connection) -> None:
        """Put the database in WAL, tolerating a concurrent opener.

        busy_timeout does not cover this one. Changing journal mode needs a
        brief exclusive lock, and sqlite returns SQLITE_BUSY for it rather than
        waiting, so two connections creating the same database at the same
        instant can collide -- measured at 6 failures in 40 rounds once the DDL
        deadlock below was fixed.

        Retrying is enough because WAL is a property of the FILE, not of the
        connection: it is written into the database header and survives every
        close. So the race exists only at creation, and the loser only has to
        wait for the winner to finish, after which the pragma is a no-op that
        takes no lock at all.

        Ending up without WAL is not fatal and must not stop the app starting.
        The database still works under the rollback journal; readers and
        writers simply contend more, which is what busy_timeout is set for.
        """
        for attempt in range(_LOCK_RETRY_ATTEMPTS):
            try:
                # Read and closed, not just executed. This PRAGMA answers with
                # a row, and until that row is consumed the statement is still
                # running and keeps its lock or read snapshot. Dropping the
                # cursor is not enough: aiosqlite's worker thread holds the
                # last result until the next call SUCCEEDS, so if another
                # connection wrote in between, every BEGIN IMMEDIATE retry in
                # `_initialize_tables` failed against the same stale snapshot.
                async with connection.execute("PRAGMA journal_mode = WAL") as cursor:
                    await cursor.fetchone()
            except sqlite3.OperationalError:
                # Someone else may have just set it, which is the good case.
                async with connection.execute("PRAGMA journal_mode") as cursor:
                    row = await cursor.fetchone()
                if row is not None and str(row[0]).lower() == "wal":
                    return
                await asyncio.sleep(_LOCK_RETRY_BASE_SECONDS * (attempt + 1))
            else:
                return

    def _require_db(self) -> aiosqlite.Connection:
        if self.db is None:
            raise RuntimeError("Database is not connected")
        return self.db

    async def _initialize_tables(self) -> None:
        db = self._require_db()
        await self._schema_version()

        if isinstance(db, RustConnection):
            # BEGIN IMMEDIATE with the same retry, the same DDL text, the same
            # column additions in the same order (`Store::initialize_tables`).
            await db.op("initialize_tables")
            await db.commit()
            return

        rewritten = await self._erase_leftovers()

        # IMMEDIATE, because busy_timeout cannot save the DDL below. sqlite3
        # runs at isolation_level '', so these statements would otherwise go
        # inside an implicit DEFERRED transaction: the connection takes a
        # SHARED lock on its first statement and asks to upgrade on its first
        # write. Two connections both holding SHARED and both wanting to
        # upgrade is a genuine deadlock, so sqlite returns SQLITE_BUSY
        # *immediately* rather than waiting out the timeout -- waiting could
        # never resolve it. IMMEDIATE takes the write lock up front, leaving
        # no upgrade to deadlock on, and busy_timeout then applies normally.
        #
        # Measured, not reasoned: two connections opening one fresh database
        # concurrently raised "database is locked" out of here 14 times in 40
        # rounds, and 0 in 40 afterwards. The TUI does exactly this -- the
        # results pane loads its listing while a detail load or a delete opens
        # its own connection -- so it was reachable by a user, not only by the
        # suite. It is here rather than in `connect()` so the transaction sits
        # with the statements it protects, and so anything that replaces this
        # method replaces its locking too.
        # Retried for the same reason `_enable_wal` is: on a database that does
        # not exist yet, several connections can be inside CREATE at once and
        # the loser still meets SQLITE_BUSY here. Once any one of them finishes,
        # the file exists in WAL and this stops contending -- so the wait is
        # short and bounded, and measured at 0 failures in 40 rounds for 2 and
        # 3 concurrent creations where 3-way was 8 in 40 without it.
        for attempt in range(_LOCK_RETRY_ATTEMPTS):
            try:
                await db.execute("BEGIN IMMEDIATE")
            except sqlite3.OperationalError:
                if attempt == _LOCK_RETRY_ATTEMPTS - 1:
                    raise
                await asyncio.sleep(_LOCK_RETRY_BASE_SECONDS * (attempt + 1))
            else:
                break

        # Again, now that no other build can raise it.
        found_version = await self._schema_version()

        await db.execute("""
            CREATE TABLE IF NOT EXISTS usernames (
                id INTEGER PRIMARY KEY,
                username TEXT UNIQUE NOT NULL,
                profile_summary TEXT,
                profile_summary_input_hash TEXT,
                profile_summary_updated_at TIMESTAMP,
                last_scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            )
        """)

        await db.execute("""
            CREATE TABLE IF NOT EXISTS results (
                id INTEGER PRIMARY KEY,
                username_id INTEGER NOT NULL,
                site_name TEXT NOT NULL,
                site_url TEXT,
                status TEXT NOT NULL,
                status_code INTEGER,
                query_time_ms REAL,
                error_context TEXT,
                response_text TEXT,
                ai_extraction TEXT,
                ai_extraction_contract_hash TEXT,
                scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY (username_id) REFERENCES usernames(id),
                UNIQUE(username_id, site_name)
            )
        """)

        # People: a named group of usernames that one human is believed to use,
        # with one pass-two profile built across all of them. Linked by hand;
        # nothing here infers a link.
        #
        # UNIQUE(username_id) because a username belongs to AT MOST ONE person.
        # Letting it sit in two would let one account's facts count as evidence
        # for two different people, which is exactly the kind of quiet wrong
        # answer this tool exists not to give.
        await db.execute("""
            CREATE TABLE IF NOT EXISTS people (
                id INTEGER PRIMARY KEY,
                name TEXT UNIQUE NOT NULL,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                profile_summary TEXT,
                profile_summary_input_hash TEXT,
                profile_summary_updated_at TIMESTAMP
            )
        """)
        await db.execute("""
            CREATE TABLE IF NOT EXISTS person_usernames (
                person_id INTEGER NOT NULL,
                username_id INTEGER NOT NULL UNIQUE,
                linked_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (person_id, username_id),
                FOREIGN KEY (person_id) REFERENCES people(id) ON DELETE CASCADE,
                FOREIGN KEY (username_id) REFERENCES usernames(id) ON DELETE CASCADE
            )
        """)

        await self._ensure_column(
            table_name="usernames",
            column_name="profile_summary_input_hash",
            definition="TEXT",
        )
        await self._ensure_column(
            table_name="usernames",
            column_name="profile_summary_updated_at",
            definition="TIMESTAMP",
        )
        await self._ensure_column(
            table_name="results",
            column_name="ai_extraction_contract_hash",
            definition="TEXT",
        )
        # Which model produced the stored extraction. Deliberately NOT part of
        # the contract hash: a different model's extraction is still valid
        # against the current contract, so it must not be invalidated on sight
        # -- that would discard every cached extraction on disk the moment
        # anyone tried a second model, and discard it again on switching back.
        # Recorded instead so a mixed-model profile is visible rather than
        # silent. NULL means the row predates this column.
        await self._ensure_column(
            table_name="results",
            column_name="ai_extraction_model",
            definition="TEXT",
        )
        # The model's own account of HOW it read the page: one clause per
        # evidence line, in page order, each either "include VALUE as KEY" or
        # "skip: REASON". Stored so an extraction can be reviewed rather than
        # only trusted -- the extraction says what came out, this says why, and
        # it is the half that moves when the Pass 1 prompt is edited.
        #
        # NOT part of the cache contract, and the field's own schema description
        # still calls it "Transient and never stored". That wording is now
        # slightly untrue and is deliberately LEFT ALONE: the description is
        # inside `OSINTResponse.model_json_schema()`, which is hashed into
        # `pass_one_contract_hash`, so editing one string would mark every
        # cached extraction on disk as stale and silently re-extract every
        # username on the next --ai run. A stale comment is much cheaper.
        #
        # NULL means the row predates this column, OR that the model was one
        # whose native thinking cannot be turned off -- those are sent the
        # variant prompt with no reasoning field at all, so there is genuinely
        # nothing to record. The viewer distinguishes the two.
        await self._ensure_column(
            table_name="results",
            column_name="ai_extraction_reasoning",
            definition="TEXT",
        )
        # How much of the site rule actually matched. Orthogonal to status:
        # status is what was decided, confidence is how much agreed. Persisted
        # so cross-site synthesis can weight a confirmed hit above a probable
        # one instead of treating every claimed result as equally true.
        await self._ensure_column(
            table_name="results",
            column_name="confidence",
            definition="TEXT",
        )
        # HOW the site was fetched: "browser", "api", or "http". Evidence
        # provenance, not telemetry -- a hit found without a browser is weaker
        # than one found with it, because a plain request runs no JavaScript and
        # a client-rendered profile arrives without the marker the rule looks
        # for. Months later this column is the only record of which it was.
        # It also stops a cheap answer from silently satisfying the resume
        # filter for a later browser scan. NULL means the row predates it.
        await self._ensure_column(
            table_name="results",
            column_name="transport",
            definition="TEXT",
        )

        # Which fetch method each site has PROVEN correct on, written by
        # `sift-osint calibrate`. A property of the site and this network, not
        # of any username, so it is its own table rather than a results column.
        # `manifest_fingerprint` hashes the detection-relevant part of the
        # site's manifest entry, so an edited rule makes its calibration stale
        # instead of vouching for a rule it never tested.
        await db.execute("""
            CREATE TABLE IF NOT EXISTS site_calibration (
                site_name TEXT PRIMARY KEY,
                tier TEXT NOT NULL,
                reason TEXT,
                detail TEXT,
                known_user TEXT,
                calibrated_at TIMESTAMP NOT NULL,
                manifest_fingerprint TEXT NOT NULL
            )
        """)

        if found_version < SCHEMA_VERSION and rewritten:
            await db.execute(f"PRAGMA user_version = {SCHEMA_VERSION}")

        await db.commit()

    async def _erase_leftovers(self) -> bool:
        """Rewrite a file from before SCHEMA_VERSION without its deleted text.

        `Store::erase_leftovers` in crates/sift-store, which says why. False
        when that was not possible; the file then stays unstamped and the next
        open tries again.
        """
        if await self._schema_version() > 0:
            return True
        db = self._require_db()
        async with db.execute("SELECT 1 FROM sqlite_master LIMIT 1") as cursor:
            if await cursor.fetchone() is None:
                return True
        try:
            async with db.execute("VACUUM") as cursor:
                await cursor.fetchall()
        except sqlite3.Error:
            return False
        return True

    async def _schema_version(self) -> int:
        """The file's format, refused when a newer build wrote it."""
        db = self._require_db()
        async with db.execute("PRAGMA user_version") as cursor:
            row = await cursor.fetchone()
        found = int(row[0]) if row is not None else 0
        if found > SCHEMA_VERSION:
            raise NewerDatabaseError
        return found

    async def _ensure_column(
        self,
        *,
        table_name: str,
        column_name: str,
        definition: str,
    ) -> None:
        db = self._require_db()
        async with db.execute(f"PRAGMA table_info({table_name})") as cur:
            columns = await cur.fetchall()
        if any(row["name"] == column_name for row in columns):
            return
        try:
            await db.execute(
                f"ALTER TABLE {table_name} ADD COLUMN {column_name} {definition}"
            )
        except aiosqlite.OperationalError as error:
            # Losing the race is success. The check above and the ALTER below
            # are two statements, so two connections opening the same database
            # at once can both find the column missing and both try to add it --
            # the second one fails with "duplicate column name" even though the
            # column now exists, which is exactly the state this method wanted.
            #
            # Not hypothetical: the UI opens a connection for the results list
            # while a scan holds its own, and on a database created fresh that
            # raced on the first run and took the scan down with it.
            if "duplicate column name" not in str(error).lower():
                raise

    async def clear_tables(self) -> None:
        db = self._require_db()

        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    await db.op("clear_tables")
                else:
                    await db.execute("DELETE FROM person_usernames")
                    await db.execute("DELETE FROM people")
                    await db.execute("DELETE FROM results")
                    await db.execute("DELETE FROM usernames")
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def _ensure_username_id(self, username: str) -> int:
        db = self._require_db()

        if isinstance(db, RustConnection):
            return int(await db.op("get_or_create_username_id", username))

        await db.execute(
            "INSERT OR IGNORE INTO usernames (username) VALUES (?)",
            (username,),
        )

        async with db.execute(
            "SELECT id FROM usernames WHERE username = ?",
            (username,),
        ) as cur:
            row = await cur.fetchone()

        if row is None:
            raise RuntimeError(f"Failed to get username id for {username!r}")

        return int(row["id"])

    async def get_or_create_username_id(self, username: str) -> int:
        db = self._require_db()

        async with self._write_lock:
            try:
                username_id = await self._ensure_username_id(username)
                await db.commit()
                return username_id

            except BaseException:
                await db.rollback()
                raise

    async def save_result(
        self,
        username: str,
        site_name: str,
        site_url: str | None = None,
        status: str = "UNKNOWN",
        status_code: int | None = None,
        query_time_ms: float | None = None,
        error_context: str | None = None,
        response_text: str | None = None,
        ai_extraction: str | None = None,
        ai_extraction_contract_hash: str | None = None,
        force_ai_extraction: bool = False,
        confidence: str | None = None,
        transport: str | None = None,
    ) -> int:
        db = self._require_db()

        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    # The same upsert, the same extraction-clearing rules and
                    # the same profile-hash invalidation (`Store::save_result`).
                    result_id = int(
                        await db.op(
                            "save_result",
                            username,
                            site_name,
                            site_url,
                            status,
                            status_code,
                            query_time_ms,
                            error_context,
                            response_text,
                            ai_extraction,
                            ai_extraction_contract_hash,
                            force_ai_extraction,
                            confidence,
                            transport,
                        )
                    )
                    await db.commit()
                    return result_id

                username_id = await self._ensure_username_id(username)

                async with db.execute(
                    """
                    INSERT INTO results (
                        username_id,
                        site_name,
                        site_url,
                        status,
                        status_code,
                        query_time_ms,
                        error_context,
                        response_text,
                        ai_extraction,
                        ai_extraction_contract_hash,
                        confidence,
                        transport
                    )
                    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    ON CONFLICT(username_id, site_name) DO UPDATE SET
                        site_url = excluded.site_url,
                        status = excluded.status,
                        status_code = excluded.status_code,
                        query_time_ms = excluded.query_time_ms,
                        error_context = excluded.error_context,
                        response_text = excluded.response_text,
                        confidence = excluded.confidence,
                        -- Overwritten rather than preserved on purpose: the
                        -- column describes the row that is being written, so a
                        -- re-check over a different transport must say so.
                        transport = excluded.transport,
                        ai_extraction = CASE
                            WHEN excluded.ai_extraction IS NOT NULL
                                THEN excluded.ai_extraction
                            WHEN ?
                                THEN NULL
                            WHEN excluded.status IS NOT results.status
                                OR excluded.response_text IS NOT results.response_text
                                THEN NULL
                            ELSE results.ai_extraction
                        END,
                        ai_extraction_contract_hash = CASE
                            WHEN excluded.ai_extraction IS NOT NULL
                                THEN excluded.ai_extraction_contract_hash
                            WHEN ?
                                THEN NULL
                            WHEN excluded.status IS NOT results.status
                                OR excluded.response_text IS NOT results.response_text
                                THEN NULL
                            ELSE results.ai_extraction_contract_hash
                        END,
                        ai_extraction_model = CASE
                            WHEN excluded.ai_extraction IS NOT NULL
                                THEN NULL
                            WHEN ?
                                THEN NULL
                            WHEN excluded.status IS NOT results.status
                                OR excluded.response_text IS NOT results.response_text
                                THEN NULL
                            ELSE results.ai_extraction_model
                        END,
                        -- Cleared on exactly the conditions that clear the
                        -- extraction. Reasoning that outlived the extraction it
                        -- explains would be worse than none: it would describe
                        -- a reading of the page that is no longer on the row,
                        -- and the viewer would show it beside whatever came
                        -- next.
                        ai_extraction_reasoning = CASE
                            WHEN excluded.ai_extraction IS NOT NULL
                                THEN NULL
                            WHEN ?
                                THEN NULL
                            WHEN excluded.status IS NOT results.status
                                OR excluded.response_text IS NOT results.response_text
                                THEN NULL
                            ELSE results.ai_extraction_reasoning
                        END,
                        scanned_at = CURRENT_TIMESTAMP
                        RETURNING id, ai_extraction
                    """,
                    (
                        username_id,
                        site_name,
                        site_url,
                        status,
                        status_code,
                        query_time_ms,
                        error_context,
                        response_text,
                        ai_extraction,
                        (
                            ai_extraction_contract_hash
                            if ai_extraction is not None
                            else None
                        ),
                        confidence,
                        transport,
                        force_ai_extraction,
                        force_ai_extraction,
                        force_ai_extraction,
                        force_ai_extraction,
                    ),
                ) as cur:
                    row = await cur.fetchone()

                if row is None:
                    raise RuntimeError(f"Failed to get site id for {site_name!r}")

                result_id = int(row["id"])
                if row["ai_extraction"] is None or ai_extraction is not None:
                    await self._invalidate_profile_summary(username_id)
                await db.commit()
                return result_id

            except BaseException:
                await db.rollback()
                raise

    async def get_pending_ai_extraction_ids(
        self,
        username: str,
        *,
        contract_hash: str,
    ) -> list[int]:
        db = self._require_db()

        if isinstance(db, RustConnection):
            return list(
                await db.op("get_pending_ai_extraction_ids", username, contract_hash)
            )

        async with db.execute(
            """
            SELECT r.id
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND (
                    r.ai_extraction IS NULL
                    OR r.ai_extraction_contract_hash IS NOT ?
                )
                AND r.status = ?
                AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
            ORDER BY r.id
            """,
            (username, contract_hash, str(QueryStatus.CLAIMED)),
        ) as cur:
            rows = await cur.fetchall()

        return [int(row["id"]) for row in rows]

    async def get_ai_extraction_job(
        self,
        site_id: int,
        *,
        contract_hash: str,
    ) -> AIExtractionJob | None:
        db = self._require_db()

        if isinstance(db, RustConnection):
            async with self._write_lock:
                try:
                    # Clears a stale extraction itself; commit is a no-op when
                    # nothing was written.
                    job = await db.op("get_ai_extraction_job", site_id, contract_hash)
                    await db.commit()
                except BaseException:
                    await db.rollback()
                    raise
            if job is None:
                return None
            job_id, job_username, job_site, job_text, job_url = job
            return AIExtractionJob(
                site_id=job_id,
                username=job_username,
                site_name=job_site,
                response_text=job_text,
                site_url=job_url,
            )

        async with self._write_lock:
            try:
                async with db.execute(
                    """
                    SELECT
                        r.id,
                        r.username_id,
                        u.username,
                        r.site_name,
                        r.site_url,
                        r.response_text,
                        r.ai_extraction_contract_hash
                    FROM results r
                    JOIN usernames u
                        ON u.id = r.username_id
                    WHERE r.id = ?
                        AND (
                            r.ai_extraction IS NULL
                            OR r.ai_extraction_contract_hash IS NOT ?
                        )
                        AND r.status = ?
                        AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
                    """,
                    (site_id, contract_hash, str(QueryStatus.CLAIMED)),
                ) as cur:
                    row = await cur.fetchone()

                if row is None:
                    return None

                if row["ai_extraction_contract_hash"] != contract_hash:
                    await db.execute(
                        """
                        UPDATE results
                        SET
                            ai_extraction = NULL,
                            ai_extraction_contract_hash = NULL,
                            ai_extraction_model = NULL,
                            ai_extraction_reasoning = NULL
                        WHERE id = ?
                        """,
                        (site_id,),
                    )
                    await self._invalidate_profile_summary(int(row["username_id"]))
                    await db.commit()

            except BaseException:
                await db.rollback()
                raise

        return AIExtractionJob(
            site_id=int(row["id"]),
            username=str(row["username"]),
            site_name=str(row["site_name"]),
            response_text=str(row["response_text"]),
            site_url=(
                str(row["site_url"]) if row["site_url"] is not None else None
            ),
        )

    async def update_result_ai_extraction(
        self,
        site_id: int,
        ai_extraction: str,
        *,
        contract_hash: str,
        model_key: str,
        reasoning: str | None = None,
    ) -> None:
        """Store one site's extraction, and how the model got there.

        `reasoning` defaults to None so every existing caller keeps working and
        so the two cases that genuinely have none stay honest: a page that
        reduced to nothing was never sent to a model at all, and a model whose
        native thinking cannot be disabled is sent the variant prompt, which has
        no reasoning field. Written as NULL rather than "" for both, so the
        viewer can tell "not recorded" from "the model said nothing".
        """
        db = self._require_db()

        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    await db.op(
                        "update_result_ai_extraction",
                        site_id,
                        ai_extraction,
                        contract_hash,
                        model_key,
                        reasoning,
                    )
                    await db.commit()
                    return

                async with db.execute(
                    """
                    UPDATE results
                    SET
                        ai_extraction = ?,
                        ai_extraction_contract_hash = ?,
                        ai_extraction_model = ?,
                        ai_extraction_reasoning = ?
                    WHERE id = ?
                    """,
                    (
                        ai_extraction,
                        contract_hash,
                        model_key,
                        reasoning or None,
                        site_id,
                    ),
                ) as cur:
                    if cur.rowcount == 0:
                        raise RuntimeError(f"Failed to update AI extraction for site id {site_id!r}")

                async with db.execute(
                    "SELECT username_id FROM results WHERE id = ?", (site_id,)
                ) as cur:
                    owner = await cur.fetchone()
                if owner is not None:
                    await self._invalidate_profile_summary(int(owner["username_id"]))
                await db.commit()

            except BaseException:
                await db.rollback()
                raise

    async def update_username_profile_summary(
        self,
        username: str,
        profile_summary: str,
        input_hash: str | None = None,
    ) -> None:
        db = self._require_db()

        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    await db.op(
                        "update_username_profile_summary",
                        username,
                        profile_summary,
                        input_hash,
                    )
                    await db.commit()
                    return

                await db.execute(
                    """
                    INSERT INTO usernames (
                        username,
                        profile_summary,
                        profile_summary_input_hash,
                        profile_summary_updated_at
                    )
                    VALUES (?, ?, ?, CURRENT_TIMESTAMP)
                    ON CONFLICT(username) DO UPDATE SET
                        profile_summary = excluded.profile_summary,
                        profile_summary_input_hash = excluded.profile_summary_input_hash,
                        profile_summary_updated_at = CURRENT_TIMESTAMP
                    """,
                    (username, profile_summary, input_hash),
                )
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def get_ai_profile_evidence(
        self,
        username: str,
    ) -> list[AIProfileEvidenceRecord]:
        db = self._require_db()
        if isinstance(db, RustConnection):
            return [
                AIProfileEvidenceRecord(*record)
                for record in await db.op("get_ai_profile_evidence", username)
            ]
        async with db.execute(
            """
            SELECT
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND r.status = ?
                AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
            ORDER BY r.id
            """,
            (username, str(QueryStatus.CLAIMED)),
        ) as cur:
            rows = await cur.fetchall()

        return [
            AIProfileEvidenceRecord(
                site_id=int(row["id"]),
                site_name=str(row["site_name"]),
                site_url=str(row["site_url"]) if row["site_url"] is not None else None,
                scanned_at=(
                    str(row["scanned_at"])
                    if row["scanned_at"] is not None
                    else None
                ),
                ai_extraction=(
                    str(row["ai_extraction"])
                    if row["ai_extraction"] is not None
                    else None
                ),
                ai_extraction_contract_hash=(
                    str(row["ai_extraction_contract_hash"])
                    if row["ai_extraction_contract_hash"] is not None
                    else None
                ),
            )
            for row in rows
        ]

    async def get_site_extractions(
        self,
        username: str,
    ) -> list[SiteExtractionRecord]:
        """Every claimed site for a username, with its extraction if it has one.

        DELIBERATELY SEPARATE FROM `get_ai_profile_evidence`, which looks almost
        identical and must not be reused here. That one is the INPUT TO PASS 2,
        and its rows are covered by `compute_synthesis_input_hash` -- adding the
        model and the reasoning to it would change the synthesis input for every
        username on disk and invalidate every cached profile, to feed a viewer
        that only reads. Two queries over the same table is the cheap half of
        that trade.

        Returns sites with NO extraction too. "This site was found and nothing
        was extracted from it" is a fact about the run, and a list that silently
        omitted those rows would make a model that extracted from 8 of 149 sites
        look like one that was only ever asked about 8.
        """
        db = self._require_db()
        if isinstance(db, RustConnection):
            return [
                SiteExtractionRecord(*record)
                for record in await db.op("get_site_extractions", username)
            ]
        async with db.execute(
            """
            SELECT
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash,
                r.ai_extraction_model,
                r.ai_extraction_reasoning
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND r.status = ?
            ORDER BY r.site_name COLLATE NOCASE
            """,
            (username, str(QueryStatus.CLAIMED)),
        ) as cur:
            rows = await cur.fetchall()

        def text(row: Any, column: str) -> str | None:
            value = row[column]
            return str(value) if value is not None else None

        return [
            SiteExtractionRecord(
                site_id=int(row["id"]),
                site_name=str(row["site_name"]),
                site_url=text(row, "site_url"),
                scanned_at=text(row, "scanned_at"),
                ai_extraction=text(row, "ai_extraction"),
                ai_extraction_contract_hash=text(
                    row, "ai_extraction_contract_hash"
                ),
                ai_extraction_model=text(row, "ai_extraction_model"),
                ai_extraction_reasoning=text(row, "ai_extraction_reasoning"),
            )
            for row in rows
        ]

    async def get_extraction_model_counts(
        self,
        username: str,
    ) -> dict[str | None, int]:
        """Count stored extractions per model that produced them.

        The key is the model, or None for rows written before the model was
        recorded. Rows with no extraction at all are excluded: they have
        nothing to attribute, and counting them would make every unscanned
        site look like unrecorded provenance.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            return dict(await db.op("get_extraction_model_counts", username))

        async with db.execute(
            """
            SELECT
                r.ai_extraction_model AS model,
                COUNT(*) AS extraction_count
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND r.ai_extraction IS NOT NULL
            GROUP BY r.ai_extraction_model
            """,
            (username,),
        ) as cur:
            rows = await cur.fetchall()

        return {
            (str(row["model"]) if row["model"] is not None else None): int(
                row["extraction_count"]
            )
            for row in rows
        }

    async def get_profile_summary_cache(
        self,
        username: str,
    ) -> ProfileSummaryCache | None:
        db = self._require_db()
        if isinstance(db, RustConnection):
            cached = await db.op("get_profile_summary_cache", username)
            return None if cached is None else ProfileSummaryCache(*cached)
        async with db.execute(
            """
            SELECT
                profile_summary,
                profile_summary_input_hash,
                profile_summary_updated_at
            FROM usernames
            WHERE username = ?
            """,
            (username,),
        ) as cur:
            row = await cur.fetchone()

        if row is None:
            return None
        return ProfileSummaryCache(
            profile_summary=(
                str(row["profile_summary"])
                if row["profile_summary"] is not None
                else None
            ),
            input_hash=(
                str(row["profile_summary_input_hash"])
                if row["profile_summary_input_hash"] is not None
                else None
            ),
            updated_at=(
                str(row["profile_summary_updated_at"])
                if row["profile_summary_updated_at"] is not None
                else None
            ),
        )

    async def invalidate_username_profile_summary(self, username: str) -> None:
        db = self._require_db()
        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    await db.op("invalidate_username_profile_summary", username)
                else:
                    await db.execute(
                        """
                        UPDATE usernames
                        SET profile_summary_input_hash = NULL
                        WHERE username = ?
                        """,
                        (username,),
                    )
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def _invalidate_profile_summary(self, username_id: int) -> None:
        db = self._require_db()
        await db.execute(
            """
            UPDATE usernames
            SET
                profile_summary_input_hash = NULL
            WHERE id = ?
            """,
            (username_id,),
        )
        # And the profile of the person this username is part of, if any: that
        # profile was built from the same extraction. The input hash would catch
        # the change on its own; clearing it here keeps "a write that touches an
        # extraction invalidates every profile built from it" a database rule
        # rather than something a caller has to remember.
        await db.execute(
            """
            UPDATE people
            SET profile_summary_input_hash = NULL
            WHERE id = (
                SELECT person_id FROM person_usernames WHERE username_id = ?
            )
            """,
            (username_id,),
        )

    async def get_username_by_id(self, username_id: int) -> str | None:
        db = self._require_db()

        if isinstance(db, RustConnection):
            found, username = await db.op("get_username_by_id", username_id)
            return username if found else None

        async with db.execute(
            "SELECT username FROM usernames WHERE id = ?",
            (username_id,),
        ) as cur:
            row = await cur.fetchone()

        return row["username"] if row else None

    async def get_username_overview(
        self,
        username: str,
    ) -> StoredUsernameOverview | None:
        """Summarise stored results, or None when the username is unknown.

        `last_scanned_at` comes from the results rather than
        `usernames.last_scanned_at`, which is written once on insert and never
        updated — it records when the username was first seen, so reporting it
        as the scan date would be wrong.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            overview = await db.op("get_username_overview", username)
            return None if overview is None else StoredUsernameOverview(*overview)

        async with db.execute(
            """
            SELECT
                COUNT(*) AS total_sites,
                SUM(CASE WHEN r.status = ? THEN 1 ELSE 0 END) AS claimed_sites,
                MAX(r.scanned_at) AS last_scanned_at
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
            """,
            (str(QueryStatus.CLAIMED), username),
        ) as cur:
            row = await cur.fetchone()

        if row is None or not row["total_sites"]:
            return None

        return StoredUsernameOverview(
            total_sites=int(row["total_sites"]),
            claimed_sites=int(row["claimed_sites"] or 0),
            last_scanned_at=row["last_scanned_at"],
        )

    async def list_usernames(self) -> list[StoredUsernameListing]:
        """Every username with stored results, most recently scanned first.

        Scan date comes from `MAX(results.scanned_at)` for the same reason
        `get_username_overview` uses it: `usernames.last_scanned_at` is written
        once on insert and never updated, so it answers "first seen", and a
        list sorted by it would put a username scanned this morning below one
        first seen last year and never touched since.

        A username row with no results is excluded by the join. That is
        deliberate -- one can exist after an interrupted scan, and offering a
        name whose detail view is empty is worse than not offering it.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            return [
                StoredUsernameListing(*listing)
                for listing in await db.op("list_usernames")
            ]

        async with db.execute(
            """
            SELECT
                u.username AS username,
                COUNT(r.id) AS total_sites,
                SUM(CASE WHEN r.status = ? THEN 1 ELSE 0 END) AS claimed_sites,
                MAX(r.scanned_at) AS last_scanned_at,
                u.profile_summary IS NOT NULL AS has_profile
            FROM usernames u
            JOIN results r
                ON u.id = r.username_id
            GROUP BY u.id, u.username, u.profile_summary
            ORDER BY MAX(r.scanned_at) DESC, u.username ASC
            """,
            (str(QueryStatus.CLAIMED),),
        ) as cur:
            rows = await cur.fetchall()

        return [
            StoredUsernameListing(
                username=row["username"],
                total_sites=int(row["total_sites"] or 0),
                claimed_sites=int(row["claimed_sites"] or 0),
                last_scanned_at=row["last_scanned_at"],
                has_profile=bool(row["has_profile"]),
            )
            for row in rows
        ]

    async def delete_username(self, username: str) -> int:
        """Erase everything stored for one username. Returns rows removed.

        Both tables, in one transaction. Deleting the results and leaving the
        `usernames` row would keep the name, its first-seen date and its stored
        pass-two profile on disk -- which for a tool whose subject is people is
        not a tidy-up detail: someone asking to remove a person's record means
        the record, not most of it.

        Returns the number of RESULT rows removed, because that is the figure
        the caller showed the user when asking them to confirm.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            # Same shape as below: no write lock, and commit without a
            # rollback on failure, exactly as the Python path does it.
            removed = int(await db.op("delete_username", username))
            await db.commit()
            await self._empty_wal(db)
            return removed

        async with db.execute(
            "SELECT id FROM usernames WHERE username = ?", (username,)
        ) as cur:
            row = await cur.fetchone()
        if row is None:
            return 0

        username_id = int(row["id"])
        async with db.execute(
            "SELECT COUNT(*) AS n FROM results WHERE username_id = ?",
            (username_id,),
        ) as cur:
            counted = await cur.fetchone()
        removed = int(counted["n"]) if counted is not None else 0

        # The person loses this username's evidence, so its profile is stale;
        # then the link goes, so a person never points at a deleted username.
        await self._invalidate_profile_summary(username_id)
        await db.execute(
            "DELETE FROM person_usernames WHERE username_id = ?", (username_id,)
        )
        await db.execute("DELETE FROM results WHERE username_id = ?", (username_id,))
        await db.execute("DELETE FROM usernames WHERE id = ?", (username_id,))
        await db.commit()
        await self._empty_wal(db)
        return removed

    @staticmethod
    async def _empty_wal(db: aiosqlite.Connection | RustConnection) -> None:
        """Move the write-ahead log into the database file and empty it.

        The log keeps the old copy of every page it has seen, so a delete is
        not off the disk until this has run. Best effort: the delete is already
        committed, so a connection still reading must not turn it into an
        error. sqlite empties the log itself when the last connection closes.
        """
        with contextlib.suppress(sqlite3.OperationalError):
            async with db.execute("PRAGMA wal_checkpoint(TRUNCATE)") as cursor:
                await cursor.fetchall()

    async def delete_retired_sites(
        self,
        username: str,
        known_site_names: Collection[str],
    ) -> int:
        """Drop stored results for sites the manifest no longer contains.

        A username's record accumulates across manifests. When the site list
        changed the old rows were never removed, so a name scanned under both
        the legacy manifest and WMN ends up holding the union of the two -- and
        because the two spell sites differently, the union carries duplicates
        (`Threads` and `threads`, `CodePen` and `Codepen`) plus hundreds of
        sites nothing checks any more. Every count downstream reads that union:
        the scan summary, `show`, the exports.

        Called on a full re-scan, which is the moment it is safe. A re-scan
        rewrites every row for a site the manifest still has, so the only rows
        this can reach are ones the run would leave untouched and stale.

        WHY NOT DELETE THE WHOLE USERNAME instead, which is the obvious way to
        start a scan over: for a completed re-scan the end state is identical,
        and for everything else it is worse. Wiping the record takes the stored
        pass-two profile and every AI extraction with it, and a re-scan without
        analysis rebuilds neither -- so "start over" would silently cost work a
        model spent minutes on. An interrupted re-scan would leave the record
        emptied and only partly refilled, which is worse than the state it was
        asked to improve.

        `known_site_names` is the COMPLETE manifest, before the NSFW filter and
        before any `--site` narrowing. Passing the filtered scan set would make
        this delete the NSFW results of an earlier `--nsfw` run, and rows this
        run merely did not look at are not retired.

        An empty `known_site_names` is treated as "unknown", not "nothing is
        known": a manifest that failed to load must not read as every site
        having been retired. Returns the number of rows removed.
        """
        if not known_site_names:
            return 0

        db = self._require_db()

        if isinstance(db, RustConnection):
            # Reads and deletes in one Rust call, so it runs under the lock;
            # the empty-set rule is enforced on both sides of the bridge.
            names = [name for name in known_site_names if isinstance(name, str)]
            async with self._write_lock:
                try:
                    removed = int(
                        await db.op("delete_retired_sites", username, names)
                    )
                    await db.commit()
                except BaseException:
                    await db.rollback()
                    raise
            return removed

        async with db.execute(
            "SELECT id FROM usernames WHERE username = ?", (username,)
        ) as cur:
            row = await cur.fetchone()
        if row is None:
            return 0
        username_id = int(row["id"])

        async with db.execute(
            "SELECT site_name FROM results WHERE username_id = ?",
            (username_id,),
        ) as cur:
            stored = await cur.fetchall()

        keep = set(known_site_names)
        retired = [
            (username_id, site["site_name"])
            for site in stored
            if site["site_name"] not in keep
        ]
        if not retired:
            return 0

        # One statement per row rather than a `NOT IN (...)` over the whole
        # manifest: that would be 700+ bound parameters against a limit this
        # code does not control, and the retired set is the small one anyway.
        async with self._write_lock:
            try:
                await db.executemany(
                    "DELETE FROM results WHERE username_id = ? AND site_name = ?",
                    retired,
                )
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

        return len(retired)

    async def get_site_latencies(self, timeout_seconds: float) -> dict[str, float]:
        """Mean seconds each site took across every stored scan, by site name.

        Used only to decide which sites to start first. Pooled across usernames
        on purpose: how long a site takes is a property of the site, and a
        username scanned for the first time still benefits from what earlier
        ones taught.

        A row that timed out has no elapsed time (it never got a response), yet
        it is the slowest evidence there is -- counted at `timeout_seconds`
        rather than dropped, or a site that never answers would look like one
        with no history. NB: `query_time_ms` holds SECONDS despite its name
        (it is `elapsed` from the engine), and this returns the same unit.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            return dict(await db.op("get_site_latencies", float(timeout_seconds)))

        async with db.execute(
            """
            SELECT
                site_name,
                AVG(
                    CASE
                        WHEN query_time_ms IS NOT NULL THEN query_time_ms
                        WHEN error_context = 'Timeout Error' THEN ?
                    END
                ) AS mean_seconds
            FROM results
            GROUP BY site_name
            HAVING mean_seconds IS NOT NULL
            """,
            (float(timeout_seconds),),
        ) as cur:
            rows = await cur.fetchall()

        return {row["site_name"]: float(row["mean_seconds"]) for row in rows}

    async def save_calibration(
        self,
        *,
        site_name: str,
        tier: str,
        manifest_fingerprint: str,
        calibrated_at: str,
        reason: str | None = None,
        detail: str | None = None,
        known_user: str | None = None,
    ) -> None:
        """Record one site's calibration, replacing any earlier one.

        `calibrated_at` is an ISO-8601 UTC timestamp supplied by the caller
        rather than CURRENT_TIMESTAMP, so freshness is judged by the same clock
        that wrote it and tests can pin it.
        """
        db = self._require_db()

        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    await db.op(
                        "save_calibration",
                        site_name,
                        tier,
                        manifest_fingerprint,
                        calibrated_at,
                        reason,
                        detail,
                        known_user,
                    )
                    await db.commit()
                    return

                await db.execute(
                    """
                    INSERT INTO site_calibration (
                        site_name, tier, reason, detail, known_user,
                        calibrated_at, manifest_fingerprint
                    )
                    VALUES (?, ?, ?, ?, ?, ?, ?)
                    ON CONFLICT(site_name) DO UPDATE SET
                        tier = excluded.tier,
                        reason = excluded.reason,
                        detail = excluded.detail,
                        known_user = excluded.known_user,
                        calibrated_at = excluded.calibrated_at,
                        manifest_fingerprint = excluded.manifest_fingerprint
                    """,
                    (
                        site_name,
                        tier,
                        reason,
                        detail,
                        known_user,
                        calibrated_at,
                        manifest_fingerprint,
                    ),
                )
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def delete_calibration(self, site_name: str) -> bool:
        """Forget one site's calibration. Returns whether a row was removed.

        Used when a scan's canary catches the cheap tier lying: the known user
        it was proven on now reads ABSENT. Deleted rather than rewritten as
        `browser`, because nothing has PROVEN the browser right on this site
        either -- an uncalibrated site already routes to the browser, and the
        next `calibrate` retests it from scratch instead of inheriting a tier
        nobody tested.
        """
        db = self._require_db()

        async with self._write_lock:
            try:
                if isinstance(db, RustConnection):
                    removed = bool(await db.op("delete_calibration", site_name))
                else:
                    cursor = await db.execute(
                        "DELETE FROM site_calibration WHERE site_name = ?",
                        (site_name,),
                    )
                    removed = cursor.rowcount > 0
                await db.commit()
            except BaseException:
                await db.rollback()
                raise
        return removed

    async def get_calibrations(self) -> dict[str, dict[str, Any]]:
        """Every stored site calibration, keyed by site name.

        Returned whole and unfiltered: whether a row is still usable depends on
        the manifest the caller loaded, which this layer does not see -- see
        `calibration.is_calibration_fresh`.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            return {
                row["site_name"]: row for row in await db.op("get_calibrations")
            }

        async with db.execute(
            """
            SELECT
                site_name, tier, reason, detail, known_user,
                calibrated_at, manifest_fingerprint
            FROM site_calibration
            """
        ) as cur:
            rows = await cur.fetchall()

        return {row["site_name"]: dict(row) for row in rows}

    async def get_saved_results(self, username: str) -> dict[str, dict[str, Any]]:
        """Return stored results for a username, keyed by site name.

        The scan uses the keys to decide what to skip and the rows to rebuild a
        report covering the skipped sites, so both come from one query.

        Deliberately does not select response_text. The column holds whole
        pages, and the only consumers of this data are the terminal report and
        the exports, neither of which reads it. Loading it would mean pulling
        several hundred documents off disk to display a list of URLs.
        """
        db = self._require_db()

        if isinstance(db, RustConnection):
            return {
                row["site_name"]: row
                for row in await db.op("get_saved_results", username)
            }

        async with db.execute(
            """
            SELECT
                r.site_name,
                r.site_url,
                r.status,
                r.status_code,
                r.query_time_ms,
                r.error_context,
                r.confidence,
                r.transport,
                r.scanned_at
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
            """,
            (username,),
        ) as cur:
            rows = await cur.fetchall()

        return {row["site_name"]: dict(row) for row in rows}

    # ------------------------------------------------------------------
    # People
    #
    # A person groups usernames that one human is believed to use, and owns one
    # pass-two profile built across all of them. Every write here is explicit
    # and named; nothing links usernames on its own. Deleting a person removes
    # the group and its profile and NEVER the usernames or their results --
    # the opposite of `delete_username`, which is why the two are separate
    # methods with separate confirmations.
    # ------------------------------------------------------------------

    async def _person_id(self, name: str) -> int | None:
        db = self._require_db()
        async with db.execute("SELECT id FROM people WHERE name = ?", (name,)) as cur:
            row = await cur.fetchone()
        return int(row["id"]) if row is not None else None

    async def _username_id(self, username: str) -> int | None:
        db = self._require_db()
        async with db.execute(
            "SELECT id FROM usernames WHERE username = ?", (username,)
        ) as cur:
            row = await cur.fetchone()
        return int(row["id"]) if row is not None else None

    async def _invalidate_person(self, person_id: int) -> None:
        db = self._require_db()
        await db.execute(
            "UPDATE people SET profile_summary_input_hash = NULL WHERE id = ?",
            (person_id,),
        )

    async def create_person(self, name: str) -> None:
        """Create an empty person. Raises `PersonError` if the name is taken."""
        name = _person_name(name)
        db = self._require_db()
        async with self._write_lock:
            try:
                if await self._person_id(name) is not None:
                    raise PersonError(f"a person called {name!r} already exists")
                await db.execute("INSERT INTO people (name) VALUES (?)", (name,))
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def rename_person(self, old: str, new: str) -> None:
        new = _person_name(new)
        db = self._require_db()
        async with self._write_lock:
            try:
                person_id = await self._person_id(old)
                if person_id is None:
                    raise PersonError(f"no person called {old!r}")
                if new != old and await self._person_id(new) is not None:
                    raise PersonError(f"a person called {new!r} already exists")
                await db.execute(
                    "UPDATE people SET name = ? WHERE id = ?", (new, person_id)
                )
                # The stored profile carries the name it was built under, and the
                # name is part of its input hash, so a rename makes it stale.
                await self._invalidate_person(person_id)
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def delete_person(self, name: str) -> list[str]:
        """Remove a person and its profile. Returns the usernames it held.

        The usernames and every result stored for them are kept. That is the
        promise the confirmation makes, and the return value is what it names.
        """
        db = self._require_db()
        async with self._write_lock:
            try:
                person_id = await self._person_id(name)
                if person_id is None:
                    return []
                usernames = await self._person_usernames(person_id)
                await db.execute(
                    "DELETE FROM person_usernames WHERE person_id = ?", (person_id,)
                )
                await db.execute("DELETE FROM people WHERE id = ?", (person_id,))
                await db.commit()
                return usernames
            except BaseException:
                await db.rollback()
                raise

    async def link_username(self, name: str, username: str) -> None:
        """Add a stored username to a person.

        Refused, rather than silently moved, when the username already belongs
        to a different person: moving it changes what two profiles say, and the
        caller should have to ask for that by unlinking first.
        """
        db = self._require_db()
        async with self._write_lock:
            try:
                person_id = await self._person_id(name)
                if person_id is None:
                    raise PersonError(f"no person called {name!r}")
                username_id = await self._username_id(username)
                if username_id is None:
                    raise PersonError(f"nothing is stored for {username!r}")
                async with db.execute(
                    """
                    SELECT p.id, p.name
                    FROM person_usernames pu
                    JOIN people p ON p.id = pu.person_id
                    WHERE pu.username_id = ?
                    """,
                    (username_id,),
                ) as cur:
                    owner = await cur.fetchone()
                if owner is not None:
                    if int(owner["id"]) == person_id:
                        return
                    raise PersonError(
                        f"{username!r} already belongs to {owner['name']!r}; "
                        "remove it from there first"
                    )
                await db.execute(
                    "INSERT INTO person_usernames (person_id, username_id) VALUES (?, ?)",
                    (person_id, username_id),
                )
                await self._invalidate_person(person_id)
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def unlink_username(self, name: str, username: str) -> bool:
        """Remove a username from a person. Returns whether a link was removed."""
        db = self._require_db()
        async with self._write_lock:
            try:
                person_id = await self._person_id(name)
                username_id = await self._username_id(username)
                if person_id is None or username_id is None:
                    return False
                async with db.execute(
                    "DELETE FROM person_usernames WHERE person_id = ? AND username_id = ?",
                    (person_id, username_id),
                ) as cur:
                    removed = cur.rowcount > 0
                if removed:
                    await self._invalidate_person(person_id)
                await db.commit()
                return removed
            except BaseException:
                await db.rollback()
                raise

    async def _person_usernames(self, person_id: int) -> list[str]:
        db = self._require_db()
        async with db.execute(
            """
            SELECT u.username
            FROM person_usernames pu
            JOIN usernames u ON u.id = pu.username_id
            WHERE pu.person_id = ?
            ORDER BY pu.linked_at, u.username
            """,
            (person_id,),
        ) as cur:
            rows = await cur.fetchall()
        return [str(row["username"]) for row in rows]

    async def get_person_usernames(self, name: str) -> list[str] | None:
        """The usernames linked to a person, or None if there is no such person."""
        person_id = await self._person_id(name)
        if person_id is None:
            return None
        return await self._person_usernames(person_id)

    async def get_person_of(self, username: str) -> str | None:
        """The person a username belongs to, if any."""
        db = self._require_db()
        async with db.execute(
            """
            SELECT p.name
            FROM person_usernames pu
            JOIN people p ON p.id = pu.person_id
            JOIN usernames u ON u.id = pu.username_id
            WHERE u.username = ?
            """,
            (username,),
        ) as cur:
            row = await cur.fetchone()
        return str(row["name"]) if row is not None else None

    async def list_people(self) -> list[StoredPersonListing]:
        """Every person, most recently scanned first, people with no scans last."""
        db = self._require_db()
        async with db.execute(
            """
            SELECT
                p.id AS id,
                p.name AS name,
                p.profile_summary IS NOT NULL AS has_profile,
                COUNT(r.id) AS total_sites,
                SUM(CASE WHEN r.status = ? THEN 1 ELSE 0 END) AS claimed_sites,
                MAX(r.scanned_at) AS last_scanned_at
            FROM people p
            LEFT JOIN person_usernames pu ON pu.person_id = p.id
            LEFT JOIN results r ON r.username_id = pu.username_id
            GROUP BY p.id, p.name, p.profile_summary
            ORDER BY MAX(r.scanned_at) IS NULL, MAX(r.scanned_at) DESC, p.name ASC
            """,
            (str(QueryStatus.CLAIMED),),
        ) as cur:
            rows = await cur.fetchall()
        listings = []
        for row in rows:
            listings.append(
                StoredPersonListing(
                    name=str(row["name"]),
                    usernames=tuple(await self._person_usernames(int(row["id"]))),
                    total_sites=int(row["total_sites"] or 0),
                    claimed_sites=int(row["claimed_sites"] or 0),
                    last_scanned_at=row["last_scanned_at"],
                    has_profile=bool(row["has_profile"]),
                )
            )
        return listings

    async def get_person_profile_evidence(
        self,
        name: str,
    ) -> list[AIProfileEvidenceRecord]:
        """Pass 2 input for a person: every linked username's claimed pages.

        The same rows `get_ai_profile_evidence` returns for each username, with
        the username attached. `results.id` is unique across usernames, so the
        site id stays a valid key for provenance.
        """
        db = self._require_db()
        async with db.execute(
            """
            SELECT
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash,
                u.username
            FROM people p
            JOIN person_usernames pu ON pu.person_id = p.id
            JOIN usernames u ON u.id = pu.username_id
            JOIN results r ON r.username_id = u.id
            WHERE p.name = ?
                AND r.status = ?
                AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
            ORDER BY r.id
            """,
            (name, str(QueryStatus.CLAIMED)),
        ) as cur:
            rows = await cur.fetchall()

        def text(row: Any, column: str) -> str | None:
            value = row[column]
            return str(value) if value is not None else None

        return [
            AIProfileEvidenceRecord(
                site_id=int(row["id"]),
                site_name=str(row["site_name"]),
                site_url=text(row, "site_url"),
                scanned_at=text(row, "scanned_at"),
                ai_extraction=text(row, "ai_extraction"),
                ai_extraction_contract_hash=text(row, "ai_extraction_contract_hash"),
                username=str(row["username"]),
            )
            for row in rows
        ]

    async def get_person_profile_cache(self, name: str) -> ProfileSummaryCache | None:
        db = self._require_db()
        async with db.execute(
            """
            SELECT profile_summary, profile_summary_input_hash, profile_summary_updated_at
            FROM people
            WHERE name = ?
            """,
            (name,),
        ) as cur:
            row = await cur.fetchone()
        if row is None:
            return None
        return ProfileSummaryCache(
            profile_summary=(
                str(row["profile_summary"]) if row["profile_summary"] is not None else None
            ),
            input_hash=(
                str(row["profile_summary_input_hash"])
                if row["profile_summary_input_hash"] is not None
                else None
            ),
            updated_at=(
                str(row["profile_summary_updated_at"])
                if row["profile_summary_updated_at"] is not None
                else None
            ),
        )

    async def update_person_profile_summary(
        self,
        name: str,
        profile_summary: str,
        input_hash: str | None = None,
    ) -> None:
        db = self._require_db()
        async with self._write_lock:
            try:
                async with db.execute(
                    """
                    UPDATE people
                    SET
                        profile_summary = ?,
                        profile_summary_input_hash = ?,
                        profile_summary_updated_at = CURRENT_TIMESTAMP
                    WHERE name = ?
                    """,
                    (profile_summary, input_hash, name),
                ) as cur:
                    if cur.rowcount == 0:
                        raise PersonError(f"no person called {name!r}")
                await db.commit()
            except BaseException:
                await db.rollback()
                raise

    async def invalidate_person_profile_summary(self, name: str) -> None:
        db = self._require_db()
        async with self._write_lock:
            try:
                await db.execute(
                    "UPDATE people SET profile_summary_input_hash = NULL WHERE name = ?",
                    (name,),
                )
                await db.commit()
            except BaseException:
                await db.rollback()
                raise


    async def get_person_map(self) -> dict[str, str]:
        """Username -> the person it is linked to, for every linked username."""
        db = self._require_db()
        async with db.execute(
            """
            SELECT u.username, p.name
            FROM person_usernames pu
            JOIN people p ON p.id = pu.person_id
            JOIN usernames u ON u.id = pu.username_id
            """
        ) as cur:
            rows = await cur.fetchall()
        return {str(row["username"]): str(row["name"]) for row in rows}

    async def get_all_site_extractions(self) -> dict[str, list[SiteExtractionRecord]]:
        """Every username's claimed sites with their extractions, in one read.

        The input to link suggestions, which compare every username against
        every other and so need them all at once. Same rows as
        `get_site_extractions`, without its per-username round trip.
        """
        db = self._require_db()
        async with db.execute(
            """
            SELECT
                u.username,
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash,
                r.ai_extraction_model,
                r.ai_extraction_reasoning
            FROM results r
            JOIN usernames u ON u.id = r.username_id
            WHERE r.status = ?
            ORDER BY u.username, r.site_name COLLATE NOCASE
            """,
            (str(QueryStatus.CLAIMED),),
        ) as cur:
            rows = await cur.fetchall()

        def text(row: Any, column: str) -> str | None:
            value = row[column]
            return str(value) if value is not None else None

        grouped: dict[str, list[SiteExtractionRecord]] = {}
        for row in rows:
            grouped.setdefault(str(row["username"]), []).append(
                SiteExtractionRecord(
                    site_id=int(row["id"]),
                    site_name=str(row["site_name"]),
                    site_url=text(row, "site_url"),
                    scanned_at=text(row, "scanned_at"),
                    ai_extraction=text(row, "ai_extraction"),
                    ai_extraction_contract_hash=text(row, "ai_extraction_contract_hash"),
                    ai_extraction_model=text(row, "ai_extraction_model"),
                    ai_extraction_reasoning=text(row, "ai_extraction_reasoning"),
                )
            )
        return grouped

class PersonError(ValueError):
    """A person operation that cannot be done as asked: the message says why."""


def _person_name(name: str) -> str:
    cleaned = " ".join(name.split())
    if not cleaned:
        raise PersonError("a person needs a name")
    if len(cleaned) > 80:
        raise PersonError("a person's name can be at most 80 characters")
    return cleaned
