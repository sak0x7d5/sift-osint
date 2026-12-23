import { describe, expect, it } from 'vitest';
import { speedAt } from './speed';

/** One answer every `gap` ms, from 0 to `until`. */
const steady = (gap: number, until: number) => Array.from({ length: Math.floor(until / gap) }, (_, i) => ({ at: i * gap }));

describe('speedAt', () => {
	it('reads a steady stream as its rate', () => {
		expect(speedAt(steady(100, 60_000), 30_000)).toBeCloseTo(10, 0);
		expect(speedAt(steady(500, 60_000), 30_000)).toBeCloseTo(2, 0);
	});

	it('falls to nothing within seconds once answers stop', () => {
		const arrivals = steady(100, 20_000);
		expect(speedAt(arrivals, 20_000)).toBeGreaterThan(8);
		expect(speedAt(arrivals, 24_000)).toBeLessThan(3);
		expect(speedAt(arrivals, 35_000)).toBeLessThan(0.05);
	});

	it('counts only what had arrived by then, and nothing before the first', () => {
		const arrivals = [{ at: 5_000 }, { at: 9_000 }];
		expect(speedAt(arrivals, 4_000)).toBe(0);
		expect(speedAt(arrivals, 6_000)).toBe(speedAt([{ at: 5_000 }], 6_000));
		expect(speedAt([], 1_000)).toBe(0);
	});

	it('drawn small it keeps the shape and loses the noise', () => {
		const bursts = Array.from({ length: 40 }, (_, i) => ({ at: Math.floor(i / 10) * 10_000 }));
		const swing = (coarse: number) => {
			const values = Array.from({ length: 30 }, (_, i) => speedAt(bursts, 10_000 + i * 700, coarse));
			return Math.max(...values) - Math.min(...values);
		};
		expect(swing(8)).toBeLessThan(swing(0) / 3);
	});
});
