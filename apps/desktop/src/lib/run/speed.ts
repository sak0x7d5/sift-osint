// How fast answers are coming in, from the times they arrived.
//
// Not a mean since the start: that hides both a burst and a stall (it still
// says 8 a second while nothing has answered for a minute). Each answer adds a
// small bump that rises and fades over about four seconds, so the curve is
// smooth, and it falls to zero by itself when answers stop.

/** Answers a second at `at` (ms on the run clock). `arrivals` in time order.
 * `coarse` (seconds a drawn step stands for) widens the look back, so a long
 * scan drawn small shows its shape and not its noise. */
export function speedAt(arrivals: readonly { at: number }[], at: number, coarse = 0): number {
	const tau = Math.max(1.3, coarse * 1.2);
	let lo = 0;
	let hi = arrivals.length;
	while (lo < hi) {
		const mid = (lo + hi) >> 1;
		if ((arrivals[mid]?.at ?? Infinity) <= at) lo = mid + 1;
		else hi = mid;
	}
	let sum = 0;
	for (let i = lo - 1; i >= 0; i--) {
		const age = (at - (arrivals[i]?.at ?? at)) / 1000;
		if (age > tau * 9) break;
		sum += (age / (tau * tau)) * Math.exp(-age / tau);
	}
	return sum;
}
