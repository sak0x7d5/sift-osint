// Which found pages are accounts. The names must be the site list's own: one
// that changes there would quietly count as an account again.

import { expect, it } from 'vitest';
import type { Finding } from '../../run/reducer';
import type { SiteInfo } from '../../api/types';
import siteList from '../../api/fixtures/list_sites.json';
import { accountCount, isOtherPage, OTHER_PAGES, SAME_SITE, siteLabel, toAccounts } from './accounts';

const found = (site_name: string, url: string | null, page: Finding['page'] = null): Finding => ({
	id: site_name,
	kind: 'found',
	site_name,
	url,
	elapsed_ms: 1,
	confidence: null,
	context: null,
	transport: 'http',
	no_browser: false,
	restored: false,
	page
});

it('every name it treats differently is in the site list', () => {
	const known = new Set((siteList as SiteInfo[]).map((site) => site.name));
	expect([...OTHER_PAGES.keys(), ...SAME_SITE.keys()].filter((name) => !known.has(name))).toEqual([]);
});

it('joins one account that the site list checks under several names', () => {
	const rows = [
		found('Zeta', 'https://z.test/u'),
		found('YouTube User', 'https://y.test/u'),
		found('YouTube Channel', 'https://y.test/u'),
		found('YouTube User2', 'https://y.test/@u', { name: 'Avery', about: null })
	];
	expect(toAccounts(rows).map((a) => [a.label, a.sites.length, a.urls, a.page?.name])).toEqual([
		['Zeta', 1, ['https://z.test/u'], undefined],
		['YouTube', 3, ['https://y.test/u', 'https://y.test/@u'], 'Avery']
	]);
	expect(accountCount(rows)).toBe(2);
});

it('counts neither archives and searches nor sites without the name', () => {
	const rows = [found('HudsonRock', null), found('GitHub (User)', null), { ...found('Zeta', null), kind: 'absent' as const }];
	expect(accountCount(rows)).toBe(1);
	expect(rows.map(isOtherPage)).toEqual([true, false, false]);
	// Names every object has are only names here.
	expect(isOtherPage({ site_name: 'constructor' })).toBe(false);
});

it('names a site as people do', () => {
	expect(['GitHub (User)', 'Chess.com', 'Instagram_archives'].map(siteLabel)).toEqual(['GitHub', 'Chess.com', 'Instagram archives']);
});
