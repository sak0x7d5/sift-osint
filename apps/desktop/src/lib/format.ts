// Time formats carried from the terminal UI (tui-inventory 10.29):
// scan elapsed in whole seconds (`Ns`, `MmSSs`, `HhMMm`); a site's response in
// ms under a second, else `12.3s`; sub-second phases as `<1s`.

export function elapsedLabel(ms: number): string {
	const total = Math.max(0, Math.floor(ms / 1000));
	if (total < 60) return `${total}s`;
	const minutes = Math.floor(total / 60);
	if (minutes < 60) return `${minutes}m${String(total % 60).padStart(2, '0')}s`;
	const hours = Math.floor(minutes / 60);
	return `${hours}h${String(minutes % 60).padStart(2, '0')}m`;
}

export function responseLabel(ms: number): string {
	if (ms < 1000) return `${Math.round(ms)}ms`;
	return `${(ms / 1000).toFixed(1)}s`;
}

export function phaseLabel(ms: number | null): string {
	if (ms === null) return '';
	if (ms < 1000) return '<1s';
	return elapsedLabel(ms);
}

export function plural(n: number, one: string, many = `${one}s`): string {
	return `${n} ${n === 1 ? one : many}`;
}

// ---- Dates for people (TAURI_UI_DESIGN.md 11.2-4) -------------------------
// Relative first, the plain date beside it in a quieter tone: "3 days ago ·
// 15 Nov". ISO never appears in visible text, only in `datetime=`. Local time,
// English month names written out here (not Intl), so the output is the same
// on every machine. Ages are in days up to a month, because calibration's
// 14-day staleness is judged in days ("20 days ago", not "3 weeks ago").

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const;
const DAY_MS = 86_400_000;

/** Never stored (null / empty) → "never"; stored but unreadable → "unknown". */
export const NEVER = 'never';
export const UNKNOWN = 'unknown';

/** `null` for no value, `undefined` for a value that is not a date. */
export function parseDate(iso: string | null | undefined): Date | null | undefined {
	if (iso === null || iso === undefined || iso.trim() === '') return null;
	const d = new Date(iso);
	return Number.isNaN(d.getTime()) ? undefined : d;
}

function startOfDay(d: Date): number {
	return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

/** "just now", "12 min ago", "today", "yesterday", "3 days ago", "2 months ago", "1 year ago". */
export function relativeLabel(iso: string | null | undefined, now: Date = new Date()): string {
	const d = parseDate(iso);
	if (d === null) return NEVER;
	if (d === undefined) return UNKNOWN;
	const ms = now.getTime() - d.getTime();
	if (ms < -60_000) return 'in the future';
	if (ms < 60_000) return 'just now';
	if (ms < 3_600_000) return `${Math.floor(ms / 60_000)} min ago`;
	const days = Math.round((startOfDay(now) - startOfDay(d)) / DAY_MS);
	if (days <= 0) return 'today';
	if (days === 1) return 'yesterday';
	if (days <= 30) return `${days} days ago`;
	let months = (now.getFullYear() - d.getFullYear()) * 12 + (now.getMonth() - d.getMonth());
	if (now.getDate() < d.getDate()) months -= 1;
	months = Math.max(1, months);
	if (months < 12) return `${plural(months, 'month')} ago`;
	return `${plural(Math.floor(months / 12), 'year')} ago`;
}

/** "15 Nov" this year, "15 Nov 2025" otherwise. */
export function plainDate(iso: string | null | undefined, now: Date = new Date()): string {
	const d = parseDate(iso);
	if (d === null) return NEVER;
	if (d === undefined) return UNKNOWN;
	const day = `${d.getDate()} ${MONTHS[d.getMonth()]}`;
	return d.getFullYear() === now.getFullYear() ? day : `${day} ${d.getFullYear()}`;
}

/** "29 Oct 2026, 21:40": the full form, for tooltips and headers. */
export function dateTimeLabel(iso: string | null | undefined): string {
	const d = parseDate(iso);
	if (d === null) return NEVER;
	if (d === undefined) return UNKNOWN;
	const hh = String(d.getHours()).padStart(2, '0');
	const mm = String(d.getMinutes()).padStart(2, '0');
	return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}, ${hh}:${mm}`;
}

/** "3 days ago · 15 Nov" in one string (for aria-labels and plain text). */
export function peopleDate(iso: string | null | undefined, now: Date = new Date()): string {
	const d = parseDate(iso);
	if (d === null) return NEVER;
	if (d === undefined) return UNKNOWN;
	return `${relativeLabel(iso, now)} · ${plainDate(iso, now)}`;
}
