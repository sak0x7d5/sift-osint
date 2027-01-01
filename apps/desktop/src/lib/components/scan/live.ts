// What the Scan screen shows while a scan runs and once it is over: a row for
// each kind of site, the sentence above them, and the result lists. Pure: no DOM, no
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

// ------------------------------------------------------- a row for each kind

export type SquareKind = StatusKind | 'unchecked' | 'running' | 'waiting';

export type Square = {
	kind: SquareKind;
	/** Null: a site the engine has not started on. */
	name: string | null;
	/** Set once the site has answered. */
	url: string | null;
	/** Why it is asked a second time, while it waits for that. */
	again: Check['again'];
};

export type KindRow = {
	name: string;
	/** One per site of this kind: those that were started, in that order, then
	 * the rest. So each row fills from the left. */
	squares: Square[];
	/** In the order they were found. */
	accounts: Finding[];
	/** Sites that gave no usable answer. */
	silent: number;
	/** Sites without any answer yet: for good, once the run was stopped. */
	open: number;
	/** The site this row has been waiting for the longest. */
	asking: Check | null;
};

export const OTHER = 'Other';

/** The heading for a site's category. */
export function kindName(category: string | null | undefined): string {
	const name = category?.trim() ?? '';
	if (name === '' || /^misc$/i.test(name)) return OTHER;
	return /nsfw/i.test(name) ? 'NSFW' : name.charAt(0).toUpperCase() + name.slice(1);
}

const answered = (kind: StatusKind) => kind === 'found' || kind === 'absent';

/** The run by kind of site, largest kind first and "Other" last. The order
 * comes from the site list, so a row never moves while the scan runs. */
export function kindRows(s: RunState, total: number, list: readonly SiteInfo[] | null): KindRow[] {
	// A run that covers fewer sites than the list leaves the NSFW ones out.
	const covered = list === null ? [] : total < list.length ? list.filter((site) => !site.nsfw) : list;
	const kindOf = new Map((list ?? []).map((site) => [site.name, kindName(site.category)]));
	const rows = new Map<string, KindRow>();
	const sizes = new Map<string, number>();
	const row = (name: string) => {
		const known = list === null ? 'All sites' : (kindOf.get(name) ?? OTHER);
		let found = rows.get(known);
		if (!found) rows.set(known, (found = { name: known, squares: [], accounts: [], silent: 0, open: 0, asking: null }));
		return found;
	};
	for (const site of covered) sizes.set(row(site.name).name, (sizes.get(kindName(site.category)) ?? 0) + 1);

	const seen = new Set<string>();
	const urls = new Map<string, string | null>();
	for (const f of s.findings) {
		const at = row(f.site_name);
		if (f.kind === 'found') at.accounts.push(f);
		if (!answered(f.kind)) at.silent += 1;
		urls.set(f.site_name, f.url);
		if (f.restored) {
			seen.add(f.site_name);
			at.squares.push({ kind: f.kind, name: f.site_name, url: f.url, again: null });
		}
	}
	const live = s.status === 'running';
	for (const check of s.checks) {
		const at = row(check.site_name);
		const done = check.state === 'done';
		if (!done) at.open += 1;
		seen.add(check.site_name);
		at.squares.push({
			// Once the run has ended nobody is being asked any more.
			kind: check.state === 'done' ? (check.kind ?? 'inconclusive') : live ? check.state : 'unchecked',
			name: check.site_name,
			url: done ? (urls.get(check.site_name) ?? null) : null,
			again: check.again
		});
		if (live && check.state === 'running' && (at.asking === null || check.since_at < at.asking.since_at)) at.asking = check;
	}
	// The sites still to come. Never more squares than the engine has sites.
	let left = Math.max(0, total - seen.size);
	const blank: Square = { kind: 'unchecked', name: null, url: null, again: null };
	const add = (at: KindRow) => {
		at.squares.push(blank);
		at.open += 1;
		left -= 1;
	};
	for (const site of covered) {
		if (left === 0) break;
		if (seen.has(site.name)) continue;
		add(row(site.name));
	}
	while (left > 0) add(row(''));

	const size = (r: KindRow) => (r.name === OTHER ? -1 : (sizes.get(r.name) ?? 0));
	return [...rows.values()].filter((r) => r.squares.length > 0).sort((a, b) => size(b) - size(a) || a.name.localeCompare(b.name));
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
			return 'not checked yet';
	}
}

// ---------------------------------------------------- the sentence above 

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

/** A kind of site without an account, once the run is over: what is not known
 * about it is part of the answer. */
export function noneLine(row: Pick<KindRow, 'silent' | 'open'>): string {
	const gaps = [];
	if (row.silent > 0) gaps.push(`${row.silent} gave no answer`);
	if (row.open > 0) gaps.push(`${row.open} ${row.open === 1 ? 'was' : 'were'} not checked`);
	return gaps.length === 0 ? 'None' : `None, but ${gaps.join(' and ')}`;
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

const byName = (a: { finding: Finding }, b: { finding: Finding }) => a.finding.site_name.localeCompare(b.finding.site_name);

/** The rows of a tab under headings: found and absent by the site's category,
 * no answer by its reason. Largest group first. Categories with a single row
 * share the last heading, each row saying its own, so a scan with many small
 * categories does not become a list of headings. */
export function resultGroups(rows: readonly Finding[], tab: ResultTab, list: readonly SiteInfo[] | null): ResultGroup[] {
	const category = new Map((list ?? []).map((site) => [site.name, site.category]));
	const heading = (f: Finding) => {
		if (tab === 'silent') return silentReason(f);
		return kindName(category.get(f.site_name));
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
