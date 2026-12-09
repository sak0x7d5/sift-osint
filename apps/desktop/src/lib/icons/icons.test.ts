import { describe, expect, it } from 'vitest';
import { ICON_NAMES, iconParts, type IconName } from './paths';

describe('icon set', () => {
	it('has the Lucide subset and the six status glyphs, each drawable', () => {
		expect(ICON_NAMES.length).toBeGreaterThanOrEqual(45);
		for (const g of ['found', 'absent', 'inconclusive', 'blocked', 'rejected', 'unsure'] as IconName[]) expect(ICON_NAMES).toContain(g);
		for (const name of ICON_NAMES) {
			const parts = iconParts(name);
			expect(parts.length, name).toBeGreaterThan(0);
			// Path data only: commands, numbers, separators. Nothing that could be markup or a URL.
			for (const p of parts) expect(p.d, name).toMatch(/^[MmLlHhVvCcSsQqTtAaZz0-9.,\s-]+$/);
		}
	});

	it('draws nothing for an unknown name', () => {
		expect(iconParts('no-such-icon' as IconName)).toEqual([]);
		expect(iconParts('constructor' as IconName)).toEqual([]);
	});
});
