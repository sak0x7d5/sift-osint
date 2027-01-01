// What a scan found, as accounts. The site list also has searches and archives,
// which answer for a name without being anyone's account, and it checks a few
// sites under more than one name. Nothing found is hidden: the first kind is
// under "Other pages", the second is joined into one account. Pure: no DOM.

import type { Finding } from '../../run/reducer';
import type { PageWords } from '../../api/types';

export type Account = {
	/** One per account; the site's name unless several names are joined. */
	id: string;
	label: string;
	/** The names it has in the site list: a mark is saved for each. */
	sites: string[];
	urls: string[];
	/** What its page says of its owner. */
	page: PageWords | null;
	/** The first answer that gave it. */
	first: Finding;
};

/** Pages about the name that are nobody's account, and what each one is. */
export const OTHER_PAGES: ReadonlyMap<string, PageWords> = new Map([
	['Twitter archived tweets', { name: 'Old tweets', about: 'Copies of tweets, saved by the Internet Archive.' }],
	['Twitter archived profile', { name: 'Old profile', about: 'A copy of a Twitter profile, saved by the Internet Archive.' }],
	['Instagram_archives', { name: 'Old profile', about: 'A copy of an Instagram profile, saved by the Internet Archive.' }],
	['Scribd (Document)', { name: 'Search results', about: 'Documents that mention this name.' }],
	['Sepia Search (PeerTube)', { name: 'Search results', about: 'Video channels that mention this name.' }],
	['HudsonRock', { name: 'Stolen data', about: 'Linked to a computer with password-stealing malware.' }],
	['Discord (Invite)', { name: 'Server', about: 'A Discord server with this name as its invite.' }]
]);

/** Names of one site that lead to the same account. */
export const SAME_SITE: ReadonlyMap<string, string> = new Map([
	['YouTube User', 'YouTube'],
	['YouTube Channel', 'YouTube'],
	['YouTube User2', 'YouTube'],
	['Docker Hub (User)', 'Docker Hub'],
	['Docker Hub (Organization)', 'Docker Hub']
]);

export const isOtherPage = (f: Pick<Finding, 'site_name'>): boolean => OTHER_PAGES.has(f.site_name);

/** The site's name without what only the site list needs. */
export function siteLabel(name: string): string {
	return name
		.replace(/ \((User|Document|Invite)\)$/, '')
		.replace(/ Username$/, '')
		.replace(/_/g, ' ');
}

/** One entry per account, in the order they were found. */
export function toAccounts(findings: readonly Finding[]): Account[] {
	const all = new Map<string, Account>();
	for (const first of findings) {
		const name = first.site_name;
		const id = SAME_SITE.get(name) ?? name;
		const page = first.kind === 'found' ? (OTHER_PAGES.get(name) ?? first.page) : null;
		const had = all.get(id);
		if (!had) {
			all.set(id, { id, label: SAME_SITE.get(name) ?? siteLabel(name), sites: [name], urls: first.url ? [first.url] : [], page, first });
			continue;
		}
		had.sites.push(name);
		had.page ??= page;
		if (first.url && !had.urls.includes(first.url)) had.urls.push(first.url);
	}
	return [...all.values()];
}

/** How many accounts were found: what every number on the screen means by it. */
export function accountCount(findings: readonly Finding[]): number {
	return new Set(findings.filter((f) => f.kind === 'found' && !isOtherPage(f)).map((f) => SAME_SITE.get(f.site_name) ?? f.site_name)).size;
}
