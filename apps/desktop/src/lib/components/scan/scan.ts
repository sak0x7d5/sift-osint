// Pure helpers for the Scan screen (TAURI_UI_DESIGN.md 7.3, 11): the recent
// usernames in the prompt, the run-settings line, the KPI filter rule, the
// timeline, the found feed and the one announcement. No DOM, no API.

import type { AppStatus, CaseSummary, SettingsView } from '../../api/types';
import type { StatusKind } from '../../api/status';
import type { Finding, RunState } from '../../run/reducer';
import { aiDone, aiLeftPending, phaseElapsed } from '../../run/reducer';
import { arrivalAt, type RunTrace } from '../../run/trace';
import { parseDate, relativeLabel } from '../../format';

// ------------------------------------------------------------------ numbers

/** "1:12", "12:05", "1:02:03" (run clock). */
export function clock(ms: number): string {
	const total = Math.max(0, Math.floor(ms / 1000));
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const sec = String(total % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
}

/** A step's duration: "2.1 s" under a minute, else the clock. */
export function duration(ms: number): string {
	return ms < 60_000 ? `${(Math.max(0, ms) / 1000).toFixed(1)} s` : clock(ms);
}

/** A time on the run clock: "+0:58". */
export function offset(ms: number): string {
	return `+${clock(ms)}`;
}

/** "1.3%" (one decimal), "0.0%" when there is nothing to divide by. */
export function hitRate(found: number, total: number): string {
	return total > 0 ? `${((found / total) * 100).toFixed(1)}%` : '0.0%';
}

// --------------------------------------------------------- recent usernames

/** Newest first, by last scan; unknown dates last. */
export function byRecent(cases: readonly CaseSummary[]): CaseSummary[] {
	const time = (c: CaseSummary) => parseDate(c.last_scanned_at)?.getTime() ?? -Infinity;
	return [...cases].sort((a, b) => time(b) - time(a));
}

/** The combobox's options: the last `limit` usernames, or, while typing, the
 * newest `limit` whose name contains the text (case-insensitive). */
export function recentOptions(cases: readonly CaseSummary[], query: string, limit = 5): CaseSummary[] {
	const q = query.trim().toLowerCase();
	const sorted = byRecent(cases);
	return (q === '' ? sorted : sorted.filter((c) => c.username.toLowerCase().includes(q))).slice(0, limit);
}

/** The stored case with exactly this name (usernames are case-sensitive). */
export function storedCase(cases: readonly CaseSummary[], name: string): CaseSummary | null {
	const n = name.trim();
	return cases.find((c) => c.username === n) ?? null;
}

/** "9 found · 1.3% · 3 days ago". */
export function caseMeta(c: CaseSummary, now: Date = new Date()): { found: number; rest: string } {
	return { found: c.counts.found, rest: ` found · ${hitRate(c.counts.found, c.sites_checked)} · ${relativeLabel(c.last_scanned_at, now)}` };
}

// ------------------------------------------------------------ run settings

export type SettingsItem = { key: string; value: string };

const FETCHING: Record<string, string> = { auto: 'auto', browser: 'browser', http: 'fast (no browser)' };

/** The model the run would use, or null (no model set up). */
export function configuredModel(status: AppStatus | null, settings: SettingsView | null): string | null {
	if (status && !status.ai.configured) return null;
	const name = status?.ai.model ?? settings?.values.ai?.model ?? '';
	return name.trim() === '' ? (status?.ai.configured ? 'set' : null) : name;
}

/** The YOUR SETTINGS line: every value the run will use (proxy lives in the
 * OPSEC strip). Null while the settings are unknown. */
export function settingsLine(settings: SettingsView | null, model: string | null): SettingsItem[] | null {
	const scan = settings?.values.scan;
	if (!scan) return null;
	return [
		{ key: 'Fetching', value: FETCHING[scan.transport] ?? scan.transport },
		{ key: 'At a time', value: String(scan.concurrency) },
		{ key: 'Timeout', value: `${scan.timeout} s` },
		{ key: 'NSFW', value: scan.nsfw ? 'on' : 'off' },
		{ key: 'Model', value: model ?? 'none' }
	];
}

// --------------------------------------------------------------- the filter

/** The KPI buttons, in the mockup's order; absent is a plain count, never a filter. */
export const FILTER_KINDS: readonly StatusKind[] = ['found', 'inconclusive', 'blocked', 'rejected'];

export const DEFAULT_VISIBLE: ReadonlySet<StatusKind> = new Set<StatusKind>(['found']);

/** Press or unpress one kind. The last visible kind cannot be unpressed. */
export function toggleKind(
	visible: ReadonlySet<StatusKind>,
	kind: StatusKind
): { next: ReadonlySet<StatusKind>; refused: boolean } {
	if (kind === 'absent') return { next: visible, refused: true };
	const next = new Set(visible);
	if (next.has(kind)) {
		if (next.size === 1) return { next: visible, refused: true };
		next.delete(kind);
	} else {
		next.add(kind);
	}
	return { next, refused: false };
}

// ---------------------------------------------------------------- timeline

export type StepTone = 'done' | 'now' | 'wait' | 'skip' | 'fail';
export type TimelineStep = {
	key: 'browser' | 'model' | 'sites' | 'analysis' | 'profile';
	label: string;
	tone: StepTone;
	state: string;
	detail: string;
	/** The step's duration once it finished, for the finished kv line. */
	ms: number | null;
};

export function isFastMode(s: RunState): boolean {
	return s.fast_mode !== null || s.resolved?.transport.value === 'http';
}

/** What failed, in plain words, for the fast-mode fallback banner. */
const FALLBACK_WHY: Record<string, string> = {
	not_installed: 'The stealth browser is not installed.',
	consent_required: "The stealth browser's license has not been accepted yet.",
	blocked: 'Windows blocked the stealth browser.',
	launch_failed: 'The stealth browser did not start.',
	unsupported: 'The stealth browser does not run on this system.',
	crashed: 'The stealth browser stopped part-way through the scan.'
};

export type FallbackView = {
	/** What failed, one plain sentence. */
	why: string;
	reason: string;
	/** Sites checked in fast mode because of it; null until the scan ends. */
	count: number | null;
	/** Downloading (or accepting) the browser is the fix, not a retry. */
	needsSetup: boolean;
};

/** The browser failed and the scan carried on over plain HTTP (the owner's
 * policy: never silently, never fatal). Null when that did not happen. */
export function fallbackView(s: RunState): FallbackView | null {
	const b = s.browser_unavailable;
	if (!b || b.fatal || b.fallback !== 'fast_mode') return null;
	return {
		why: FALLBACK_WHY[b.reason] ?? 'The stealth browser could not be used.',
		reason: b.reason,
		count: s.fast_fallback,
		needsSetup: b.reason === 'not_installed' || b.reason === 'consent_required'
	};
}

function ended(s: RunState): boolean {
	return s.status === 'finished' || s.status === 'lost';
}

export function timeline(s: RunState, trace: RunTrace): TimelineStep[] {
	const now = s.last_at;
	const fast = isFastMode(s);
	const done = (key: TimelineStep['key'], label: string, state: string, ms: number): TimelineStep => ({
		key,
		label,
		tone: 'done',
		state,
		detail: duration(ms),
		ms
	});
	const step = (key: TimelineStep['key'], label: string, tone: StepTone, state: string, detail: string): TimelineStep => ({
		key,
		label,
		tone,
		state,
		detail,
		ms: null
	});

	// Browser
	let browser: TimelineStep;
	const b = s.phases.browser;
	if (b?.state === 'unavailable') {
		const reason = s.browser_unavailable?.reason;
		const what = reason === 'blocked' ? 'blocked' : reason === 'crashed' ? 'stopped mid-scan' : 'did not start';
		browser = step(
			'browser',
			'Browser',
			'fail',
			'Failed',
			s.browser_unavailable?.fallback === 'fast_mode' ? `${what} · fast mode instead` : what
		);
	} else if (b?.state === 'ready') {
		browser = done('browser', 'Browser', 'Ready', phaseElapsed(b, now) ?? 0);
	} else if (b) {
		browser = ended(s)
			? step('browser', 'Browser', 'skip', 'Stopped', 'while starting')
			: step('browser', 'Browser', 'now', b.state === 'installing' ? 'Installing' : 'Starting', `since ${offset(b.since_at)}`);
	} else if (fast) {
		browser = step('browser', 'Browser', 'skip', 'Skipped', 'fast mode');
	} else {
		browser = ended(s)
			? step('browser', 'Browser', 'skip', 'Not needed', 'no site needed it')
			: step('browser', 'Browser', 'wait', 'Waiting', 'starts when a site needs it');
	}

	// Model
	let model: TimelineStep;
	const m = s.phases.model;
	if (!s.analyse) model = step('model', 'Model', 'skip', 'Skipped', 'analysis off');
	else if (m?.state === 'ready') model = done('model', 'Model', 'Ready', phaseElapsed(m, now) ?? 0);
	else if (m?.state === 'failed') model = step('model', 'Model', 'fail', 'Failed', 'pages stay waiting');
	else if (m) model = ended(s) ? step('model', 'Model', 'skip', 'Stopped', 'while starting') : step('model', 'Model', 'now', 'Starting', `since ${offset(m.since_at)}`);
	else model = ended(s) ? step('model', 'Model', 'skip', 'Not started', '') : step('model', 'Model', 'wait', 'Waiting', 'starts with the scan');

	// Sites
	let sites: TimelineStep;
	const { started_at, finished_at, nothing_to_check } = s.sites;
	if (finished_at !== null && started_at !== null) sites = done('sites', 'Sites', 'Done', finished_at - started_at);
	else if (nothing_to_check !== null) sites = step('sites', 'Sites', 'done', 'Nothing to check', `${nothing_to_check} stored`);
	else if (s.status === 'lost') sites = step('sites', 'Sites', 'wait', 'Unknown', 'lost track');
	else if (s.outcome === 'interrupted') sites = step('sites', 'Sites', 'skip', 'Stopped', 'by you');
	else if (s.outcome === 'failed') sites = step('sites', 'Sites', 'fail', 'Failed', started_at === null ? 'did not start' : 'part-way');
	else if (started_at !== null) sites = step('sites', 'Sites', 'now', 'Running', `since ${offset(started_at)}`);
	else sites = step('sites', 'Sites', 'wait', 'Waiting', 'starts after setup');

	// Analysis
	let analysis: TimelineStep;
	if (!s.analyse) analysis = step('analysis', 'Analysis', 'skip', 'Off', 'not requested');
	else if (trace.ai_finished_at !== null && s.status !== 'lost')
		analysis = done('analysis', 'Analysis', 'Done', trace.ai_finished_at - (trace.ai_started_at ?? trace.ai_finished_at));
	else if (ended(s)) {
		const pending = aiLeftPending(s);
		analysis = step('analysis', 'Analysis', 'skip', trace.ai_started_at === null ? 'Not started' : 'Stopped', pending > 0 ? `${pending} pages waiting` : '');
	} else if (trace.ai_started_at !== null)
		analysis = step('analysis', 'Analysis', 'now', 'Running', `since ${offset(trace.ai_started_at)}`);
	else analysis = step('analysis', 'Analysis', 'wait', 'Waiting', 'starts with the first hit');

	// Profile
	let profile: TimelineStep;
	const p = s.phases.profile;
	if (!s.analyse) profile = step('profile', 'Profile', 'skip', 'Off', 'not requested');
	else if (p?.state === 'ready') profile = done('profile', 'Profile', 'Built', phaseElapsed(p, now) ?? 0);
	else if (p?.state === 'cached') profile = { ...done('profile', 'Profile', 'Unchanged', phaseElapsed(p, now) ?? 0), detail: 'already up to date' };
	else if (p?.state === 'failed') profile = step('profile', 'Profile', 'fail', 'Failed', 'the stored one is kept');
	else if (p?.state === 'stopped') profile = step('profile', 'Profile', 'skip', 'Stopped', 'while building');
	else if (p) profile = step('profile', 'Profile', 'now', 'Building', `since ${offset(p.since_at)}`);
	else profile = ended(s) ? step('profile', 'Profile', 'skip', 'Not built', '') : step('profile', 'Profile', 'wait', 'Waiting', 'starts after analysis');

	const steps = [browser, model, sites, analysis, profile];
	// A lost view cannot say how a step ended: only what it saw land.
	if (s.status === 'lost') {
		return steps.map((st) => (st.tone === 'done' || st.tone === 'fail' ? st : { ...st, tone: 'wait' as const, state: 'Unknown', detail: 'lost track', ms: null }));
	}
	return steps;
}

/** The finished kv line: a duration where the step ran, else its state. */
export function timelineKv(steps: readonly TimelineStep[]): { key: string; value: string }[] {
	return steps.map((step) => ({ key: step.label, value: step.ms !== null ? duration(step.ms) : step.state.toLowerCase() }));
}

// --------------------------------------------------------------- the feed

export type FeedRow = Finding & { when: string | null };

/** Found rows, latest first, with their time on the run clock (restored
 * rows have none: they are marked stored instead). */
export function foundFeed(findings: readonly Finding[], trace: RunTrace, limit = 8): FeedRow[] {
	const rows: FeedRow[] = [];
	for (let i = findings.length - 1; i >= 0 && rows.length < limit; i--) {
		const f = findings[i];
		if (!f || f.kind !== 'found') continue;
		const at = f.restored ? null : arrivalAt(trace, Number(f.id));
		rows.push({ ...f, when: at === null ? null : offset(at) });
	}
	return rows;
}

export function foundCount(findings: readonly Finding[]): number {
	let n = 0;
	for (const f of findings) if (f.kind === 'found') n += 1;
	return n;
}

// -------------------------------------------------------------- analysis

export type AnalysisView = {
	done: number;
	/** Final total once scheduling closed, else null ("more may come"). */
	total: number | null;
	scheduled: number;
	withFacts: number;
	noFacts: number;
	pending: number;
	current: string | null;
};

export function analysisView(s: RunState): AnalysisView {
	const done = aiDone(s);
	const total = s.ai.closed ? (s.ai.scheduled_total ?? s.ai.scheduled) : null;
	// Pending = not (yet) read: everything scheduled that has no result, plus
	// the failed and deferred pages, which stay waiting and retryable.
	const pending =
		s.status === 'finished'
			? aiLeftPending(s)
			: Math.max(0, s.ai.scheduled - s.ai.with_facts - s.ai.no_facts - s.ai.skipped);
	return {
		done,
		total,
		scheduled: s.ai.scheduled,
		withFacts: s.ai.with_facts,
		noFacts: s.ai.no_facts,
		pending,
		current: s.ai.current ? (s.ai.current.site_name ?? `site ${s.ai.current.site_id}`) : null
	};
}

// --------------------------------------------------------- live region

/** The ONE announcement of a run: its outcome, never a row. */
export function announcement(s: RunState): string {
	if (s.status === 'lost') return 'This view lost track of the scan. Results saved so far are in the Library.';
	if (s.status !== 'finished') return '';
	if (s.outcome === 'completed') return `Scan complete, ${s.sites.counts.found} found`;
	if (s.outcome === 'interrupted') return 'Scan stopped. Partial results are saved.';
	return `Scan failed: ${s.error?.message ?? 'unknown error'}`;
}

/** Which layout the screen shows for this run state. A failed run goes back
 * to the form, with its error above it (the mockup's blocked / failed states). */
export function scanView(s: RunState): 'idle' | 'run' {
	if (s.status === 'running' || s.status === 'lost') return 'run';
	if (s.status === 'finished' && s.outcome !== 'failed') return 'run';
	return 'idle';
}
