// A small side log kept next to the run reducer, for what the reducer's state
// does not hold and the Scan screen still draws: when each site result
// arrived (the speed graph), when analysis started and ended, and the last raw
// events (both for the diagnostics drawer). Additive: the reducer and its
// contract tests are untouched.
//
// Pure, like the reducer: `reduceTrace(trace, events)` never mutates `trace`.

import type { ScanEvent } from '../api/types';

/** Raw events kept for the diagnostics drawer. A full scan is about 1,500: two
 * for each of ~700 sites, and a third for one that needs a second try. */
export const RAW_CAP = 2_000;
/** Result arrival times kept (a full scan is ~700; a long run is capped). */
export const ARRIVALS_CAP = 5_000;

export type RunTrace = {
	/** When each site_result arrived, on the run clock, in order. */
	arrivals: { at: number }[];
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
		if (event.type === 'site_result') next.arrivals.push({ at: event.at });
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
