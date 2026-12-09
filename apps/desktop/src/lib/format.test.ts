import { describe, expect, it } from 'vitest';
import { dateTimeLabel, peopleDate, plainDate, relativeLabel } from './format';

// Local-time dates, so the tests hold in every time zone.
const NOW = new Date(2026, 10, 18, 15, 0);
const at = (y: number, m: number, d: number, h = 12, min = 0) => new Date(y, m, d, h, min).toISOString();

describe('dates for people', () => {
	it('says how long ago, relative first', () => {
		expect(relativeLabel(new Date(NOW.getTime() - 20_000).toISOString(), NOW)).toBe('just now');
		expect(relativeLabel(at(2026, 10, 18, 14, 48), NOW)).toBe('12 min ago');
		expect(relativeLabel(at(2026, 10, 18, 9), NOW)).toBe('today');
		expect(relativeLabel(at(2026, 10, 17, 23), NOW)).toBe('yesterday');
		expect(relativeLabel(at(2026, 10, 15, 21, 40), NOW)).toBe('3 days ago');
		expect(relativeLabel(at(2026, 9, 29), NOW)).toBe('20 days ago');
		expect(relativeLabel(at(2026, 9, 10), NOW)).toBe('1 month ago');
		expect(relativeLabel(at(2026, 8, 1), NOW)).toBe('2 months ago');
		expect(relativeLabel(at(2024, 10, 1), NOW)).toBe('2 years ago');
	});

	it('writes the plain date without ISO, the year only when it differs', () => {
		expect(plainDate(at(2026, 10, 15), NOW)).toBe('15 Nov');
		expect(plainDate(at(2025, 0, 3), NOW)).toBe('3 Jan 2025');
		expect(dateTimeLabel(at(2026, 9, 29, 21, 40))).toBe('29 Oct 2026, 21:40');
		expect(peopleDate(at(2026, 10, 15, 21, 40), NOW)).toBe('3 days ago · 15 Nov');
		expect(peopleDate(at(2026, 10, 15), NOW)).not.toMatch(/\d{4}-\d{2}/);
	});

	it('says never for no date and unknown for a bad one', () => {
		for (const fn of [relativeLabel, plainDate, peopleDate]) {
			expect(fn(null, NOW)).toBe('never');
			expect(fn(undefined, NOW)).toBe('never');
			expect(fn('', NOW)).toBe('never');
			expect(fn('not a date', NOW)).toBe('unknown');
		}
		expect(dateTimeLabel(null)).toBe('never');
		expect(dateTimeLabel('2026-99-99')).toBe('unknown');
	});
});
