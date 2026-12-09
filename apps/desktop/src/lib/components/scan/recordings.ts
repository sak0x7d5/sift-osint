// The recorded scans the preview can play. Three are the reducer's contract
// fixtures as written; three more are derived from the full one in code, so
// the "lost track", "scan failed" and "AI paused" states can be seen without
// another file:
//  - lost: three events are dropped from the stream, a gap the reducer
//    must treat as a lost run (TAURI_UI_PLAN.md 4.5 rule 2);
//  - failed: the run ends part-way with a database error;
//  - quota: the provider's daily allowance runs out part-way, so every later
//    page is deferred (`quota_exhausted`) and stays waiting, as the engine
//    does once a provider-wide quota error is seen.
// Everything here is hand-written data replayed through the live reducer.
// Nothing is fetched and nothing is saved.

import basicText from '../../run/fixtures/scan-basic.jsonl?raw';
import interruptedText from '../../run/fixtures/scan-interrupted.jsonl?raw';
import browserText from '../../run/fixtures/scan-browser-unavailable.jsonl?raw';
import { parseJsonl } from '../../run/player';
import type { ScanEvent } from '../../api/types';

export type RecordingKey = 'basic' | 'interrupted' | 'browser' | 'lost' | 'failed' | 'quota';

export type Recording = { key: RecordingKey; label: string; text: () => string };

const toJsonl = (events: readonly ScanEvent[]) => events.map((e) => JSON.stringify(e)).join('\n');

/** The full recording with events `from`..`to` (seq, inclusive) removed. */
export function withGap(events: readonly ScanEvent[], from: number, to: number): ScanEvent[] {
	return events.filter((e) => e.seq < from || e.seq > to);
}

/** The full recording cut after `lastSeq`, ending in a failed run_finished. */
export function failedAfter(events: readonly ScanEvent[], lastSeq: number): ScanEvent[] {
	const kept = events.filter((e) => e.seq <= lastSeq);
	const last = kept[kept.length - 1];
	if (!last) return [];
	const finish: ScanEvent = {
		seq: last.seq + 1,
		job_id: last.job_id,
		at: last.at + 5,
		type: 'run_finished',
		outcome: 'failed',
		exit_code: 1,
		error: {
			code: 'database_unavailable',
			message: 'The results database could not be written (the disk is full).',
			detail: 'database error: unable to write to sift-osint.db: There is not enough space on the disk. (os error 112)'
		}
	};
	return [...kept, finish];
}

/** The full recording with the provider's allowance spent after `fromSeq`:
 * later AI jobs are deferred instead of read (no start, no trace), the pass
 * totals follow, and `seq` is renumbered so the stream has no gap. */
export function quotaAfter(events: readonly ScanEvent[], fromSeq: number): ScanEvent[] {
	const out: ScanEvent[] = [];
	const totals = { with_facts: 0, no_facts: 0, skipped: 0, failed: 0, deferred: 0 };
	for (const e of events) {
		const late = e.seq > fromSeq;
		if (late && (e.type === 'ai_job_started' || e.type === 'ai_trace')) continue;
		let next: ScanEvent = e;
		if (late && (e.type === 'ai_job_finished' || e.type === 'ai_job_failed')) {
			next = {
				seq: e.seq,
				job_id: e.job_id,
				at: e.at,
				type: 'ai_job_deferred',
				site_id: e.site_id,
				site_name: e.site_name,
				reason: 'quota_exhausted',
				cause: 'usage_limit'
			};
		}
		if (next.type === 'ai_job_finished') {
			if (next.outcome === 'with_facts') totals.with_facts += 1;
			else if (next.outcome === 'no_facts') totals.no_facts += 1;
			else totals.skipped += 1;
		} else if (next.type === 'ai_job_failed') totals.failed += 1;
		else if (next.type === 'ai_job_deferred') totals.deferred += 1;
		else if (next.type === 'ai_pass_finished') next = { ...next, ...totals };
		out.push({ ...next, seq: out.length + 1 });
	}
	return out;
}

export const RECORDINGS: readonly Recording[] = [
	{ key: 'basic', label: 'Full scan with analysis and a profile', text: () => basicText },
	{ key: 'interrupted', label: 'Fast mode, stopped part-way', text: () => interruptedText },
	{ key: 'browser', label: 'Browser blocked by Windows: the scan goes on in fast mode', text: () => browserText },
	{ key: 'lost', label: 'The view loses track (a gap in the events)', text: () => toJsonl(withGap(parseJsonl(basicText), 20, 22)) },
	{ key: 'failed', label: 'Scan failed part-way (disk full)', text: () => toJsonl(failedAfter(parseJsonl(basicText), 30)) },
	{
		key: 'quota',
		label: "Cloud AI runs out of free requests (AI paused)",
		text: () => toJsonl(quotaAfter(parseJsonl(basicText), 40))
	}
];

export const SPEEDS = [
	{ value: 0.1, label: 'slow' },
	{ value: 0.25, label: 'normal' },
	{ value: 1, label: 'fast' }
] as const;
