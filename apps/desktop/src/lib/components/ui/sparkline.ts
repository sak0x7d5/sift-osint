/** Polyline points for a sparkline in a `width` x `height` viewBox: the
 * values spread evenly across, scaled from 0 (bottom) to the largest value
 * (top), with a 1-unit margin so the stroke stays inside. Fewer than two
 * values draw a flat line along the bottom. */
export function sparkPoints(values: readonly number[], width: number, height: number): string {
	if (values.length < 2) return `0,${height} ${width},${height}`;
	const clean = values.map((v) => (Number.isFinite(v) && v > 0 ? v : 0));
	const max = Math.max(...clean) || 1;
	const step = width / (clean.length - 1);
	const pad = 1;
	return clean.map((v, i) => `${round(i * step)},${round(height - pad - (v / max) * (height - 2 * pad))}`).join(' ');
}

const round = (n: number) => Math.round(n * 100) / 100;
