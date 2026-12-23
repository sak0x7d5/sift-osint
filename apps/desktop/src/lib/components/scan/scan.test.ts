// The Scan screen's pure helpers: the grid model and its keyboard rule, the
// KPI filter rule, the timeline from the recorded fixtures, the recent
// usernames, the side trace, the recordings and the diagnostics redaction.

import { describe, expect, it } from 'vitest';
import basicText from '../../run/fixtures/scan-basic.jsonl?raw';
import interruptedText from '../../run/fixtures/scan-interrupted.jsonl?raw';
import fallbackText from '../../run/fixtures/scan-browser-unavailable.jsonl?raw';
import { parseJsonl } from '../../run/player';
import { initialRunState, reduceBatch, type Finding } from '../../run/reducer';
import { arrivalAt, initialTrace, rateSeries, reduceTrace, RAW_CAP } from '../../run/trace';
import type { CaseSummary, ScanEvent, SiteInfo } from '../../api/types';
import { buildGrid, gridLabel, gridSummary, nextIndex, startIndex, OTHER, WAITING_GROUP } from './grid';
import {
	analysisView,
	announcement,
	clock,
	duration,
	fallbackView,
	foundFeed,
	hitRate,
	recentOptions,
	scanView,
	storedCase,
	timeline,
	timelineKv,
	toggleKind
} from './scan';
import { diagnosticsCopy, eventLine, tracesText } from './diagnostics';
import { failedAfter, quotaAfter, withGap, RECORDINGS } from './recordings';
import { pauseBanner } from '../../ai/quota';

const basic = parseJsonl(basicText);
const interrupted = parseJsonl(interruptedText);
const play = (events: readonly ScanEvent[]) => ({
	state: reduceBatch(initialRunState(), events),
	trace: reduceTrace(initialTrace(), events)
});

const finding = (name: string, kind: Finding['kind'], id = name): Finding => ({
	id,
	kind,
	site_name: name,
	url: `https://example.test/${name}`,
	elapsed_ms: 10,
	confidence: null,
	context: null,
	transport: 'browser',
	no_browser: false,
	restored: false
});

const site = (name: string, category: string | null, nsfw = false): SiteInfo => ({
	name,
	category,
	url_main: `https://${name}.test/`,
	nsfw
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

describe('buildGrid', () => {
	const sites = [site('A', 'social'), site('B', 'social'), site('C', 'coding'), site('X', 'adult', true)];

	it('uses the site list when the run covers it, NSFW sites out unless the run includes them', () => {
		const m = buildGrid(sites, [finding('A', 'found'), finding('C', 'absent')], { total: 3, nsfw: false, finished: false });
		expect(m.usesSiteList).toBe(true);
		expect(m.groups.map((g) => g.category)).toEqual(['social', 'coding']);
		expect(m.cells.map((c) => [c.name, c.kind])).toEqual([
			['A', 'found'],
			['B', 'waiting'],
			['C', 'absent']
		]);
		expect(m.groups[0]?.found).toBe(1);
		expect(m.counts.waiting).toBe(1);
	});

	it('marks what a finished run never reached as not checked, and puts unknown sites in "other"', () => {
		const m = buildGrid(sites, [finding('A', 'found'), finding('Z', 'blocked')], { total: 3, nsfw: false, finished: true });
		expect(m.cells.find((c) => c.name === 'B')?.kind).toBe('unchecked');
		expect(m.groups[m.groups.length - 1]?.category).toBe(OTHER);
	});

	it('builds from results when the run covers fewer sites than the list (a recorded preview)', () => {
		const m = buildGrid(sites, [finding('C', 'found')], { total: 2, nsfw: false, finished: false });
		expect(m.usesSiteList).toBe(false);
		expect(m.cells.map((c) => [c.name, c.category, c.kind])).toEqual([
			['C', 'coding', 'found'],
			[null, WAITING_GROUP, 'waiting']
		]);
	});

	it('builds from results without a site list at all', () => {
		const m = buildGrid(null, [finding('A', 'found'), finding('A', 'absent', 'again')], { total: 1, nsfw: false, finished: true });
		expect(m.cells).toHaveLength(1);
		expect(m.cells[0]?.kind).toBe('absent'); // the latest answer wins
	});

	it('says the counts and the keys in its label, and lists found sites for screen readers', () => {
		const m = buildGrid(sites, [finding('A', 'found')], { total: 3, nsfw: false, finished: false });
		expect(gridLabel(m)).toBe(
			'Site grid, 3 sites. 1 checked: 1 found, 0 absent, 0 inconclusive, 0 blocked, 0 rejected. 2 waiting. Arrow keys move between sites, Enter opens the site.'
		);
		expect(gridSummary(m)).toBe('Found by category. social: A.');
		expect(startIndex(m)).toBe(0);
	});
});

describe('nextIndex (roving focus)', () => {
	// Two groups: 5 cells and 3 cells; 2 cells per visual line.
	const sites = ['a1', 'a2', 'a3', 'a4', 'a5', 'b1', 'b2', 'b3'].map((n) => site(n, n[0] === 'a' ? 'aa' : 'bb'));
	const m = buildGrid(sites, [], { total: 8, nsfw: false, finished: false });

	it('steps left and right through every cell, clamped at the ends', () => {
		expect(nextIndex(m, 0, 'ArrowRight', 2)).toBe(1);
		expect(nextIndex(m, 4, 'ArrowRight', 2)).toBe(5);
		expect(nextIndex(m, 7, 'ArrowRight', 2)).toBe(7);
		expect(nextIndex(m, 0, 'ArrowLeft', 2)).toBe(0);
	});

	it('moves a visual line up and down, crossing into the next group at the same column', () => {
		expect(nextIndex(m, 1, 'ArrowDown', 2)).toBe(3);
		expect(nextIndex(m, 3, 'ArrowDown', 2)).toBe(4); // a short last line: its last cell
		expect(nextIndex(m, 4, 'ArrowDown', 2)).toBe(5); // into group bb, column 0
		expect(nextIndex(m, 5, 'ArrowUp', 2)).toBe(4); // group aa's last line, column 0
		expect(nextIndex(m, 0, 'ArrowUp', 2)).toBe(0);
	});

	it('without a layout (jsdom), up and down jump groups', () => {
		expect(nextIndex(m, 2, 'ArrowDown', Number.POSITIVE_INFINITY)).toBe(7);
		expect(nextIndex(m, 6, 'ArrowUp', Number.POSITIVE_INFINITY)).toBe(1);
	});

	it('Home/End stay in the group, Ctrl+Home/End and PageUp/PageDown do not', () => {
		expect(nextIndex(m, 3, 'Home', 2)).toBe(0);
		expect(nextIndex(m, 1, 'End', 2)).toBe(4);
		expect(nextIndex(m, 1, 'End', 2, true)).toBe(7);
		expect(nextIndex(m, 6, 'Home', 2, true)).toBe(0);
		expect(nextIndex(m, 1, 'PageDown', 2)).toBe(5);
		expect(nextIndex(m, 6, 'PageUp', 2)).toBe(0);
		expect(nextIndex(m, 1, 'x', 2)).toBeNull();
	});
});

describe('the KPI filter', () => {
	it('presses and unpresses kinds, but never the last one, and never absent', () => {
		const one = new Set(['found'] as const);
		expect(toggleKind(one, 'found')).toEqual({ next: one, refused: true });
		expect(toggleKind(one, 'absent').refused).toBe(true);
		const two = toggleKind(one, 'blocked').next;
		expect([...two]).toEqual(['found', 'blocked']);
		expect([...toggleKind(two, 'found').next]).toEqual(['blocked']);
	});
});

describe('the run from the recorded fixtures', () => {
	it('a full run: every step done, the kv line, the feed newest first with run-clock times', () => {
		const { state, trace } = play(basic);
		const steps = timeline(state, trace);
		expect(steps.map((s) => [s.key, s.tone])).toEqual([
			['browser', 'done'],
			['model', 'done'],
			['sites', 'done'],
			['analysis', 'done'],
			['profile', 'done']
		]);
		expect(timelineKv(steps).every((i) => /s$|:\d\d$/.test(i.value))).toBe(true);
		const feed = foundFeed(state.findings, trace, 3);
		expect(feed).toHaveLength(3);
		expect(feed.every((r) => r.kind === 'found')).toBe(true);
		const live = feed.find((r) => !r.restored);
		expect(live?.when).toMatch(/^\+\d+:\d\d$/);
		expect(scanView(state)).toBe('run');
		expect(announcement(state)).toBe(`Scan complete, ${state.sites.counts.found} found`);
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
	it('keeps arrival times by seq, analysis start/end and a capped raw log', () => {
		const trace = reduceTrace(initialTrace(), basic);
		const first = basic.find((e) => e.type === 'site_result');
		expect(first && arrivalAt(trace, first.seq)).toBe(first?.at);
		expect(arrivalAt(trace, 1)).toBeNull();
		expect(trace.ai_started_at).not.toBeNull();
		expect(trace.ai_finished_at).not.toBeNull();
		const many = Array.from({ length: RAW_CAP + 10 }, () => basic[1] as ScanEvent);
		const capped = reduceTrace(initialTrace(), many);
		expect(capped.raw).toHaveLength(RAW_CAP);
		expect(capped.raw_dropped).toBe(10);
		expect(rateSeries(trace, 0, 1000, 4)).toHaveLength(4);
		expect(rateSeries(trace, null, 1000)).toEqual([]);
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

describe('fast-mode fallback banner', () => {
	it('says what failed in plain words and counts the fast-mode sites', () => {
		const { state, trace } = play(parseJsonl(fallbackText));
		const view = fallbackView(state);
		expect(view).toEqual({ why: 'Windows blocked the stealth browser.', reason: 'blocked', count: 6, needsSetup: false });
		const browser = timeline(state, trace).find((step) => step.key === 'browser');
		expect(browser?.detail).toBe('blocked · fast mode instead');
		expect(scanView(state)).toBe('run');
		expect(announcement(state)).toBe(`Scan complete, ${state.sites.counts.found} found`);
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
