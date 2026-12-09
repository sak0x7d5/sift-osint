// Identicon cells (TAURI_UI_DESIGN.md 11.2-3): a symmetric 5x5 pattern from a
// pure hash of the username. Identity, not decoration; one hue, set in CSS.
// The hash is the mockup's (fd.js fillIdc), copied exactly: FNV-1a 32-bit over
// the UTF-16 code units, then bit (r*3 + mirrored column) of the hash per cell.

/** FNV-1a, 32 bit, over UTF-16 code units. */
export function fnv1a(text: string): number {
	let h = 2166136261;
	for (let i = 0; i < text.length; i++) {
		h ^= text.charCodeAt(i);
		h = Math.imul(h, 16777619) >>> 0;
	}
	return h >>> 0;
}

/** 25 cells, row-major. Columns 3 and 4 mirror 1 and 0. A hash whose 15 used
 * bits are all zero (1 in 32768) would draw an empty box, which reads as
 * "nothing here"; it gets the centre cell instead, still symmetric. */
export function cellsFromHash(h: number): boolean[] {
	const cells: boolean[] = [];
	for (let r = 0; r < 5; r++) {
		for (let c = 0; c < 5; c++) {
			const cc = c < 3 ? c : 4 - c;
			cells.push(((h >>> (r * 3 + cc)) & 1) === 1);
		}
	}
	if (!cells.includes(true)) cells[12] = true;
	return cells;
}

export function identiconCells(username: string): boolean[] {
	return cellsFromHash(fnv1a(username));
}
