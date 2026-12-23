// What the Scan screen shows while a scan runs and once it is over: the strip
// of squares, the sentence under it, and the result lists. Pure: no DOM, no
// API. The state comes from the run reducer (`checks`, `board`, `findings`).

import type { SiteInfo } from '../../api/types';
import type { StatusKind } from '../../api/status';
import type { Check, Finding, RunState } from '../../run/reducer';

// ------------------------------------------------------------------ phases

/** Every site has answered (or there was nothing to check). The run itself
 * may go on: the found pages are still being read when analysis is on. */
export function sitesDone(s: RunState): boolean {
	return s.sites.finished_at !== null || s.sites.nothing_to_check !== null;
}

/** Sites are being checked (or are about to be). */
export function isChecking(s: RunState): boolean {
	return s.status === 'running' && !sitesDone(s);
}

/** How many sites the run covers. The engine says so once it starts on them;
 * until then the site list's own count stands in, so the strip has its size. */
export function siteTotal(s: RunState, expected: number | null): number {
	const known = s.sites.scan_total !== null || s.status !== 'running' ? s.sites.total : Math.max(s.sites.total, expected ?? 0);
	return Math.max(known, s.sites.completed, s.sites.restored + s.checks.length);
}

// --------------------------------------------------------------- the strip

export type SquareKind = StatusKind | 'unchecked' | 'running' | 'waiting';

export type Square = {
	kind: SquareKind;
	/** Null: the engine has not started on a site for this place yet. */
	name: string | null;
	/** Set once the site has answered. */
	url: string | null;
	/** Index into `checks`, for the board; null for stored rows and blanks. */
	check: number | null;
};

/** One square per site: rows from earlier scans, then every site in the order
 * the engine starts on them, then the ones still to come. A site that is
 * being checked, or waits for another try, keeps the place it started at. */
export function squares(s: RunState, total: number): Square[] {
	const urls = new Map<string, string | null>();
	const out: Square[] = [];
	for (const f of s.findings) {
		if (f.restored) out.push({ kind: f.kind, name: f.site_name, url: f.url, check: null });
		else urls.set(f.site_name, f.url);
	}
	for (const [index, check] of s.checks.entries()) {
		const done = check.state === 'done';
		out.push({
			kind: done ? (check.kind ?? 'inconclusive') : check.state === 'running' ? 'running' : 'waiting',
			name: check.site_name,
			url: done ? (urls.get(check.site_name) ?? null) : null,
			check: index
		});
	}
	while (out.length < total) out.push({ kind: 'unchecked', name: null, url: null, check: null });
	return out;
}

/** What a square means, for its tooltip and the key. Never colour alone. */
export function squareWord(kind: SquareKind, again: Check['again'] = null): string {
	switch (kind) {
		case 'found':
			return 'found';
		case 'absent':
			return 'not there';
		case 'inconclusive':
			return 'unclear';
		case 'blocked':
			return 'blocked';
		case 'rejected':
			return 'name not allowed';
		case 'running':
			return 'being checked';
		case 'waiting':
			return again === 'second_look' ? 'answered, gets a second look' : 'no answer yet, gets a second try';
		case 'unchecked':
			return 'still to check';
	}
}

/** SiteStrip.svelte has a style rule for each of these numbers of rows. */
export const MIN_ROWS = 4;
export const MAX_ROWS = 24;

export type StripSize = { rows: number; cols: number; pitch: number };

/** Rows and columns for `total` squares: about 15 px each, and never taller
 * than a fifth of the window, whatever the number of sites. */
export function stripSize(total: number, width: number, windowHeight: number): StripSize {
	const count = Math.max(1, total);
	const w = Math.max(1, width);
	const height = Math.min(168, Math.max(88, windowHeight * 0.185));
	const pitch = Math.min(16, Math.sqrt((height * w) / count));
	const rows = Math.min(MAX_ROWS, Math.max(MIN_ROWS, Math.round((pitch * count) / w)));
	const cols = Math.max(1, Math.ceil(count / rows));
	return { rows, cols, pitch: Math.min(w / cols, 18) };
}

// ---------------------------------------------------- the sentence under it

const sites = (n: number) => `${n} ${n === 1 ? 'site' : 'sites'}`;

/** What the scan is doing right now, in one sentence. */
export function statusLine(s: RunState, total: number): string {
	const running = s.checks.filter((c) => c.state === 'running');
	if (s.checks.length === 0) {
		const browser = s.phases.browser?.state;
		if (browser === 'installing') return 'Setting up the browser';
		if (browser === 'starting') return 'Starting the browser';
		return s.sites.started_at === null ? 'Getting ready' : 'Starting';
	}
	// A place that has just come free is taken before the answer that freed it
	// is counted, so for an instant one site too many looks busy.
	const places = (s.resolved?.concurrency.value ?? running.length) * (s.resolved?.transport.value === 'auto' ? 2 : 1);
	const busy = Math.min(running.length, places);
	const left = Math.max(0, total - s.sites.completed);
	if (s.sites.restored + s.checks.length < total) {
		if (busy === 0) return 'Starting the next sites';
		return s.sites.live_completed === 0 ? `Checking the first ${sites(busy)}` : `Checking ${sites(busy)} right now`;
	}
	if (left === 0) return 'Finishing';
	const again = running.length > 0 && running.every((c) => c.tries > 1);
	if (left === 1) return again ? 'Trying the last site once more' : 'Waiting for the last site';
	return again ? `Trying the last ${left} sites once more` : `Waiting for the last ${left} sites`;
}

/** Near the end the scan is only waiting, and every request has a limit: the
 * seconds the slowest one has left. Null while sites are still to be started,
 * or while one is still queueing (its limit has not begun). */
export function secondsLeft(s: RunState, total: number, now: number): number | null {
	if (s.checks.length === 0 || s.sites.restored + s.checks.length < total) return null;
	let end = 0;
	for (const c of s.checks) {
		if (c.state === 'waiting') return null;
		if (c.state === 'running') end = Math.max(end, c.since_at + c.limit_ms);
	}
	const left = Math.ceil((end - now) / 1000);
	return left > 0 ? left : null;
}

// ------------------------------------------------------------- the results

export type ResultTab = 'found' | 'silent' | 'absent';

/** Rows of one tab. `silent`: no usable answer, so an account could exist. */
export function tabRows(findings: readonly Finding[], tab: ResultTab): Finding[] {
	return findings.filter((f) => (tab === 'found' || tab === 'absent' ? f.kind === tab : f.kind !== 'found' && f.kind !== 'absent'));
}

/** Why a site gave no usable answer, from what the engine recorded. */
export function silentReason(f: Pick<Finding, 'kind' | 'context'>): string {
	if (f.kind === 'blocked') return 'Blocked by bot protection';
	if (f.kind === 'rejected') return 'Name not allowed there';
	const context = f.context ?? '';
	if (/^timeout error/i.test(context)) return 'Timed out';
	if (/^(connection|connection reset|dns|network \/ tls) error/i.test(context)) return 'Could not connect';
	if (/^[a-z ]*\berror$/i.test(context)) return 'The check failed';
	return 'Page was unclear';
}

/** Sites worth asking again: everything without an answer, except where the
 * site does not allow such a name at all. */
export function retryable(findings: readonly Finding[]): string[] {
	return tabRows(findings, 'silent')
		.filter((f) => f.kind !== 'rejected')
		.map((f) => f.site_name);
}

export type ResultGroup = { name: string; rows: { finding: Finding; note: string | null }[] };

const OTHER = 'Other';
const byName = (a: { finding: Finding }, b: { finding: Finding }) => a.finding.site_name.localeCompare(b.finding.site_name);

/** The rows of a tab under headings: found and absent by the site's category,
 * no answer by its reason. Largest group first. Categories with a single row
 * share the last heading, each row saying its own, so a scan with many small
 * categories does not become a list of headings. */
export function resultGroups(rows: readonly Finding[], tab: ResultTab, list: readonly SiteInfo[] | null): ResultGroup[] {
	const category = new Map((list ?? []).map((site) => [site.name, site.category]));
	const heading = (f: Finding) => {
		if (tab === 'silent') return silentReason(f);
		const name = category.get(f.site_name)?.trim() ?? '';
		if (name === '') return OTHER;
		return /nsfw/i.test(name) ? 'NSFW' : name.charAt(0).toUpperCase() + name.slice(1);
	};
	const groups = new Map<string, Finding[]>();
	for (const f of rows) {
		const name = heading(f);
		const group = groups.get(name);
		if (group) group.push(f);
		else groups.set(name, [f]);
	}
	const alone = (name: string, items: readonly Finding[]) => tab !== 'silent' && (name === OTHER || items.length === 1);
	const out: ResultGroup[] = [];
	const rest: ResultGroup['rows'] = [];
	for (const [name, items] of groups) {
		if (alone(name, items)) for (const finding of items) rest.push({ finding, note: name === OTHER ? null : name });
		else out.push({ name, rows: items.map((finding) => ({ finding, note: null })).sort(byName) });
	}
	out.sort((a, b) => b.rows.length - a.rows.length || a.name.localeCompare(b.name));
	if (rest.length > 0) out.push({ name: out.length > 0 ? 'Other categories' : 'All sites', rows: rest.sort(byName) });
	return out;
}

/** "github.com/avery": an address without what every address has. */
export function shortUrl(url: string): string {
	return url.replace(/^https?:\/\/(www\.)?/i, '').replace(/\/$/, '');
}
