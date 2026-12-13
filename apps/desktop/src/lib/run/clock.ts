// The Scan screen's elapsed clock. The engine's `at` (ms since the run
// started) only moves when an event arrives, so on a live run a quiet stretch
// (a slow site, the browser starting, the model loading) would freeze the
// clock. While a live run is going, the clock carries on from the last event
// by the wall time since it arrived. A recorded preview plays at its own
// speed, so it keeps the event clock; so does a run that has ended.

/** Elapsed ms on the run clock. `arrivedAt` is the wall time (ms) the last
 * event was received; `now` is the wall time now. */
export function runClock(lastAt: number, arrivedAt: number | null, now: number, ticking: boolean): number {
	if (!ticking || arrivedAt === null) return lastAt;
	return lastAt + Math.max(0, now - arrivedAt);
}
