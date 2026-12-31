// The pure run reducer: folds the scan-event stream into what the Scan screen
// draws, relying on the stream's ordering guarantees (events numbered from 1
// with no gaps, `run_finished` last). `sift-scan` will ship the same function in Rust for the CLI's printer;
// the fixtures under ./fixtures are the shared contract test both must pass.
//
// Who counts: the consumer. Totals include restored rows (the terminal UI's
// rule, which the app follows): total = scan_started.total + restored rows.
//
// Pure: `reduce(state, event)` never mutates `state`. Internally each call (or
// each batch, see `reduceBatch`) copies the state once and then applies events
// to that copy, so a burst of 300 results costs one copy, not 300.

import type {
	AnchorInput,
	AppError,
	AiTrace,
	ProfileSynthesis,
	ResolvedSettings,
	RunAiConfig,
	ScanCounts,
	ScanEvent,
	SiteResult,
	TransportSummary
} from '../api/types';
import { isNoBrowser, statusKind, type StatusKind } from '../api/status';
import { emptyLive, liveStep, type LiveBuild } from '../live-profile';

export const FINDINGS_CAP = 5_000;
export const ACTIVITY_CAP = 1_000;
export const TRACES_CAP = 200;
/** Places for names on the live board: enough to begin with, and at most. In
 * between it grows to as many sites as the run may check at once, plus
 * `BOARD_SPARE` so the last few answers stay readable. */
export const BOARD_MIN = 40;
export const BOARD_MAX = 64;
export const BOARD_SPARE = 10;

export type Finding = {
	/** Stable key: the event seq, plus the row index for restored batches. */
	id: string;
	kind: StatusKind;
	site_name: string;
	url: string | null;
	elapsed_ms: number | null;
	confidence: SiteResult['confidence'];
	context: string | null;
	transport: string | null;
	no_browser: boolean;
	restored: boolean;
};

/** One site's check, from the moment the engine started on it. */
export type Check = {
	site_name: string;
	/** `waiting`: it was being checked, and queues for another request. */
	state: 'running' | 'waiting' | 'done';
	/** When the current (or last) request went out, and its time limit. */
	since_at: number;
	limit_ms: number;
	/** Requests so far. */
	tries: number;
	/** Why it needed another request, once it has queued for one. */
	again: 'timeout' | 'second_look' | null;
	kind: StatusKind | null;
	ended_at: number | null;
};

export type ActivityLine = {
	id: number;
	at: number;
	level: 'warning' | 'error';
	code: string;
	text: string;
	detail?: string;
	hint?: string;
};

/** A startup / profile phase. `elapsed` is frozen when the phase lands, never
 * recomputed (a finished step used to climb forever in the terminal UI). */
export type Phase<S extends string> = {
	state: S;
	since_at: number;
	landed_at: number | null;
};

export type BrowserPhase = 'installing' | 'starting' | 'ready' | 'unavailable';
export type ModelPhase = 'starting' | 'server_failed' | 'ready' | 'failed';
export type ProfilePhase = 'building' | 'ready' | 'cached' | 'failed' | 'stopped';

export type RunStatus = 'idle' | 'running' | 'finished' | 'lost';

export type AiJob = { site_id: number; site_name: string | null; since_at: number };

export type RunState = {
	status: RunStatus;
	job_id: string | null;
	last_seq: number;
	last_at: number;
	lost_reason: string | null;
	/** Events that broke an ordering rule but were safely ignored. */
	anomalies: string[];

	kind: 'scan' | 'profile' | null;
	username: string | null;
	mode: 'resume' | 'fresh' | null;
	analyse: boolean;
	targeted: boolean;
	resolved: ResolvedSettings | null;
	anchors: AnchorInput[];
	ai_config: RunAiConfig | null;

	sites: {
		scan_total: number | null; // from scan_started; excludes restored
		restored: number;
		total: number; // scan_total + restored
		completed: number; // live site_results + restored
		live_completed: number;
		counts: ScanCounts;
		started_at: number | null;
		finished_at: number | null;
		reported_counts: ScanCounts | null; // as the engine reported at scan_finished
		nothing_to_check: number | null; // `stored`, when the run had no work
		last_site: string | null;
	};

	fast_mode: 'configured' | 'requested' | null;
	browser_unavailable: { reason: string; fatal: boolean; fallback: 'fast_mode' | null; error: AppError } | null;
	/** `scan_finished.fast_fallback`: sites checked in fast mode because the
	 * browser failed. Null until the scan finishes. */
	fast_fallback: number | null;
	transport_summary: TransportSummary | null;
	retired_removed: number | null;
	other_models: { models: { model: string | null; count: number }[]; configured_model: string } | null;

	phases: {
		browser: Phase<BrowserPhase> | null;
		model: Phase<ModelPhase> | null;
		profile: Phase<ProfilePhase> | null;
	};
	model_name: string | null;
	model_error: AppError | null;

	ai: {
		scheduled: number;
		/** False until ai_scheduling_closed: "more may come". */
		closed: boolean;
		scheduled_total: number | null;
		with_facts: number;
		no_facts: number;
		skipped: number;
		failed: number;
		deferred: number;
		/** A job was deferred because the provider's allowance ran out
		 * (`ai_job_deferred { reason: quota_exhausted }`): the AI is paused,
		 * every page left stays waiting. */
		quota_exhausted: boolean;
		/** Why, as the engine said it (absent from older engines). */
		quota_cause: 'usage_limit' | 'no_credit' | 'long_wait' | null;
		in_flight: AiJob[];
		/** The site of the last ai_job_started without a terminal event. */
		current: AiJob | null;
		pass: {
			with_facts: number;
			no_facts: number;
			skipped: number;
			failed: number;
			deferred: number;
			model_available: boolean;
		} | null;
		targeted_finished: boolean;
	};

	/** The profile as it is being built: pages read, facts, verdicts. */
	live: LiveBuild;
	profile: ProfileSynthesis | null;
	synthesis_cache_hit: boolean | null;
	synthesis_error: AppError | null;

	/** Every site the engine has started on, in that order (a site that only
	 * ever reported a result joins when it does). Restored rows are not here. */
	checks: Check[];
	/** Who is on the live board: each place holds an index into `checks`. A
	 * site keeps its place until another needs it, so names stay put. */
	board: (number | null)[];

	findings: Finding[];
	findings_dropped: number;
	activity: ActivityLine[];
	activity_dropped: number;
	traces: AiTrace[];
	cached_evidence: { site_name: string; facts: Record<string, string[]> | null; raw: string }[] | null;

	outcome: 'completed' | 'interrupted' | 'failed' | null;
	exit_code: number | null;
	error: AppError | null;
	cleanup_errors: string[];
};

const zeroCounts = (): ScanCounts => ({ found: 0, absent: 0, inconclusive: 0, blocked: 0, rejected: 0 });

/** `kept`: rows a run starts with, for a run that re-checks only some of a
 * finished scan's sites. They count exactly as rows the engine restores. */
export function initialRunState(kept: readonly Finding[] = []): RunState {
	const state = emptyRunState();
	if (kept.length === 0) return state;
	for (const row of kept) countKind(state, row.kind);
	state.sites.restored = kept.length;
	state.sites.completed = kept.length;
	state.sites.total = kept.length;
	state.findings = kept.map((row, index) => ({ ...row, id: `0.${index}`, elapsed_ms: null, restored: true }));
	return state;
}

function emptyRunState(): RunState {
	return {
		status: 'idle',
		job_id: null,
		last_seq: 0,
		last_at: 0,
		lost_reason: null,
		anomalies: [],
		kind: null,
		username: null,
		mode: null,
		analyse: false,
		targeted: false,
		resolved: null,
		anchors: [],
		ai_config: null,
		sites: {
			scan_total: null,
			restored: 0,
			total: 0,
			completed: 0,
			live_completed: 0,
			counts: zeroCounts(),
			started_at: null,
			finished_at: null,
			reported_counts: null,
			nothing_to_check: null,
			last_site: null
		},
		fast_mode: null,
		browser_unavailable: null,
		fast_fallback: null,
		transport_summary: null,
		retired_removed: null,
		other_models: null,
		phases: { browser: null, model: null, profile: null },
		model_name: null,
		model_error: null,
		ai: {
			scheduled: 0,
			closed: false,
			scheduled_total: null,
			with_facts: 0,
			no_facts: 0,
			skipped: 0,
			failed: 0,
			deferred: 0,
			quota_exhausted: false,
			quota_cause: null,
			in_flight: [],
			current: null,
			pass: null,
			targeted_finished: false
		},
		live: emptyLive(),
		profile: null,
		synthesis_cache_hit: null,
		synthesis_error: null,
		checks: [],
		board: Array.from({ length: BOARD_MIN }, () => null),
		findings: [],
		findings_dropped: 0,
		activity: [],
		activity_dropped: 0,
		traces: [],
		cached_evidence: null,
		outcome: null,
		exit_code: null,
		error: null,
		cleanup_errors: []
	};
}

/** One copy deep enough that applying events never touches `state`. */
function draftOf(state: RunState): RunState {
	return {
		...state,
		anomalies: [...state.anomalies],
		sites: { ...state.sites, counts: { ...state.sites.counts } },
		phases: { ...state.phases },
		ai: { ...state.ai, in_flight: [...state.ai.in_flight] },
		checks: [...state.checks],
		board: [...state.board],
		findings: [...state.findings],
		activity: [...state.activity],
		traces: [...state.traces],
		cleanup_errors: [...state.cleanup_errors]
	};
}

export function reduce(state: RunState, event: ScanEvent): RunState {
	const draft = draftOf(state);
	apply(draft, event);
	return draft;
}

export function reduceBatch(state: RunState, events: readonly ScanEvent[]): RunState {
	if (events.length === 0) return state;
	const draft = draftOf(state);
	for (const event of events) apply(draft, event);
	return draft;
}

/** Remaining AI jobs that never reached a terminal event = left pending. */
export function aiLeftPending(state: RunState): number {
	const terminal = state.ai.with_facts + state.ai.no_facts + state.ai.skipped + state.ai.failed + state.ai.deferred;
	const unfinished = state.status === 'finished' ? Math.max(0, state.ai.scheduled - terminal) : 0;
	return state.ai.failed + state.ai.deferred + unfinished;
}

export function aiDone(state: RunState): number {
	return state.ai.with_facts + state.ai.no_facts + state.ai.skipped + state.ai.failed + state.ai.deferred;
}

/** Elapsed ms for a phase: frozen once landed, otherwise up to `now`. */
export function phaseElapsed(phase: Phase<string> | null, now: number): number | null {
	if (!phase) return null;
	return (phase.landed_at ?? now) - phase.since_at;
}

// ------------------------------------------------------------------ internals

function anomaly(d: RunState, text: string): void {
	if (d.anomalies.length < 100) d.anomalies.push(text);
}

function log(d: RunState, at: number, line: Omit<ActivityLine, 'id' | 'at'>): void {
	const id = d.activity.length > 0 ? (d.activity[d.activity.length - 1]?.id ?? 0) + 1 : d.activity_dropped + 1;
	d.activity.push({ id, at, ...line });
	if (d.activity.length > ACTIVITY_CAP) {
		const over = d.activity.length - ACTIVITY_CAP;
		d.activity.splice(0, over);
		d.activity_dropped += over;
	}
}

function pushFindings(d: RunState, rows: Finding[]): void {
	for (const row of rows) d.findings.push(row);
	if (d.findings.length > FINDINGS_CAP) {
		const over = d.findings.length - FINDINGS_CAP;
		d.findings.splice(0, over);
		d.findings_dropped += over;
	}
}

function toFinding(result: SiteResult, id: string): Finding {
	return {
		id,
		kind: statusKind(result.status),
		site_name: result.site_name,
		url: result.url_user,
		elapsed_ms: result.restored ? null : result.elapsed_ms,
		confidence: result.confidence,
		context: result.context,
		transport: result.transport,
		no_browser: isNoBrowser(result.transport),
		restored: result.restored
	};
}

function countKind(d: RunState, kind: StatusKind): void {
	// A fresh object (the draft's counts are already a copy, see draftOf),
	// not `counts[kind] += 1`: the safety lint refuses computed-key writes.
	d.sites.counts = { ...d.sites.counts, [kind]: d.sites.counts[kind] + 1 };
}

function countResult(d: RunState, result: SiteResult): void {
	countKind(d, statusKind(result.status));
}

/** Change one site's check, or start one. Returns its index. */
function setCheck(d: RunState, name: string, at: number, patch: (now: Check) => Partial<Check>): number {
	const found = d.checks.findIndex((c) => c.site_name === name);
	const now = d.checks[found] ?? {
		site_name: name,
		state: 'running' as const,
		since_at: at,
		limit_ms: 0,
		tries: 0,
		again: null,
		kind: null,
		ended_at: null
	};
	const next = { ...now, ...patch(now) };
	if (found === -1) return d.checks.push(next) - 1;
	d.checks.splice(found, 1, next);
	return found;
}

/** How many places the board may have: see `BOARD_MIN`. `auto` fetches with
 * and without the browser side by side, each with its own number of sites. */
function boardRoom(d: RunState): number {
	const each = d.resolved?.concurrency.value ?? 0;
	const at_once = d.resolved?.transport.value === 'auto' ? each * 2 : each;
	return Math.min(BOARD_MAX, Math.max(BOARD_MIN, at_once + BOARD_SPARE));
}

/** Give a site a place on the board: its own if it still has one, a free one,
 * else that of the answer which has been up longest. With every place taken by
 * a site being checked it gets none for now (see `seatNext`). */
function seat(d: RunState, index: number): void {
	if (d.board.includes(index)) return;
	const free = d.board.indexOf(null);
	if (free !== -1) {
		d.board.splice(free, 1, index);
		return;
	}
	let running = 0;
	let oldest = Infinity;
	let place = -1;
	for (const [p, i] of d.board.entries()) {
		const check = i === null ? undefined : d.checks[i];
		if (!check || check.state === 'running') {
			running += 1;
			continue;
		}
		const ended = check.ended_at ?? 0;
		if (ended < oldest) {
			oldest = ended;
			place = p;
		}
	}
	if (d.board.length < boardRoom(d) && running + BOARD_SPARE >= d.board.length) d.board.push(index);
	else if (place !== -1) d.board.splice(place, 1, index);
}

/** A place may have come free: give it to a site being checked without one.
 * That happens when more start at once than the board can hold. */
function seatNext(d: RunState): void {
	const index = d.checks.findIndex((check, i) => check.state === 'running' && !d.board.includes(i));
	if (index !== -1) seat(d, index);
}

function setPhase<S extends string>(current: Phase<S> | null, state: S, at: number, landed: boolean): Phase<S> {
	const since = current && current.landed_at === null ? current.since_at : at;
	return { state, since_at: since, landed_at: landed ? at : null };
}

function closeOpenPhases(d: RunState, at: number): void {
	const { browser, model, profile } = d.phases;
	if (browser && browser.landed_at === null) d.phases.browser = { ...browser, landed_at: at };
	if (model && model.landed_at === null) d.phases.model = { ...model, landed_at: at };
	if (profile && profile.landed_at === null) {
		// A synthesis still building when the run ends was stopped, never "ready".
		d.phases.profile = { state: 'stopped', since_at: profile.since_at, landed_at: at };
	}
}

function endJob(d: RunState, siteId: number): void {
	const index = d.ai.in_flight.findIndex((job) => job.site_id === siteId);
	if (index !== -1) d.ai.in_flight.splice(index, 1);
	d.ai.current = d.ai.in_flight.length > 0 ? (d.ai.in_flight[d.ai.in_flight.length - 1] ?? null) : null;
}

function apply(d: RunState, e: ScanEvent): void {
	if (d.status === 'lost') return; // The UI re-reads the database instead.

	// Rule 1: run_started first; run_finished last and exactly once.
	if (d.status === 'finished') {
		anomaly(d, `${e.type} (seq ${e.seq}) after run_finished: ignored`);
		return;
	}

	// Rule 2: seq starts at 1 and has no gaps. A gap means the run is lost.
	const expected = d.last_seq + 1;
	if (e.seq !== expected) {
		d.status = 'lost';
		d.lost_reason =
			e.seq > expected
				? `Events ${expected}–${e.seq - 1} never arrived.`
				: `Event ${e.seq} arrived twice or out of order.`;
		return;
	}
	if (d.status === 'idle' && e.type !== 'run_started') {
		d.status = 'lost';
		d.lost_reason = `The run did not start with run_started (got ${e.type}).`;
		return;
	}
	if (d.job_id !== null && e.job_id !== d.job_id) {
		d.status = 'lost';
		d.lost_reason = `An event from another job (${e.job_id}) arrived.`;
		return;
	}
	d.last_seq = e.seq;
	d.last_at = e.at;
	d.live = liveStep(d.live, e);

	switch (e.type) {
		case 'run_started':
			if (d.status !== 'idle') {
				anomaly(d, `second run_started (seq ${e.seq}): ignored`);
				return;
			}
			d.status = 'running';
			d.job_id = e.job_id;
			d.kind = e.kind;
			d.username = e.username;
			d.mode = e.mode;
			d.analyse = e.analyse;
			d.targeted = e.targeted;
			d.resolved = e.resolved;
			d.anchors = e.anchors;
			d.ai_config = e.ai;
			return;

		case 'message':
			// Activity carries warnings and errors only; progress chatter would
			// bury the lines that need reading.
			if (e.level === 'warning' || e.level === 'error') {
				const line: Omit<ActivityLine, 'id' | 'at'> = { level: e.level, code: e.code, text: e.text };
				if (e.detail !== undefined) line.detail = e.detail;
				if (e.hint !== undefined) line.hint = e.hint;
				log(d, e.at, line);
			}
			return;

		case 'retired_sites_removed':
			d.retired_removed = e.count;
			return;

		case 'extractions_from_other_models':
			d.other_models = { models: e.models, configured_model: e.configured_model };
			return;

		case 'restored_results': {
			// Rule 3: at most once, before any site_result.
			if (d.sites.restored > 0 || d.sites.live_completed > 0) {
				anomaly(d, `restored_results (seq ${e.seq}) out of place: ignored`);
				return;
			}
			const rows = e.results.map((result, index) => toFinding({ ...result, restored: true }, `${e.seq}.${index}`));
			for (const result of e.results) countResult(d, result);
			d.sites.restored = e.results.length;
			d.sites.completed += e.results.length;
			d.sites.total = (d.sites.scan_total ?? 0) + d.sites.restored;
			pushFindings(d, rows);
			return;
		}

		case 'nothing_to_check':
			d.sites.nothing_to_check = e.stored;
			return;

		case 'browser_status':
			// Rule 3: no fixed place. Accepted at any point.
			d.phases.browser = setPhase(d.phases.browser, e.state, e.at, e.state === 'ready');
			return;

		case 'browser_unavailable':
			d.browser_unavailable = {
				reason: e.reason,
				fatal: e.fatal,
				fallback: e.fallback ?? null,
				error: e.error
			};
			d.phases.browser = setPhase(d.phases.browser, 'unavailable', e.at, true);
			log(d, e.at, {
				level: e.fatal ? 'error' : 'warning',
				code: `browser_${e.reason}`,
				text: e.fallback === 'fast_mode' ? `${e.error.message} Continuing in fast mode.` : e.error.message,
				...(e.error.detail !== undefined ? { detail: e.error.detail } : {})
			});
			return;

		case 'scan_started':
			d.sites.scan_total = e.total;
			d.sites.total = e.total + d.sites.restored;
			d.sites.started_at = e.at;
			return;

		case 'site_started':
			seat(
				d,
				setCheck(d, e.site_name, e.at, (now) => ({
					state: 'running',
					since_at: e.at,
					limit_ms: e.limit_ms,
					tries: now.tries + 1,
					ended_at: null
				}))
			);
			return;

		case 'site_waiting':
			setCheck(d, e.site_name, e.at, () => ({ state: 'waiting', again: e.reason, ended_at: e.at }));
			seatNext(d);
			return;

		case 'site_result':
			setCheck(d, e.result.site_name, e.at, () => ({
				state: 'done',
				kind: statusKind(e.result.status),
				ended_at: e.at
			}));
			seatNext(d);
			countResult(d, e.result);
			d.sites.completed += 1;
			d.sites.live_completed += 1;
			d.sites.last_site = e.result.site_name;
			pushFindings(d, [toFinding({ ...e.result, restored: false }, String(e.seq))]);
			return;

		case 'transport_summary': {
			const { seq: _s, job_id: _j, at: _a, type: _t, ...summary } = e;
			d.transport_summary = summary;
			if (summary.escalation_failed > 0) {
				log(d, e.at, {
					level: 'error',
					code: 'escalation_failed',
					text: `The browser failed part-way through: ${summary.escalation_failed} site(s) that should have been re-checked in the browser kept their fast-mode answer.`,
					...(summary.browser_error ? { detail: summary.browser_error } : {})
				});
			}
			return;
		}

		case 'fast_mode':
			d.fast_mode = e.reason;
			return;

		case 'scan_finished':
			d.sites.finished_at = e.at;
			d.sites.reported_counts = e.counts;
			d.fast_fallback = e.fast_fallback ?? 0;
			return;

		case 'ai_model': {
			// Rule 9: server_failed is NOT final; only `failed` is.
			if (d.phases.model?.state === 'failed') {
				anomaly(d, `ai_model ${e.state} after failed: ignored`);
				return;
			}
			const landed = e.state === 'ready' || e.state === 'failed';
			d.phases.model = setPhase(d.phases.model, e.state, e.at, landed);
			d.model_name = e.model;
			if (e.state === 'failed') {
				d.model_error = e.error ?? null;
				log(d, e.at, {
					level: 'warning',
					code: 'ai_model_failed',
					text: 'The model did not start. The scan carries on; pages stay waiting for analysis.',
					...(e.error?.detail !== undefined ? { detail: e.error.detail } : {})
				});
			} else if (e.state === 'ready') {
				d.model_error = null;
			}
			return;
		}

		case 'ai_cached_evidence':
			d.cached_evidence = e.records;
			return;

		case 'ai_job_scheduled':
			d.ai.scheduled += 1;
			return;

		case 'ai_job_started': {
			const job = { site_id: e.site_id, site_name: e.site_name, since_at: e.at };
			d.ai.in_flight.push(job);
			d.ai.current = job;
			return;
		}

		case 'ai_job_finished':
			if (e.outcome === 'with_facts') d.ai.with_facts += 1;
			else if (e.outcome === 'no_facts') d.ai.no_facts += 1;
			else d.ai.skipped += 1;
			endJob(d, e.site_id);
			return;

		case 'ai_job_failed':
			d.ai.failed += 1;
			endJob(d, e.site_id);
			log(d, e.at, {
				level: 'warning',
				code: e.error.code,
				text: `Analysis failed for ${e.site_name}; the page stays waiting and can be retried.`,
				...(e.error.detail !== undefined ? { detail: e.error.detail } : {})
			});
			return;

		case 'ai_job_deferred':
			d.ai.deferred += 1;
			if (e.reason === 'quota_exhausted') {
				d.ai.quota_exhausted = true;
				d.ai.quota_cause = d.ai.quota_cause ?? e.cause ?? null;
			}
			endJob(d, e.site_id);
			return;

		case 'ai_scheduling_closed':
			d.ai.closed = true;
			d.ai.scheduled_total = e.scheduled_total;
			if (e.scheduled_total !== d.ai.scheduled) {
				anomaly(d, `ai_scheduling_closed says ${e.scheduled_total}, counted ${d.ai.scheduled}`);
			}
			return;

		case 'ai_pass_finished':
			d.ai.pass = {
				with_facts: e.with_facts,
				no_facts: e.no_facts,
				skipped: e.skipped,
				failed: e.failed,
				deferred: e.deferred,
				model_available: e.model_available
			};
			d.ai.in_flight = [];
			d.ai.current = null;
			return;

		case 'targeted_finished':
			d.ai.targeted_finished = true;
			return;

		case 'ai_trace': {
			const { seq: _s, job_id: _j, at: _a, type: _t, ...trace } = e;
			d.traces.push(trace);
			if (d.traces.length > TRACES_CAP) d.traces.splice(0, d.traces.length - TRACES_CAP);
			return;
		}

		case 'synthesis_started':
			d.phases.profile = setPhase(d.phases.profile, 'building', e.at, false);
			return;

		case 'synthesis_decision':
			return; // In `live`.

		case 'synthesis_finished':
			d.profile = e.profile;
			d.synthesis_cache_hit = e.cache_hit;
			d.phases.profile = setPhase(d.phases.profile, e.cache_hit ? 'cached' : 'ready', e.at, true);
			return;

		case 'synthesis_failed':
			d.synthesis_error = e.error;
			d.phases.profile = setPhase(d.phases.profile, 'failed', e.at, true);
			log(d, e.at, {
				level: 'error',
				code: e.error.code,
				text: `The profile could not be built; the stored one was kept. ${e.error.message}`,
				...(e.error.detail !== undefined ? { detail: e.error.detail } : {})
			});
			return;

		case 'run_finished':
			d.status = 'finished';
			d.outcome = e.outcome;
			d.exit_code = e.exit_code;
			d.error = e.error ?? null;
			d.cleanup_errors = e.cleanup_errors ?? [];
			d.ai.in_flight = [];
			d.ai.current = null;
			closeOpenPhases(d, e.at);
			if (e.outcome === 'failed' && e.error) {
				log(d, e.at, {
					level: 'error',
					code: e.error.code,
					text: `Scan failed: ${e.error.message}`,
					...(e.error.detail !== undefined ? { detail: e.error.detail } : {})
				});
			}
			for (const text of d.cleanup_errors) {
				log(d, e.at, { level: 'warning', code: 'cleanup_failed', text: `Cleanup failed: ${text}` });
			}
			return;

		default: {
			// Unknown event types from a newer engine are ignored, not fatal.
			const unknown: { type: string } = e;
			anomaly(d, `unknown event type ${unknown.type}: ignored`);
		}
	}
}
