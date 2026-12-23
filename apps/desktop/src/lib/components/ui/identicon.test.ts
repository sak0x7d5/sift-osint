import { describe, expect, it } from 'vitest';
import { cellsFromHash, fnv1a, identiconCells } from './identicon';

describe('identiconCells', () => {
	it('is deterministic and uses the mockup hash', () => {
		expect(fnv1a('')).toBe(2166136261);
		expect(fnv1a('a')).toBe(0xe40c292c); // FNV-1a 32-bit reference value
		expect(identiconCells('avery_stone')).toEqual(identiconCells('avery_stone'));
		expect(identiconCells('avery_stone')).not.toEqual(identiconCells('nightowl42'));
	});

	it('is mirror-symmetric, 25 cells', () => {
		for (const name of ['avery_stone', 'nightowl42', '7ghost', 'Ωμέγα', '<img src=x onerror=alert(1)>', '']) {
			const cells = identiconCells(name);
			expect(cells).toHaveLength(25);
			for (let r = 0; r < 5; r++) {
				expect(cells[r * 5 + 0]).toBe(cells[r * 5 + 4]);
				expect(cells[r * 5 + 1]).toBe(cells[r * 5 + 3]);
			}
		}
	});

	it('is never all off', () => {
		expect(cellsFromHash(0).filter(Boolean)).toHaveLength(1);
		expect(cellsFromHash(0)[12]).toBe(true);
		expect(cellsFromHash(0x8000).includes(true)).toBe(true); // bit 15 is unused
		for (let i = 0; i < 5000; i++) expect(identiconCells(`user${i}`).includes(true)).toBe(true);
	});
});
