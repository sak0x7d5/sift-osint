import { describe, expect, it } from 'vitest';
import { runClock } from './clock';

describe('runClock', () => {
	it('keeps the event clock when not ticking', () => {
		expect(runClock(5_000, 1_000, 9_000, false)).toBe(5_000);
	});

	it('keeps the event clock before any event arrived', () => {
		expect(runClock(0, null, 9_000, true)).toBe(0);
	});

	it('carries on from the last event by the wall time since it arrived', () => {
		expect(runClock(5_000, 1_000, 4_500, true)).toBe(8_500);
	});

	it('never runs backwards when the wall clock is behind the arrival', () => {
		expect(runClock(5_000, 2_000, 1_000, true)).toBe(5_000);
	});
});
