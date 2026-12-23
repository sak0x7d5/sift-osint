// Hostile strings reach the page only as text. Scanned pages, model output,
// site names and usernames are hostile by nature, so this renders the Findings
// table, the three Library sections (Sites, Extractions, Profile), the username
// list and the profile view in jsdom with markup, a script tag, Rich-style
// brackets, a javascript: URL, right-to-left override characters and a
// 50,000-character value, and asserts they appear as text, create no elements,
// and give no element a javascript: URL.

import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import FindingsTable from './FindingsTable.svelte';
import ProfileView from './ProfileView.svelte';
import { HOSTILE, HOSTILE_LIST } from '../api/hostile';
import type { Finding } from '../run/reducer';
import type { CaseSummary, ProfileSynthesis, SiteExtraction } from '../api/types';
import SitesSection from './library/SitesSection.svelte';
import ExtractionsSection from './library/ExtractionsSection.svelte';
import ProfileSection from './library/ProfileSection.svelte';
import UsernameTable from './library/UsernameTable.svelte';
import CasePreview from './library/CasePreview.svelte';
import type { KnownRecord } from '../library';
import Tag from './ui/Tag.svelte';
import StatusChip from './ui/StatusChip.svelte';
import KvLine from './ui/KvLine.svelte';
import Identicon from './ui/Identicon.svelte';
import EmptyState from './ui/EmptyState.svelte';
import Callout from './ui/Callout.svelte';
import TooltipAnchor from './ui/fixtures/TooltipAnchor.svelte';

const URL_ATTRS = ['href', 'src', 'action', 'formaction', 'xlink:href', 'srcdoc', 'data', 'poster'];
let mounted: Record<string, unknown> | null = null;
let target: HTMLElement;

function render<P extends Record<string, any>>(component: Component<P>, props: P) {
	target = document.createElement('div');
	document.body.appendChild(target);
	mounted = mount(component, { target, props }) as Record<string, unknown>;
	flushSync();
	return target;
}

afterEach(() => {
	if (mounted) unmount(mounted);
	mounted = null;
	target?.remove();
});

const noop = () => undefined;

function assertInert(root: HTMLElement) {
	// No element a hostile string could have created.
	expect(root.querySelectorAll('img, script, iframe, object, embed, style, link, b').length).toBe(0);
	// The only SVG is the app's own icons and sparklines (drawn from path data
	// in the bundle, never from data), and they hold nothing but shapes.
	for (const svg of Array.from(root.querySelectorAll('svg'))) {
		expect(svg.matches('svg.icon, svg.spark'), 'an svg that is not an app icon').toBe(true);
		for (const child of Array.from(svg.children)) expect(['path', 'polyline']).toContain(child.tagName.toLowerCase());
	}
	for (const el of Array.from(root.querySelectorAll('*'))) {
		for (const attr of Array.from(el.attributes)) {
			// No inline handlers. No style attribute except the virtual table's spacer
			// rows, whose height is written through the CSSOM (element.style): the DOM
			// reflects that as an attribute, but the CSP permits it because it was not
			// parsed from markup.
			expect(attr.name.startsWith('on'), `${el.tagName} has ${attr.name}`).toBe(false);
			if (attr.name === 'style') expect(el.matches('tr.spacer'), `${el.tagName} has a style attribute`).toBe(true);
			if (URL_ATTRS.includes(attr.name)) {
				expect(attr.value.trim().toLowerCase().startsWith('javascript:'), `${el.tagName}[${attr.name}]`).toBe(false);
			}
		}
	}
	expect(root.querySelectorAll('a[href^="javascript:" i]').length).toBe(0);
}

const finding = (id: string, kind: Finding['kind'], site: string, extra: Partial<Finding> = {}): Finding => ({
	id,
	kind,
	site_name: site,
	url: null,
	elapsed_ms: 120,
	confidence: null,
	context: null,
	transport: 'browser',
	no_browser: false,
	restored: false,
	...extra
});

describe('hostile strings in the Findings table', () => {
	const rows: Finding[] = [
		finding('1', 'found', HOSTILE.imgOnerror, { url: HOSTILE.javascriptUrl }),
		finding('2', 'inconclusive', HOSTILE.rtlOverride, { context: HOSTILE.script }),
		finding('3', 'blocked', 'Behance', { context: HOSTILE.bracketMarkup }),
		finding('4', 'inconclusive', 'Flickr', { context: HOSTILE.long }),
		finding('5', 'found', HOSTILE.script, { url: `https://example.com/${HOSTILE.imgOnerror}` })
	];

	it('renders every hostile value as text and creates no elements', () => {
		const root = render(FindingsTable, { rows, follow: false });
		const text = root.textContent ?? '';
		for (const value of HOSTILE_LIST) expect(text).toContain(value);
		assertInert(root);
	});

	it('keeps the 50,000-character value whole in the DOM (clipped only visually)', () => {
		const root = render(FindingsTable, { rows, follow: false });
		const cell = Array.from(root.querySelectorAll('td')).find((td) => (td.textContent ?? '').includes(HOSTILE.long));
		expect(cell).toBeDefined();
	});

	it('shows the javascript: URL as text, with an Open button and no link', () => {
		const root = render(FindingsTable, { rows, follow: false });
		const buttons = Array.from(root.querySelectorAll('button')).filter((b) =>
			(b.getAttribute('aria-label') ?? '').includes(HOSTILE.javascriptUrl)
		);
		expect(buttons.length).toBe(1);
		expect(root.querySelectorAll('a').length).toBe(0);
	});

	it('takes the Open buttons out of the Tab order: the row is the Tab stop', () => {
		const root = render(FindingsTable, { rows, follow: false });
		const buttons = Array.from(root.querySelectorAll<HTMLButtonElement>('tbody button'));
		expect(buttons.length).toBeGreaterThan(0);
		for (const button of buttons) expect(button.tabIndex).toBe(-1);
	});

	it('renders only the rows in view (virtual table)', () => {
		const many = Array.from({ length: 2000 }, (_, i) => finding(String(i), 'absent', `site ${i}`));
		const root = render(FindingsTable, { rows: many, follow: false });
		const dataRows = root.querySelectorAll('tbody tr.data');
		expect(dataRows.length).toBeGreaterThan(0);
		expect(dataRows.length).toBeLessThan(100);
		expect(root.querySelector('table')?.getAttribute('aria-rowcount')).toBe('2001');
		// Spacers are sized through the CSSOM (element.style), not markup.
		const spacer = root.querySelector<HTMLElement>('tr.spacer:last-of-type');
		expect(spacer?.style.height).toMatch(/px$/);
	});
});

describe('hostile strings in profile value cells', () => {
	const profile: ProfileSynthesis = {
		schema_version: 8,
		username: HOSTILE.imgOnerror,
		input_hash: 'x',
		mode: 'aggregate',
		resolution_status: 'unresolved',
		completeness: 'complete',
		strong_profile: { full_name: HOSTILE.imgOnerror, bio: HOSTILE.long, alias: HOSTILE.rtlOverride },
		unsure_profile: {
			website: [HOSTILE.javascriptUrl, 'https://example.com/a'],
			employer: [HOSTILE.script, HOSTILE.bracketMarkup]
		},
		provenance: [{ field: 'full_name', value: HOSTILE.imgOnerror, source_site_ids: [1], origins: ['extraction'] }],
		source_decisions: [
			{ site_id: 1, site_name: HOSTILE.script, site_url: HOSTILE.javascriptUrl, disposition: 'merged', identity_status: null }
		],
		anchors: [],
		warnings: [HOSTILE.imgOnerror]
	};

	it('renders values as text, never markup, never an auto-link', () => {
		const root = render(ProfileView, { profile, allSources: true });
		const cells = Array.from(root.querySelectorAll('[data-testid="profile-value"]'));
		const text = cells.map((c) => c.textContent ?? '').join('\n');
		for (const value of HOSTILE_LIST) expect(text).toContain(value);
		// javascript: is not an http(s) address, so it gets no Open button at all.
		const jsCell = cells.find((c) => (c.textContent ?? '').includes(HOSTILE.javascriptUrl));
		expect(jsCell?.querySelector('button')).toBeNull();
		// A real https value gets an explicit Open button, with the address shown.
		const httpsCell = cells.find((c) => (c.textContent ?? '').includes('https://example.com/a'));
		expect(httpsCell?.querySelector('button')).not.toBeNull();
		assertInert(root);
	});

	it('keeps the Open button in the Tab order (not inside a virtual Table)', () => {
		const root = render(ProfileView, { profile });
		const button = root.querySelector<HTMLButtonElement>('[data-testid="profile-value"] button');
		expect(button).not.toBeNull();
		expect(button?.hasAttribute('tabindex')).toBe(false);
		expect(button?.tabIndex).toBe(0);
	});

	it('keeps CONFIDENT and UNSURE as separate headed sections; UNSURE cards are dashed and marked', () => {
		const root = render(ProfileView, { profile });
		const headings = Array.from(root.querySelectorAll('.main h2')).map((h) => h.textContent?.trim());
		expect(headings).toEqual(['CONFIDENT', 'UNSURE']);
		const unsure = Array.from(root.querySelectorAll('article.fact.unsure'));
		expect(unsure).toHaveLength(2);
		for (const card of unsure) expect(card.querySelector('.conf.unsure')?.textContent).toBe('Unsure');
		// Never the inconclusive status glyph on a fact.
		expect(root.querySelector('article.fact [data-status="inconclusive"]')).toBeNull();
	});

	it('a source chip opens the site list with full addresses; Open only for http(s)', () => {
		const root = render(ProfileView, { profile });
		const chip = root.querySelector<HTMLButtonElement>('button.src');
		expect(chip?.textContent).toContain(`1 site: ${HOSTILE.script}`);
		chip?.click();
		flushSync();
		expect(chip?.getAttribute('aria-expanded')).toBe('true');
		const list = root.querySelector('ul.list');
		expect(list?.textContent).toContain(HOSTILE.javascriptUrl);
		// javascript: is shown as text and gets no Open button.
		expect(list?.querySelector('button')).toBeNull();
		assertInert(root);
	});
});

// ------------------------------------------------------------- Library

const hostileProfile: ProfileSynthesis = {
	schema_version: 8,
	username: HOSTILE.script,
	input_hash: 'x',
	mode: 'anchored',
	resolution_status: 'resolved',
	completeness: 'partial',
	strong_profile: { [HOSTILE.bracketMarkup]: [HOSTILE.imgOnerror, HOSTILE.long] },
	unsure_profile: { [HOSTILE.script]: HOSTILE.rtlOverride, website: [HOSTILE.javascriptUrl] },
	provenance: [{ field: HOSTILE.bracketMarkup, value: HOSTILE.imgOnerror, source_site_ids: [1, 99], origins: ['extraction'] }],
	source_decisions: [
		{ site_id: 1, site_name: HOSTILE.imgOnerror, site_url: HOSTILE.javascriptUrl, disposition: 'included', identity_status: 'strong_match' },
		{ site_id: 2, site_name: HOSTILE.rtlOverride, site_url: null, disposition: 'excluded', identity_status: 'reject' }
	],
	anchors: [{ field: HOSTILE.script, value: HOSTILE.imgOnerror, trust: 'context', source: HOSTILE.bracketMarkup }],
	warnings: [HOSTILE.script, HOSTILE.long]
};

const hostileRecord: KnownRecord = {
	username: HOSTILE.imgOnerror,
	known: true,
	last_scanned_at: HOSTILE.script,
	sites_checked: 3,
	accounts_found: 2,
	accounts: [
		{ site_name: HOSTILE.imgOnerror, url: HOSTILE.javascriptUrl, confidence: HOSTILE.bracketMarkup, transport: 'http', scanned_at: null },
		{ site_name: HOSTILE.rtlOverride, url: `https://example.com/${HOSTILE.script}`, confidence: 'Confirmed', transport: 'browser', scanned_at: null }
	],
	unresolved: [
		{ site_name: HOSTILE.script, url: HOSTILE.javascriptUrl, status: 'WAF', reason: 'blocked by bot protection', transport: 'http', context: HOSTILE.long },
		{ site_name: HOSTILE.long, url: '', status: 'Illegal', reason: 'username format rejected', transport: null, context: HOSTILE.bracketMarkup }
	],
	extraction_models: [{ model: HOSTILE.bracketMarkup, count: 1 }],
	pending_analysis: 0,
	usable_evidence: 0,
	profile_updated_at: HOSTILE.rtlOverride,
	profile: hostileProfile,
	profile_unreadable: false
};

const hostileExtractions: SiteExtraction[] = [
	{
		site_id: 1,
		site_name: HOSTILE.imgOnerror,
		site_url: HOSTILE.javascriptUrl,
		scanned_at: HOSTILE.script,
		facts: { [HOSTILE.script]: [HOSTILE.imgOnerror, HOSTILE.long], [HOSTILE.bracketMarkup]: [HOSTILE.javascriptUrl, HOSTILE.rtlOverride] },
		fact_count: 4,
		contract: 'unknown',
		model: HOSTILE.bracketMarkup,
		reasoning: `${HOSTILE.script}; skip ${HOSTILE.imgOnerror}; ${HOSTILE.long}`
	},
	{ site_id: 2, site_name: HOSTILE.rtlOverride, site_url: null, scanned_at: null, facts: null, fact_count: 0, contract: 'unknown', model: null, reasoning: null }
];

describe('hostile strings in the Library', () => {
	it('Accounts: site names, links, tags and details are text', () => {
		const root = render(SitesSection, {
			record: hostileRecord,
			extractions: hostileExtractions,
			shown: new Set(['found', 'inconclusive', 'blocked', 'rejected'] as const)
		});
		const text = root.textContent ?? '';
		for (const value of [HOSTILE.imgOnerror, HOSTILE.rtlOverride, HOSTILE.script, HOSTILE.bracketMarkup]) {
			expect(text).toContain(value);
		}
		// The address is a button (never an href) whose label carries the full URL.
		const addr = Array.from(root.querySelectorAll<HTMLButtonElement>('button.addr'));
		expect(addr.map((b) => b.getAttribute('aria-label'))).toContain(`Open ${HOSTILE.javascriptUrl} in your browser`);
		expect(addr.every((b) => b.tabIndex === -1)).toBe(true);
		expect(root.querySelectorAll('a').length).toBe(0);
		assertInert(root);
	});

	it('Accounts: found only is the default, absent is never a filter, an empty kind says why', () => {
		const root = render(SitesSection, { record: hostileRecord, extractions: hostileExtractions });
		expect(root.querySelectorAll('tbody tr.data')).toHaveLength(2);
		const filters = Array.from(root.querySelectorAll<HTMLButtonElement>('[role="group"] button'));
		expect(filters.map((b) => b.textContent?.replace(/\s+/g, ' ').trim())).toEqual([
			'found 2',
			'inconclusive 0',
			'blocked 1',
			'rejected 1'
		]);
		expect(filters.map((b) => b.getAttribute('aria-pressed'))).toEqual(['true', 'false', 'false', 'false']);
		expect(filters[1]?.getAttribute('aria-disabled')).toBe('true');
		expect(root.textContent).not.toContain('blocked by bot protection');
		assertInert(root);
	});

	it('Accounts: the drawer shows the full address, facts as text, and Check again disabled', () => {
		const root = render(SitesSection, { record: hostileRecord, extractions: hostileExtractions });
		root.querySelector<HTMLButtonElement>('tbody tr.data button[aria-label^="Details for"]')?.click();
		flushSync();
		expect(root.querySelector('[data-testid="drawer-url"]')?.textContent).toBe(HOSTILE.javascriptUrl);
		const facts = Array.from(root.querySelectorAll('[data-testid="drawer-fact"]')).map((d) => d.textContent?.trim());
		expect(facts).toContain(HOSTILE.imgOnerror);
		expect(facts).toContain(HOSTILE.long);
		const again = Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Check this site again'));
		expect(again?.getAttribute('aria-disabled')).toBe('true');
		assertInert(root);
	});

	it('Evidence: site names, fact keys and values, model and reasoning are text; first site selected', () => {
		const root = render(ExtractionsSection, {
			record: hostileRecord,
			extractions: hostileExtractions,
			configuredModel: HOSTILE.rtlOverride
		});
		const text = root.textContent ?? '';
		for (const value of HOSTILE_LIST) expect(text).toContain(value);
		expect(root.querySelector('[role="option"][aria-selected="true"]')?.textContent).toContain(HOSTILE.imgOnerror);
		expect(root.querySelector('[data-testid="extraction-title"]')?.textContent).toBe(HOSTILE.imgOnerror);
		const clauses = Array.from(root.querySelectorAll('[data-testid="reasoning-clause"]')).map((c) => c.textContent);
		expect(clauses).toEqual([HOSTILE.script, `skip ${HOSTILE.imgOnerror}`, HOSTILE.long]);
		expect(text).toContain('These facts were read by another model');
		expect(text).toContain("Can't tell yet");
		expect(root.querySelectorAll('a').length).toBe(0);
		assertInert(root);
	});

	it('Evidence: an http(s) fact gets an Open button in the Tab order; javascript: gets none', () => {
		const withUrl: SiteExtraction[] = [
			{
				...hostileExtractions[0]!,
				facts: { website: ['https://example.com/p?q=1#top', HOSTILE.javascriptUrl], bio: ['plain text'] },
				fact_count: 3
			}
		];
		const root = render(ExtractionsSection, { record: hostileRecord, extractions: withUrl, configuredModel: undefined });
		const cells = Array.from(root.querySelectorAll('[data-testid="fact-value"]'));
		const https = cells.find((c) => (c.textContent ?? '').includes('https://example.com/p?q=1#top'));
		const button = https?.querySelector<HTMLButtonElement>('button');
		expect(button).not.toBeNull();
		expect(button?.tabIndex).toBe(0);
		expect(https?.querySelector('.url')?.textContent).toBe('https://example.com/p?q=1#top');
		const js = cells.find((c) => (c.textContent ?? '').includes(HOSTILE.javascriptUrl));
		expect(js?.querySelector('button')).toBeNull();
		const plain = cells.find((c) => (c.textContent ?? '').includes('plain text'));
		expect(plain?.querySelector('button')).toBeNull();
		expect(root.querySelectorAll('a').length).toBe(0);
		assertInert(root);
	});

	it('Evidence: loading and error states', () => {
		let root = render(ExtractionsSection, { record: hostileRecord, extractions: null });
		expect(root.querySelector('[role="status"]')?.textContent).toContain('Loading the evidence');
		if (mounted) unmount(mounted);
		mounted = null;
		target.remove();
		root = render(ExtractionsSection, {
			record: hostileRecord,
			extractions: null,
			error: { code: 'internal', message: HOSTILE.script, detail: HOSTILE.imgOnerror }
		});
		expect(root.textContent).toContain('The evidence could not be read');
		expect(root.textContent).toContain(HOSTILE.script);
		assertInert(root);
	});

	it('Profile: anchors, values, sources, matching and warnings are text', () => {
		for (const allSources of [false, true]) {
			const root = render(ProfileSection, {
				record: hostileRecord,
				countsKnown: false,
				aiConfigured: false,
				extractions: hostileExtractions,
				allSources,
				notesOpen: true
			});
			const text = root.textContent ?? '';
			for (const value of HOSTILE_LIST) expect(text).toContain(value);
			const headings = Array.from(root.querySelectorAll('.main h2')).map((h) => h.textContent?.trim());
			expect(headings).toEqual(['ANCHORS', 'CONFIDENT', 'UNSURE', 'MATCHING']);
			// The unknown source id reads `site 99`.
			expect(text).toContain('site 99');
			const jsCell = Array.from(root.querySelectorAll('[data-testid="profile-value"]')).find((c) =>
				(c.textContent ?? '').includes(HOSTILE.javascriptUrl)
			);
			expect(jsCell?.querySelector('button')).toBeNull();
			// Rebuild and Anchors are real controls, disabled with a reason.
			const rebuild = Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Rebuild'));
			expect(rebuild?.getAttribute('aria-disabled')).toBe('true');
			expect(rebuild?.getAttribute('aria-describedby')).toBeTruthy();
			expect(root.querySelectorAll('a').length).toBe(0);
			assertInert(root);
			if (mounted) unmount(mounted);
			mounted = null;
			target.remove();
		}
	});

	it('the case table shows usernames as text', () => {
		const rows: CaseSummary[] = HOSTILE_LIST.map((username, i) => ({
			username,
			last_scanned_at: i === 0 ? null : HOSTILE.script,
			sites_checked: 10,
			counts: { found: i, absent: 0, inconclusive: 0, blocked: 0, rejected: 0 },
			fetched_without_browser: i % 2,
			profile: (['built', 'none', 'unreadable'] as const)[i % 3]!,
			profile_updated_at: null,
			confident_facts: 0,
			pending_analysis: null,
			person: null
		}));
		const root = render(UsernameTable, { rows, onOpen: () => undefined });
		const shown = Array.from(root.querySelectorAll('[data-testid="username"]')).map((b) => b.textContent);
		expect(shown).toEqual([...HOSTILE_LIST]);
		assertInert(root);
	});

	it('the preview shows facts and sites as text', () => {
		const summary: CaseSummary = {
			username: HOSTILE.imgOnerror,
			last_scanned_at: null,
			sites_checked: 3,
			counts: { found: 2, absent: 0, inconclusive: 0, blocked: 0, rejected: 0 },
			fetched_without_browser: 0,
			profile: 'built',
			profile_updated_at: null,
			confident_facts: 2,
			pending_analysis: null,
			person: null
		};
		const root = render(CasePreview, { summary, record: hostileRecord, onOpen: noop, onPerson: noop, onLink: noop, onDelete: noop });
		const text = root.textContent ?? '';
		expect(text).toContain(HOSTILE.imgOnerror);
		expect(text).toContain(HOSTILE.rtlOverride);
		expect(Array.from(root.querySelectorAll('[data-testid="preview-fact"]')).map((d) => d.textContent)).toEqual([
			HOSTILE.imgOnerror,
			HOSTILE.long
		]);
		assertInert(root);
	});
});

describe('hostile strings in the shared components', () => {
	it('Tag shows each value as text', () => {
		for (const value of HOSTILE_LIST) {
			const root = render(Tag, { text: value, variant: 'caution' });
			expect(root.textContent).toBe(value);
			assertInert(root);
			unmount(mounted!);
			mounted = null;
			root.remove();
		}
	});

	it('StatusChip draws an app icon and a word, nothing else', () => {
		const root = render(StatusChip, { kind: 'blocked', count: 4 });
		expect(root.textContent?.replace(/\s+/g, ' ').trim()).toBe('4 blocked');
		expect(root.querySelectorAll('svg.icon')).toHaveLength(1);
		assertInert(root);
	});

	it('KvLine renders keys and values as text', () => {
		const root = render(KvLine, {
			items: [
				{ key: HOSTILE.bracketMarkup, value: HOSTILE.imgOnerror, quiet: HOSTILE.script },
				{ key: 'SITES', value: HOSTILE.long },
				{ key: 'NAME', value: HOSTILE.rtlOverride },
				{ key: 'URL', value: HOSTILE.javascriptUrl }
			]
		});
		const text = root.textContent ?? '';
		for (const value of HOSTILE_LIST) expect(text).toContain(value);
		assertInert(root);
	});

	it('Tooltip text is text, and the tip is described by id, not by title', () => {
		const root = render(TooltipAnchor, { text: HOSTILE.imgOnerror, label: HOSTILE.script });
		const tip = root.querySelector('[role="tooltip"]');
		expect(tip?.textContent?.trim()).toBe(HOSTILE.imgOnerror);
		const button = root.querySelector('button');
		expect(button?.getAttribute('aria-describedby')).toBe(tip?.id);
		expect(root.querySelector('[title]')).toBeNull();
		assertInert(root);
	});

	it('Identicon never writes the username into the page', () => {
		const root = render(Identicon, { username: HOSTILE.imgOnerror, size: 'lg' });
		expect(root.textContent).toBe('');
		expect(root.querySelectorAll('.cell')).toHaveLength(25);
		expect(root.innerHTML).not.toContain('onerror');
		assertInert(root);
	});

	it('EmptyState and Callout show their lines as text', () => {
		let root = render(EmptyState, { text: HOSTILE.script, note: HOSTILE.long });
		expect(root.textContent).toContain(HOSTILE.script);
		expect(root.textContent).toContain(HOSTILE.long);
		assertInert(root);
		unmount(mounted!);
		mounted = null;
		root.remove();
		root = render(Callout, { tone: 'danger', title: HOSTILE.imgOnerror, text: HOSTILE.rtlOverride });
		expect(root.textContent).toContain(HOSTILE.imgOnerror);
		expect(root.textContent).toContain(HOSTILE.rtlOverride);
		assertInert(root);
	});
});
