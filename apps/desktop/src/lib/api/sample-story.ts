// One sample profile told in full, for the mock: accounts that are theirs,
// that may be and that are not, and how each page says each fact. Every kind
// of level the engine gives is in it. All of it is made up.

import type { ProfileSynthesis, Words } from './types';

type Said = { site: string; words: Words | null };
type StoryFact = { field: string; value: string; said: Said[] };
export type Story = {
	anchors: ProfileSynthesis['anchors'];
	accounts: Record<'theirs' | 'unsure' | 'not_them', readonly string[]>;
	facts: readonly StoryFact[];
};

const quote = (place: Words['place'], label: string | null, line: string): Words => {
	// The fact's own words stand between the bars.
	const [before = '', said = '', after = ''] = line.split('|');
	return { place, label, before, said, after };
};
const about = (site: string, label: string, line: string): Said => ({ site, words: quote('about', label, line) });
const text = (site: string, line: string): Said => ({ site, words: quote('text', null, line) });
const reworded = (site: string): Said => ({ site, words: quote('reworded', null, '') });
const unread = (site: string): Said => ({ site, words: null });

export const NIGHT_OWL: Story = {
	anchors: [{ field: 'email', value: 'm.quill@example.org', trust: 'strong', source: 'user_interface' }],
	accounts: {
		theirs: ['carrd.co', 'dev.to', 'Patreon', 'Threads', 'VIEWBUG', 'WordPress.org (Profiles)'],
		unsure: ['Filmweb', 'JSFiddle'],
		not_them: ['Digitalspy', 'Mistrzowie']
	},
	facts: [
		{
			field: 'avatar_hash',
			value: 'a91f03c2',
			said: [unread('dev.to'), unread('Patreon')]
		},
		{
			field: 'bio',
			value: 'Night shifts, bird photos, small tools.',
			said: [about('Threads', 'Description', '|Night shifts, bird photos, small tools.| 214 followers.')]
		},
		{ field: 'birthday', value: '12 March 1979', said: [unread('Digitalspy')] },
		{
			field: 'email',
			value: 'm.quill@example.org',
			said: [about('carrd.co', 'Description', 'Prints, tools and a slow inbox. Write to |m.quill@example.org|')]
		},
		{
			field: 'employer',
			value: 'Lanternworks',
			said: [text('dev.to', 'Thanks to everyone at |Lanternworks| for testing the first version of this.')]
		},
		{
			field: 'full_name',
			value: 'Mara Quill',
			said: [
				about('dev.to', 'Title', '|Mara Quill| (night_owl) - DEV Community'),
				about('Patreon', 'Open Graph title', '|Mara Quill| is creating field notes from the night shift'),
				about('WordPress.org (Profiles)', 'name', '|Mara Quill|')
			]
		},
		{ field: 'full_name', value: 'Mara Quigley', said: [about('JSFiddle', 'Title', '|Mara Quigley| - JSFiddle')] },
		{
			field: 'interests',
			value: 'Bird photography',
			said: [
				about('VIEWBUG', 'Description', '|Bird photography| after dark, mostly owls and nightjars.'),
				text('Patreon', 'This month: |bird photography| without a flash, and what went wrong.')
			]
		},
		{
			field: 'interests',
			value: 'Chess',
			said: [text('WordPress.org (Profiles)', 'Contributed to: |Chess| Board Block, Night Mode Toggle')]
		},
		{ field: 'languages', value: 'Portuguese', said: [reworded('carrd.co')] },
		{ field: 'location', value: 'Kraków, Poland', said: [unread('Mistrzowie')] },
		{ field: 'location', value: 'Lisbon', said: [text('Filmweb', 'night_owl, |Lisbon|, 312 ratings')] },
		{
			field: 'location',
			value: 'Porto, Portugal',
			said: [
				text('dev.to', 'Location\n|Porto, Portugal|\nJoined 4 Feb 2021'),
				about('WordPress.org (Profiles)', 'Description', 'Plugin author from |Porto, Portugal|.')
			]
		},
		{
			field: 'occupation',
			value: 'Night-shift nurse',
			said: [about('Patreon', 'Description', '|Night-shift nurse| writing down what the city does at 4 am.')]
		}
	]
};

const DECISION = {
	theirs: { disposition: 'included', identity_status: 'strong_match' },
	unsure: { disposition: 'included', identity_status: 'unsure' },
	not_them: { disposition: 'excluded', identity_status: 'reject' }
} as const;

/** The facts a page gave, as its extraction lists them; undefined for a site
 * the story does not mention. */
export function storyPage(story: Story, site: string): Record<string, string[]> | undefined {
	if (!Object.values(story.accounts).some((sites) => sites.includes(site))) return undefined;
	const facts = new Map<string, string[]>();
	for (const { field, value, said } of story.facts) {
		if (said.some((source) => source.site === site)) facts.set(field, [...(facts.get(field) ?? []), value]);
	}
	return Object.fromEntries(facts);
}

/** The profile an anchored build makes of the story. */
export function storyProfile(
	story: Story,
	username: string,
	accounts: readonly { site_id: number; site_name: string; url: string }[]
): ProfileSynthesis {
	const kept = story.facts.flatMap((fact) => {
		const sites = fact.said.map(({ site }) => site).filter((site) => !story.accounts.not_them.includes(site));
		return sites.length > 0 ? [{ ...fact, sites }] : [];
	});
	const section = (strong: boolean) => {
		const into = new Map<string, string[]>();
		for (const { field, value, sites } of kept) {
			if (sites.some((site) => story.accounts.theirs.includes(site)) === strong) into.set(field, [...(into.get(field) ?? []), value]);
		}
		return Object.fromEntries(into);
	};
	const idOf = new Map(accounts.map((account) => [account.site_name, account.site_id]));
	return {
		schema_version: 8,
		username,
		input_hash: `sample-${username}`,
		mode: 'anchored',
		resolution_status: 'resolved',
		completeness: 'complete',
		strong_profile: section(true),
		unsure_profile: section(false),
		provenance: kept.map(({ field, value, sites }) => ({
			field,
			value,
			source_site_ids: sites.flatMap((site) => idOf.get(site) ?? []),
			origins: ['extraction']
		})),
		source_decisions: accounts.flatMap(({ site_id, site_name, url }) => {
			const state = (['theirs', 'unsure', 'not_them'] as const).find((id) => story.accounts[id].includes(site_name));
			return state ? [{ site_id, site_name, site_url: url, ...DECISION[state] }] : [];
		}),
		anchors: story.anchors,
		warnings: []
	};
}
