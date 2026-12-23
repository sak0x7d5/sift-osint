import { describe, expect, it } from 'vitest';
import basicText from './fixtures/scan-basic.jsonl?raw';
import interruptedText from './fixtures/scan-interrupted.jsonl?raw';
import browserText from './fixtures/scan-browser-unavailable.jsonl?raw';
import {
	ACTIVITY_CAP,
	BOARD_MAX,
	BOARD_MIN,
	FINDINGS_CAP,
	TRACES_CAP,
	aiDone,
	aiLeftPending,
	initialRunState,
	phaseElapsed,
	reduce,
	reduceBatch,
	type RunState
} from './reducer';
import { FrameBatcher, parseJsonl } from './player';
import type { ScanEvent, ScanEventBody, SiteResult } from '../api/types';

const basic = parseJsonl(basicText);
const interrupted = parseJsonl(interruptedText);
const browserUnavailable = parseJsonl(browserText);

function run(events: readonly ScanEvent[]): RunState {
	return events.reduce(reduce, initialRunState());
}

/** Build a tiny stream with correct envelopes. */
function stream(bodies: ScanEventBody[], jobId = 'job-t'): ScanEvent[] {
	return bodies.map((body, index) => ({ seq: index + 1, job_id: jobId, at: index * 10, ...body }) as ScanEvent);
}

const started: ScanEventBody = {
	type: 'run_started',
	kind: 'scan',
	username: 'u',
	mode: 'resume',
	analyse: true,
	targeted: false,
	resolved: {
		transport: { value: 'auto', source: 'default' },
		concurrency: { value: 30, source: 'default' },
		timeout: { value: 60, source: 'default' },
		proxy: { value: null, source: 'default' },
		nsfw: { value: false, source: 'default' },
		model: null
	},
	anchors: [],
	ai: null
};

const result = (name: string, status: SiteResult['status'], extra: Partial<SiteResult> = {}): SiteResult => ({
	site_name: name,
	url_main: null,
	url_user: `https://example.com/${name}`,
	status,
	confidence: null,
	context: null,
	http_status: 200,
	elapsed_ms: 100,
	transport: 'browser',
	restored: false,
	site_id: 1,
	scanned_at: null,
	...extra
});

describe('fixture: scan-basic', () => {
	const state = run(basic);

	it('ends exactly once, completed, with no ordering anomalies', () => {
		expect(state.status).toBe('finished');
		expect(state.outcome).toBe('completed');
		expect(state.exit_code).toBe(0);
		expect(state.anomalies).toEqual([]);
		expect(state.lost_reason).toBeNull();
		expect(state.last_seq).toBe(basic.length);
	});

	it('counts totals including restored rows (terminal UI rule)', () => {
		expect(state.sites.scan_total).toBe(40);
		expect(state.sites.restored).toBe(3);
		expect(state.sites.total).toBe(43);
		expect(state.sites.completed).toBe(43);
		expect(state.sites.live_completed).toBe(40);
		// Live 8/20/6/4/2 plus restored found 1, absent 1, inconclusive 1.
		expect(state.sites.counts).toEqual({ found: 9, absent: 21, inconclusive: 7, blocked: 4, rejected: 2 });
		expect(state.sites.reported_counts).toEqual({ found: 8, absent: 20, inconclusive: 6, blocked: 4, rejected: 2 });
	});

	it('keeps every finding, restored ones marked and untimed', () => {
		expect(state.findings).toHaveLength(43);
		const restored = state.findings.filter((f) => f.restored);
		expect(restored).toHaveLength(3);
		expect(restored.every((f) => f.elapsed_ms === null)).toBe(true);
		const reddit = state.findings.find((f) => f.site_name === 'Reddit');
		expect(reddit?.no_browser).toBe(true);
		// transport is an open string: "api" is shown as written, not "no browser".
		expect(state.findings.find((f) => f.site_name === 'Codeberg')?.no_browser).toBe(false);
		// Illegal rows: rejected, untimed.
		expect(state.findings.filter((f) => f.kind === 'rejected').map((f) => f.site_name)).toEqual(['Gitee', 'HackerOne']);
	});

	it('counts AI pass 1 with every ending', () => {
		expect(state.ai.scheduled).toBe(9);
		expect(state.ai.closed).toBe(true);
		expect(state.ai.scheduled_total).toBe(9);
		expect(state.ai).toMatchObject({ with_facts: 4, no_facts: 2, skipped: 1, failed: 1, deferred: 1 });
		expect(aiDone(state)).toBe(9);
		expect(aiLeftPending(state)).toBe(2); // failed + deferred
		expect(state.ai.current).toBeNull();
		expect(state.ai.pass?.model_available).toBe(true);
	});

	it('lets ready follow server_failed (rule 9) and freezes phase durations', () => {
		expect(state.phases.model?.state).toBe('ready');
		expect(state.phases.browser?.state).toBe('ready');
		expect(state.phases.profile?.state).toBe('ready');
		const frozen = phaseElapsed(state.phases.browser, 10_000_000);
		expect(frozen).toBe(phaseElapsed(state.phases.browser, 99_000_000));
	});

	it('keeps the profile, the trace and the activity (warnings and errors only)', () => {
		expect(state.profile?.strong_profile.full_name).toBe('Avery Stone');
		expect(state.synthesis_cache_hit).toBe(false);
		expect(state.traces).toHaveLength(1);
		expect(state.activity.every((line) => line.level === 'warning' || line.level === 'error')).toBe(true);
		// The info message is not in Activity; the npm failure and the caveat are.
		expect(state.activity.map((l) => l.code)).toEqual(['ai_model_failed', 'generic']);
		expect(state.transport_summary?.routed_http).toBe(9);
		expect(state.other_models?.configured_model).toBe('qwen3-8b-q4_k_m');
	});

	it('the AI current site is the last started job without an ending', () => {
		const upTo = basic.findIndex((e) => e.type === 'ai_job_started');
		const mid = run(basic.slice(0, upTo + 1));
		expect(mid.ai.current?.site_name).toBe('GitLab');
		expect(mid.ai.closed).toBe(false); // open-ended until ai_scheduling_closed
	});

	it('gives the same state when applied in per-frame batches', () => {
		let batched = initialRunState();
		for (let i = 0; i < basic.length; i += 7) batched = reduceBatch(batched, basic.slice(i, i + 7));
		expect(batched).toEqual(state);
	});

	it('never mutates the input state', () => {
		const before = run(basic.slice(0, 20));
		const snapshot = structuredClone(before);
		reduce(before, basic[20] as ScanEvent);
		expect(before).toEqual(snapshot);
	});
});

describe('fixture: scan-interrupted', () => {
	const state = run(interrupted);

	it('ends interrupted with exit 130 and keeps partial counts', () => {
		expect(state.status).toBe('finished');
		expect(state.outcome).toBe('interrupted');
		expect(state.exit_code).toBe(130);
		expect(state.sites.total).toBe(30);
		expect(state.sites.completed).toBe(12);
		expect(state.sites.finished_at).toBeNull(); // no scan_finished on an interrupted run
		expect(state.fast_mode).toBe('configured');
		expect(state.retired_removed).toBe(4);
		expect(state.anomalies).toEqual([]);
	});
});

describe('fixture: scan-browser-unavailable', () => {
	const state = run(browserUnavailable);

	it('records a browser failure the scan survives in fast mode', () => {
		expect(state.browser_unavailable?.fatal).toBe(false);
		expect(state.browser_unavailable?.fallback).toBe('fast_mode');
		expect(state.browser_unavailable?.reason).toBe('blocked');
		expect(state.phases.browser?.state).toBe('unavailable');
		expect(state.outcome).toBe('completed');
		expect(state.exit_code).toBe(0);
		expect(state.error).toBeNull();
		expect(state.sites.scan_total).toBe(6);
		expect(state.fast_fallback).toBe(6);
		expect(state.findings.every((f) => f.transport === 'http' && f.no_browser)).toBe(true);
		const line = state.activity.find((l) => l.code === 'browser_blocked');
		expect(line?.level).toBe('warning');
		expect(line?.text).toContain('Continuing in fast mode');
	});

	it('a fatal browser failure (no HTTP either) still fails the run', () => {
		const fatal = stream([
			started,
			{
				type: 'browser_unavailable',
				reason: 'launch_failed',
				fatal: true,
				error: { code: 'browser_launch_failed', message: 'The stealth browser could not be started' }
			},
			{ type: 'run_finished', outcome: 'failed', exit_code: 1, error: { code: 'internal', message: 'The HTTP engine could not start' } }
		]);
		const s = run(fatal);
		expect(s.browser_unavailable?.fallback).toBeNull();
		expect(s.outcome).toBe('failed');
		expect(s.activity.some((l) => l.level === 'error')).toBe(true);
	});
});

describe('ordering rules (4.5)', () => {
	it('a seq gap marks the run lost and stops applying', () => {
		const events = stream([started, { type: 'scan_started', total: 2 }, { type: 'site_result', result: result('a', 'claimed') }]);
		const gapped = [events[0], events[2]] as ScanEvent[];
		const state = run(gapped);
		expect(state.status).toBe('lost');
		expect(state.lost_reason).toMatch(/never arrived/);
		expect(state.findings).toHaveLength(0);
	});

	it('a duplicate seq marks the run lost', () => {
		const events = stream([started, { type: 'scan_started', total: 2 }]);
		const state = run([events[0], events[1], events[1]] as ScanEvent[]);
		expect(state.status).toBe('lost');
	});

	it('a stream that does not start with run_started is lost', () => {
		const state = run(stream([{ type: 'scan_started', total: 1 }]));
		expect(state.status).toBe('lost');
	});

	it('run_finished is honoured exactly once; later events are ignored', () => {
		const events = stream([
			started,
			{ type: 'run_finished', outcome: 'completed', exit_code: 0 },
			{ type: 'run_finished', outcome: 'failed', exit_code: 1 }
		]);
		const state = run(events);
		expect(state.outcome).toBe('completed');
		expect(state.anomalies).toHaveLength(1);
	});

	it('accepts browser_status at any point, including mid-scan', () => {
		const state = run(
			stream([
				started,
				{ type: 'scan_started', total: 2 },
				{ type: 'site_result', result: result('a', 'available') },
				{ type: 'browser_status', state: 'starting' },
				{ type: 'site_result', result: result('b', 'claimed') },
				{ type: 'browser_status', state: 'ready' }
			])
		);
		expect(state.phases.browser?.state).toBe('ready');
		expect(state.anomalies).toEqual([]);
	});

	it('server_failed is not final; failed is', () => {
		const state = run(
			stream([
				started,
				{ type: 'ai_model', state: 'starting', model: 'm' },
				{ type: 'ai_model', state: 'server_failed', model: 'm' },
				{ type: 'ai_model', state: 'failed', model: 'm' },
				{ type: 'ai_model', state: 'ready', model: 'm' }
			])
		);
		expect(state.phases.model?.state).toBe('failed');
		expect(state.anomalies).toHaveLength(1);
	});

	it('restored_results after a site_result is ignored', () => {
		const state = run(
			stream([
				started,
				{ type: 'scan_started', total: 1 },
				{ type: 'site_result', result: result('a', 'claimed') },
				{ type: 'restored_results', results: [result('b', 'claimed', { restored: true })], to_check: 1 }
			])
		);
		expect(state.sites.restored).toBe(0);
		expect(state.anomalies).toHaveLength(1);
	});

	it('an interrupted run leaves unfinished AI jobs pending', () => {
		const state = run(
			stream([
				started,
				{ type: 'scan_started', total: 1 },
				{ type: 'site_result', result: result('a', 'claimed', { site_id: 7 }) },
				{ type: 'ai_job_scheduled', site_id: 7, site_name: 'a' },
				{ type: 'ai_job_started', site_id: 7, site_name: 'a' },
				{ type: 'run_finished', outcome: 'interrupted', exit_code: 130 }
			])
		);
		expect(aiLeftPending(state)).toBe(1);
		expect(state.ai.current).toBeNull();
	});

	it('a synthesis still building when the run ends is shown as stopped', () => {
		const state = run(
			stream([started, { type: 'synthesis_started' }, { type: 'run_finished', outcome: 'interrupted', exit_code: 130 }])
		);
		expect(state.phases.profile?.state).toBe('stopped');
	});
});

describe('who is being checked', () => {
	const go = (name: string): ScanEventBody => ({ type: 'site_started', site_name: name, limit_ms: 25_000 });
	const begin: ScanEventBody[] = [started, { type: 'scan_started', total: 200 }];

	it('follows a site from its start to its answer, in the order they started', () => {
		const s = run(stream([...begin, go('a'), go('b'), { type: 'site_result', result: result('b', 'claimed') }]));
		expect(s.checks.map((c) => [c.site_name, c.state, c.kind])).toEqual([
			['a', 'running', null],
			['b', 'done', 'found']
		]);
		expect(s.checks[0]).toMatchObject({ since_at: 20, limit_ms: 25_000, tries: 1, again: null });
		expect(s.checks[1]?.ended_at).toBe(40);
		expect(s.board.slice(0, 3)).toEqual([0, 1, null]);
	});

	it('a site that needs a second request waits, then runs again in the same place', () => {
		const first = [...begin, go('a'), go('b'), { type: 'site_waiting', site_name: 'a', reason: 'timeout' } as ScanEventBody];
		const waiting = run(stream(first));
		expect(waiting.checks[0]).toMatchObject({ state: 'waiting', again: 'timeout', ended_at: 40 });
		expect(waiting.sites.completed).toBe(0);
		const again = run(stream([...first, { type: 'site_started', site_name: 'a', limit_ms: 60_000 }]));
		expect(again.checks).toHaveLength(2);
		expect(again.checks[0]).toMatchObject({ state: 'running', tries: 2, limit_ms: 60_000, since_at: 50, ended_at: null, again: 'timeout' });
		expect(again.board.filter((i) => i === 0)).toHaveLength(1);
	});

	it('takes an answer without a start (an older recording)', () => {
		const s = run(stream([...begin, { type: 'site_result', result: result('a', 'available') }]));
		expect(s.checks).toHaveLength(1);
		expect(s.checks[0]).toMatchObject({ state: 'done', kind: 'absent', tries: 0 });
		expect(s.sites.completed).toBe(1);
	});

	it('names keep their place on the board; a new one takes that of the oldest answer', () => {
		const names = Array.from({ length: BOARD_MIN }, (_, i) => `s${i}`);
		const answers: ScanEventBody[] = [...names.slice(20), 's3'].map((n) => ({ type: 'site_result', result: result(n, 'available') }));
		const s = run(stream([...begin, ...names.map(go), ...answers, go('next')]));
		expect(s.board).toHaveLength(BOARD_MIN);
		expect(s.board[20]).toBe(BOARD_MIN);
		expect(s.board.filter((_, i) => i !== 20)).toEqual(names.map((_, i) => i).filter((i) => i !== 20));
	});

	it('the board grows only to what the run may check at once', () => {
		const names = Array.from({ length: BOARD_MAX }, (_, i) => `s${i}`);
		const size = (transport: 'auto' | 'browser', places: number) => {
			const first = { ...started, resolved: { ...started.resolved, transport: { value: transport, source: 'default' }, concurrency: { value: places, source: 'default' } } } as ScanEventBody;
			return run(stream([first, { type: 'scan_started', total: 200 }, ...names.map(go)])).board.length;
		};
		expect(size('browser', 30)).toBe(BOARD_MIN);
		expect(size('browser', 45)).toBe(55);
		expect(size('auto', 30)).toBe(BOARD_MAX);
		expect(size('browser', 500)).toBe(BOARD_MAX);
	});

	it('a site that found the board full gets the next place that comes free', () => {
		const names = Array.from({ length: BOARD_MAX + 2 }, (_, i) => `s${i}`);
		const full = [...begin, ...names.map(go)];
		expect(run(stream(full)).board).not.toContain(BOARD_MAX);
		const s = run(stream([...full, { type: 'site_result', result: result('s9', 'claimed') }]));
		expect(s.board[9]).toBe(BOARD_MAX);
	});

	it('the board never drops a site that is being checked, nor grows past its limit', () => {
		const many = Array.from({ length: BOARD_MAX + 20 }, (_, i) => go(`s${i}`));
		const s = run(stream([...begin, ...many]));
		expect(s.checks).toHaveLength(BOARD_MAX + 20);
		expect(s.board).toHaveLength(BOARD_MAX);
		expect(s.board).toEqual(Array.from({ length: BOARD_MAX }, (_, i) => i));
	});

	it('a run over some sites starts with the rows of the others, counted as restored', () => {
		const before = run(stream([...begin, { type: 'site_result', result: result('a', 'claimed') }, { type: 'site_result', result: result('b', 'available') }]));
		const kept = before.findings.filter((f) => f.site_name === 'a');
		const start = initialRunState(kept);
		const s = stream([started, { type: 'scan_started', total: 1 }, go('b'), { type: 'site_result', result: result('b', 'claimed') }]).reduce(reduce, start);
		expect(s.anomalies).toEqual([]);
		expect(s.sites).toMatchObject({ total: 2, completed: 2, restored: 1, live_completed: 1 });
		expect(s.sites.counts.found).toBe(2);
		expect(s.findings.map((f) => [f.site_name, f.restored])).toEqual([
			['a', true],
			['b', false]
		]);
		expect(new Set(s.findings.map((f) => f.id)).size).toBe(2);
		expect(initialRunState([])).toEqual(initialRunState());
	});
});

describe('caps', () => {
	it('caps findings at 5,000, activity at 1,000 and traces at 200', () => {
		const bodies: ScanEventBody[] = [started, { type: 'scan_started', total: FINDINGS_CAP + 10 }];
		for (let i = 0; i < FINDINGS_CAP + 10; i++) bodies.push({ type: 'site_result', result: result(`s${i}`, 'available') });
		for (let i = 0; i < ACTIVITY_CAP + 5; i++) bodies.push({ type: 'message', level: 'warning', code: 'generic', text: `w${i}` });
		const trace = (basic.find((e) => e.type === 'ai_trace') ?? null) as ScanEvent | null;
		expect(trace).not.toBeNull();
		const { seq: _s, job_id: _j, at: _a, ...traceBody } = trace as ScanEvent;
		for (let i = 0; i < TRACES_CAP + 3; i++) bodies.push(traceBody as ScanEventBody);
		const state = reduceBatch(initialRunState(), stream(bodies));
		expect(state.findings).toHaveLength(FINDINGS_CAP);
		expect(state.findings_dropped).toBe(10);
		expect(state.findings[0]?.site_name).toBe('s10');
		expect(state.sites.completed).toBe(FINDINGS_CAP + 10); // counters are not capped
		expect(state.activity).toHaveLength(ACTIVITY_CAP);
		expect(state.activity_dropped).toBe(5);
		expect(state.traces).toHaveLength(TRACES_CAP);
	});
});

describe('FrameBatcher', () => {
	it('delivers a burst as one batch per frame', () => {
		const frames: (() => void)[] = [];
		const batches: number[] = [];
		const batcher = new FrameBatcher((events) => batches.push(events.length), {
			request: (cb) => frames.push(cb),
			cancel: () => undefined
		});
		for (const event of basic.slice(0, 30)) batcher.push(event);
		expect(frames).toHaveLength(1);
		frames[0]?.();
		expect(batches).toEqual([30]);
	});
});
