import { describe, expect, it } from 'vitest';
import { startRoute } from './start';

describe('startRoute', () => {
	it('opens Welcome on a first run', () => {
		expect(startRoute(true)).toBe('/welcome');
	});
	it('opens Scan otherwise, including when the status is unknown', () => {
		expect(startRoute(false)).toBe('/scan');
		expect(startRoute(null)).toBe('/scan');
		expect(startRoute(undefined)).toBe('/scan');
	});
});
