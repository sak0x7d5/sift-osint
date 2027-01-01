// What the Scan screen shows while a scan runs and once it is over: the line
// that says how it goes, and which site belongs to which result. Pure: no DOM,
// no API. The state comes from the run reducer (`checks`, `findings`).

import type { SiteInfo } from '../../api/types';
import type { Finding, RunState } from '../../run/reducer';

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
 * until then the site list's own count stands in, so the bar has its length. */
export function siteTotal(s: RunState, expected: number | null): number {
	const known = s.sites.scan_total !== null || s.status !== 'running' ? s.sites.total : Math.max(s.sites.total, expected ?? 0);
	return Math.max(known, s.sites.completed, s.sites.restored + s.checks.length);
}

// -------------------------------------------------------- the kinds of site

export const OTHER = 'Other';

/** The name of a site's category. */
export function kindName(category: string | null | undefined): string {
	const name = category?.trim() ?? '';
	if (name === '' || /^misc$/i.test(name)) return OTHER;
	return /nsfw/i.test(name) ? 'NSFW' : name.charAt(0).toUpperCase() + name.slice(1);
}

/** The kind of every site, and the kinds in one fixed order: the one with the
 * most sites first, the unsorted ones last. */
export function siteKinds(list: readonly SiteInfo[] | null): { of: Map<string, string>; order: string[] } {
	const of = new Map((list ?? []).map((site) => [site.name, kindName(site.category)]));
	const size = new Map<string, number>([[OTHER, 0]]);
	for (const kind of of.values()) if (kind !== OTHER) size.set(kind, (size.get(kind) ?? 0) + 1);
	return { of, order: [...size.keys()].sort((a, b) => (size.get(b) ?? 0) - (size.get(a) ?? 0) || a.localeCompare(b)) };
}

// ---------------------------------------------------- what it is doing

/** What the scan waits for when its speed says nothing: before the first answer,
 * and once every site was started. Null in between. The names are there only at
 * the end, where they explain the wait. */
export function waitingLine(s: RunState, total: number): string | null {
	if (s.checks.length === 0) {
		const browser = s.phases.browser?.state;
		if (browser === 'installing') return 'Setting up the browser';
		if (browser === 'starting') return 'Starting the browser';
		return s.sites.started_at === null ? 'Getting ready' : 'Starting';
	}
	if (s.sites.restored + s.checks.length < total) return s.sites.live_completed === 0 ? 'Starting' : null;
	const out = s.checks
		.filter((c) => c.state !== 'done')
		.sort((a, b) => a.since_at - b.since_at)
		.map((c) => c.site_name);
	if (out.length === 0) return 'Finishing';
	return `Waiting for ${out.length > 2 ? `${out.slice(0, 2).join(', ')} and ${out.length - 2} more` : out.join(' and ')}`;
}

/** Answers a second over the whole of this run, up to `now`. */
export function averageSpeed(s: RunState, now: number): number {
	const over = (s.sites.finished_at ?? now) - (s.sites.started_at ?? 0);
	return over > 0 ? (1000 * s.sites.live_completed) / over : 0;
}

// ------------------------------------------------------------- the results

export type Result = 'found' | 'silent' | 'absent';

/** The sites with one result. `silent`: no usable answer, so an account could exist. */
export function resultRows(findings: readonly Finding[], result: Result): Finding[] {
	return findings.filter((f) => (result === 'found' || result === 'absent' ? f.kind === result : f.kind !== 'found' && f.kind !== 'absent'));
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
	return resultRows(findings, 'silent')
		.filter((f) => f.kind !== 'rejected')
		.map((f) => f.site_name);
}

/** "github.com/avery": an address without what every address has. */
export function shortUrl(url: string): string {
	return url.replace(/^https?:\/\/(www\.)?/i, '').replace(/\/$/, '');
}
