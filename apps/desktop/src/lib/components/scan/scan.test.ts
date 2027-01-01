// The Scan screen's pure helpers: the steps of a run from the recorded
// fixtures, the recent usernames, the side trace, the recordings and the
// diagnostics redaction. The run's own screen is in live.test.ts.

import { describe, expect, it } from 'vitest';
import basicText from '../../run/fixtures/scan-basic.jsonl?raw';
import interruptedText from '../../run/fixtures/scan-interrupted.jsonl?raw';
import fallbackText from '../../run/fixtures/scan-browser-unavailable.jsonl?raw';
import { parseJsonl } from '../../run/player';
import { initialRunState, reduceBatch } from '../../run/reducer';
import { initialTrace, reduceTrace, RAW_CAP } from '../../run/trace';
import type { CaseSummary, ScanEvent } from '../../api/types';
import {
	analysisView,
	announcement,
	clock,
	duration,
	fallbackView,
	hitRate,
	recentOptions,
	scanView,
	storedCase,
	timeline
} from './scan';
import { accountCount } from './accounts';
import { diagnosticsCopy, eventLine, timingsText, tracesText } from './diagnostics';
import { failedAfter, quotaAfter, withGap, withStarts, RECORDINGS } from './recordings';
import { pauseBanner } from '../../ai/quota';

const basic = parseJsonl(basicText);
const interrupted = parseJsonl(interruptedText);
const play = (events: readonly ScanEvent[]) => ({
	state: reduceBatch(initialRunState(), events),
	trace: reduceTrace(initialTrace(), events)
});

describe('numbers', () => {
	it('formats the run clock, durations and hit rates like the mockup', () => {
		expect(clock(72_000)).toBe('1:12');
		expect(clock(3_723_000)).toBe('1:02:03');
		expect(duration(2_100)).toBe('2.1 s');
		expect(duration(184_000)).toBe('3:04');
		expect(hitRate(9, 700)).toBe('1.3%');
		expect(hitRate(0, 0)).toBe('0.0%');
	});
});

describe('the run from the recorded fixtures', () => {
	it('a full run: every step done, with how long it took', () => {
		const { state, trace } = play(basic);
		const steps = timeline(state, trace);
		expect(steps.map((s) => [s.key, s.tone])).toEqual([
			['browser', 'done'],
			['model', 'done'],
			['sites', 'done'],
			['analysis', 'done'],
			['profile', 'done']
		]);
		expect(steps.every((s) => /s$|:\d\d$/.test(s.detail))).toBe(true);
		expect(scanView(state)).toBe('run');
		expect(announcement(state)).toBe(`Scan complete, ${accountCount(state.findings)} accounts`);
		expect(analysisView(state).total).toBe(state.ai.scheduled_total);
	});

	it('a stopped fast run: the mockup’s all-skipped timeline', () => {
		const { state, trace } = play(interrupted);
		expect(timeline(state, trace).map((s) => [s.state, s.detail])).toEqual([
			['Skipped', 'fast mode'],
			['Skipped', 'analysis off'],
			['Stopped', 'by you'],
			['Off', 'not requested'],
			['Off', 'not requested']
		]);
		expect(announcement(state)).toBe('Scan stopped. Partial results are saved.');
	});

	it('the derived recordings: a gap is a lost run, a failure goes back to the form', () => {
		const lost = play(withGap(basic, 20, 22)).state;
		expect(lost.status).toBe('lost');
		expect(scanView(lost)).toBe('run');
		const failed = play(failedAfter(basic, 30)).state;
		expect(failed.outcome).toBe('failed');
		expect(scanView(failed)).toBe('idle');
		for (const r of RECORDINGS) expect(() => parseJsonl(r.text())).not.toThrow();
	});

	it('the recordings the preview plays start every site before its answer', () => {
		for (const r of RECORDINGS) {
			const events = parseJsonl(r.text());
			const started = new Set<string>();
			let at = 0;
			for (const e of events) {
				expect(e.at).toBeGreaterThanOrEqual(at);
				at = e.at;
				if (e.type === 'site_started') started.add(e.site_name);
				if (e.type === 'site_result') expect(started.has(e.result.site_name), e.result.site_name).toBe(true);
			}
			expect(started.size).toBeGreaterThan(0);
			const state = play(events).state;
			expect(state.anomalies).toEqual([]);
			expect(state.status).toBe(r.key === 'lost' ? 'lost' : 'finished');
		}
		// Nothing else changes: the same answers, in the same order.
		const names = (events: readonly ScanEvent[]) => events.flatMap((e) => (e.type === 'site_result' ? [e.result.site_name] : []));
		expect(names(withStarts(basic))).toEqual(names(basic));
	});

	it('the quota recording: every page after the limit waits, and the AI-paused banner shows', () => {
		const events = quotaAfter(basic, 40);
		events.forEach((e, i) => expect(e.seq).toBe(i + 1));
		const state = play(events).state;
		expect(state.status).toBe('finished');
		expect(state.outcome).toBe('completed');
		expect(state.anomalies).toEqual([]);
		expect(state.ai.quota_exhausted).toBe(true);
		// Nothing is read after the limit: no start, no trace.
		const late = events.filter((e) => e.at > 636);
		expect(late.some((e) => e.type === 'ai_job_started' || e.type === 'ai_job_finished')).toBe(false);
		const pass = events.find((e) => e.type === 'ai_pass_finished');
		expect(pass && pass.type === 'ai_pass_finished' && pass.deferred).toBe(state.ai.deferred);
		const pending = analysisView(state).pending;
		expect(pending).toBe(state.ai.deferred + state.ai.failed);
		expect(state.ai.quota_cause).toBe('usage_limit');
		const banner = pauseBanner(state.ai.quota_exhausted, pending, null, { cause: state.ai.quota_cause });
		expect(banner?.text).toBe(
			`AI paused: the provider's request limit was reached. ${pending} pages are queued and nothing is lost.`
		);
		expect(banner?.resumeDisabled).toBe(false);
		// While the run is still going, Resume AI waits for it (one job at a time).
		expect(pauseBanner(true, pending, null, { cause: state.ai.quota_cause, running: true })?.resumeDisabled).toBe(true);
		expect(RECORDINGS.some((r) => r.key === 'quota')).toBe(true);
		// A model that only failed to start is not a quota pause.
		expect(play(interrupted).state.ai.quota_exhausted).toBe(false);
	});
});

describe('the side trace', () => {
	it('keeps arrival times, analysis start/end and a capped raw log', () => {
		const trace = reduceTrace(initialTrace(), basic);
		expect(trace.arrivals.map((a) => a.at)).toEqual(basic.filter((e) => e.type === 'site_result').map((e) => e.at));
		expect(trace.ai_started_at).not.toBeNull();
		expect(trace.ai_finished_at).not.toBeNull();
		const many = Array.from({ length: RAW_CAP + 10 }, () => basic[1] as ScanEvent);
		const capped = reduceTrace(initialTrace(), many);
		expect(capped.raw).toHaveLength(RAW_CAP);
		expect(capped.raw_dropped).toBe(10);
	});
});

describe('recent usernames', () => {
	const c = (username: string, at: string | null): CaseSummary => ({
		username,
		last_scanned_at: at,
		sites_checked: 10,
		counts: { found: 1, absent: 9, inconclusive: 0, blocked: 0, rejected: 0 },
		fetched_without_browser: 0,
		profile: 'none',
		profile_updated_at: null,
		confident_facts: 0,
		pending_analysis: null,
		person: null
	});
	const cases = [
		c('old', '2026-01-01 10:00:00'),
		c('never', null),
		c('new', '2026-11-20 10:00:00'),
		c('mid', '2026-06-01 10:00:00'),
		c('x1', '2026-02-01 10:00:00'),
		c('x2', '2026-03-01 10:00:00')
	];

	it('lists the last five, newest first; typing filters them; stored names match exactly', () => {
		expect(recentOptions(cases, '').map((x) => x.username)).toEqual(['new', 'mid', 'x2', 'x1', 'old']);
		expect(recentOptions(cases, 'X').map((x) => x.username)).toEqual(['x2', 'x1']);
		expect(storedCase(cases, ' mid ')?.username).toBe('mid');
		expect(storedCase(cases, 'MID')).toBeNull();
	});
});

describe('Copy diagnostics never carries extracted facts or page text', () => {
	it('drops validated output, raw replies, reasoning, evidence, profiles and message details', () => {
		const { state, trace } = play(basic);
		const secret = 'SECRET-PAGE-TEXT';
		const withSecrets = {
			...state,
			traces: [
				{
					phase: 'pass_one' as const,
					username: 'u',
					attempt: 1,
					site_id: 1,
					site_name: 'GitLab',
					provider: 'llamacpp',
					model: 'm',
					temperature: null,
					context_length: null,
					max_tokens: 100,
					elapsed_ms: 5,
					stats: {},
					native_reasoning: secret,
					native_reasoning_expected: true,
					structured_reasoning: secret,
					validated_output: { location: [secret] },
					final_text: secret,
					validation_error: null
				}
			]
		};
		const evidence: ScanEvent = {
			seq: 999,
			job_id: 'j',
			at: 1,
			type: 'ai_cached_evidence',
			records: [{ site_name: 'x', facts: { a: [secret] }, raw: secret }]
		};
		const message: ScanEvent = { seq: 1000, job_id: 'j', at: 1, type: 'message', level: 'warning', code: 'generic', text: 'ok', detail: secret };
		const t = { ...trace, raw: [...trace.raw, evidence, message] };
		const copy = diagnosticsCopy(withSecrets, t, '0.1.0');
		expect(copy).not.toContain(secret);
		expect(copy).toContain('Reasoning field returned despite the no-reasoning prompt');
		// The drawer itself shows the panels the user asked to see.
		expect(tracesText(withSecrets.traces, false)).toContain(secret);
		const profileLine = eventLine(basic.find((e) => e.type === 'synthesis_finished') as ScanEvent, true);
		expect(profileLine).toContain('"profile":"omitted"');
	});
});

describe('the timings tab', () => {
	it('says how the sites were fetched and how many needed a second request', () => {
		const { state, trace } = play(basic);
		const summary = {
			routed_http: 500,
			routed_browser: 170,
			unverified: 10,
			calibrated_browser: 0,
			uncalibrated: 0,
			stale: 0,
			escalated: 0
		} as NonNullable<typeof state.transport_summary>;
		const text = timingsText({ ...state, transport_summary: summary }, trace);
		expect(text).toContain('500 sites went over HTTP, 170 needed the browser, 10 could not be verified');
		expect(text).not.toContain('second request');
		const first = state.checks[0]!;
		expect(timingsText({ ...state, checks: [{ ...first, again: 'timeout' }] }, trace)).toContain('1 site needed a second request');
	});
});

describe('fast-mode fallback banner', () => {
	it('says what failed in plain words and counts the fast-mode sites', () => {
		const { state, trace } = play(parseJsonl(fallbackText));
		const view = fallbackView(state);
		expect(view).toEqual({ why: 'Windows blocked the stealth browser.', reason: 'blocked', count: 6, needsSetup: false });
		const browser = timeline(state, trace).find((step) => step.key === 'browser');
		expect(browser?.detail).toBe('blocked · fast mode instead');
		expect(scanView(state)).toBe('run');
		expect(announcement(state)).toBe(`Scan complete, ${accountCount(state.findings)} accounts`);
	});

	it('is absent for a healthy run and for a fatal failure', () => {
		expect(fallbackView(play(basic).state)).toBeNull();
		const fatal = reduceBatch(initialRunState(), [
			basic[0] as ScanEvent,
			{
				seq: 2,
				job_id: basic[0]!.job_id,
				at: 5,
				type: 'browser_unavailable',
				reason: 'not_installed',
				fatal: true,
				error: { code: 'browser_not_installed', message: 'The stealth browser could not be started' }
			}
		]);
		expect(fallbackView(fatal)).toBeNull();
	});

	it('a crash mid-scan and a missing browser read differently', () => {
		const at = (reason: 'crashed' | 'not_installed') =>
			fallbackView(
				reduceBatch(initialRunState(), [
					basic[0] as ScanEvent,
					{
						seq: 2,
						job_id: basic[0]!.job_id,
						at: 5,
						type: 'browser_unavailable',
						reason,
						fatal: false,
						fallback: 'fast_mode',
						error: { code: reason === 'crashed' ? 'browser_crashed' : 'browser_not_installed', message: 'x' }
					}
				])
			);
		expect(at('crashed')).toMatchObject({ why: 'The stealth browser stopped part-way through the scan.', count: null, needsSetup: false });
		expect(at('not_installed')?.needsSetup).toBe(true);
	});
});
