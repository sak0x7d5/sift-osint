// A small side log kept next to the run reducer, for what the reducer's state
// does not hold and the Scan screen still draws: when each site result
// arrived (the feed's "+0:58" and the run-rate sparkline), when analysis
// started and ended (the timeline), and the last raw events (the diagnostics
// drawer). Additive: the reducer and its contract tests are untouched.
//
// Pure, like the reducer: `reduceTrace(trace, events)` never mutates `trace`.

import type { ScanEvent } from '../api/types';

/** Raw events kept for the diagnostics drawer. */
export const RAW_CAP = 500;
/** Result arrival times kept (a full scan is ~700; a long run is capped). */
export const ARRIVALS_CAP = 5_000;

export type RunTrace = {
	/** seq → `at` of every site_result (for the feed's time offset). */
	arrivals: { seq: number; at: number }[];
	ai_started_at: number | null;
	ai_finished_at: number | null;
	raw: ScanEvent[];
	raw_dropped: number;
};

export function initialTrace(): RunTrace {
	return { arrivals: [], ai_started_at: null, ai_finished_at: null, raw: [], raw_dropped: 0 };
}

export function reduceTrace(trace: RunTrace, events: readonly ScanEvent[]): RunTrace {
	if (events.length === 0) return trace;
	const next: RunTrace = { ...trace, arrivals: [...trace.arrivals], raw: [...trace.raw] };
	for (const event of events) {
		next.raw.push(event);
		if (event.type === 'site_result') next.arrivals.push({ seq: event.seq, at: event.at });
		else if ((event.type === 'ai_job_started' || event.type === 'ai_job_scheduled') && next.ai_started_at === null)
			next.ai_started_at = event.at;
		else if (event.type === 'ai_pass_finished') next.ai_finished_at = event.at;
	}
	if (next.raw.length > RAW_CAP) {
		const over = next.raw.length - RAW_CAP;
		next.raw.splice(0, over);
		next.raw_dropped += over;
	}
	if (next.arrivals.length > ARRIVALS_CAP) next.arrivals.splice(0, next.arrivals.length - ARRIVALS_CAP);
	return next;
}

/** `at` of the site_result with this seq, or null (restored rows, dropped). */
export function arrivalAt(trace: RunTrace, seq: number): number | null {
	// Arrivals are in seq order: binary search.
	let lo = 0;
	let hi = trace.arrivals.length - 1;
	while (lo <= hi) {
		const mid = (lo + hi) >> 1;
		const item = trace.arrivals[mid];
		if (!item) break;
		if (item.seq === seq) return item.at;
		if (item.seq < seq) lo = mid + 1;
		else hi = mid - 1;
	}
	return null;
}

/** Sites completed per interval, for the run-rate sparkline: `buckets` equal
 * intervals from `from` to `to` (ms on the run clock). Empty before two
 * intervals exist. */
export function rateSeries(trace: RunTrace, from: number | null, to: number, buckets = 24): number[] {
	if (from === null || to <= from || trace.arrivals.length === 0) return [];
	const width = Math.max(1, (to - from) / buckets);
	const counts = Array.from({ length: buckets }, () => 0);
	for (const { at } of trace.arrivals) {
		if (at < from) continue;
		const i = Math.min(buckets - 1, Math.floor((at - from) / width));
		counts.splice(i, 1, (counts[i] ?? 0) + 1);
	}
	return counts;
}
