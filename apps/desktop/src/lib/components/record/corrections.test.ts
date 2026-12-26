// Correcting a profile, on the real record and person pages over the mock:
// one key or one click per correction, always with a way back; and the same
// while the profile is still being built.

import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount, type Component } from 'svelte';
import { HOSTILE } from '../../api/hostile';
import type { ScanEvent } from '../../api/types';

const page = { url: new URL('http://localhost/library/golden_user'), params: { username: 'golden_user', name: 'Mara Quill' } };
vi.mock('$app/navigation', () => ({ goto: async () => {} }));
vi.mock('$app/state', () => ({ page }));

let send: (event: object) => void = () => {};
vi.mock('../../api/client', async (original) => {
	const real = await original<typeof import('../../api/client')>();
	return {
		...real,
		dataSource: (command: string) => (command === 'build_profile' ? 'engine' : real.dataSource(command)),
		buildProfile: async (_request: unknown, onEvent: (event: ScanEvent) => void) => {
			let seq = 0;
			send = (event) => onEvent({ seq: ++seq, job_id: 'j', at: seq, ...event } as unknown as ScanEvent);
			return { job_id: 'j' };
		},
		cancelJob: async () => send({ type: 'run_finished', outcome: 'interrupted', exit_code: 130 })
	};
});

const client = await import('../../api/client');
const { resetMockLibrary } = await import('../../api/mock');
const { builds } = await import('../../build.svelte');
const { NO_CORRECTIONS } = await import('../../corrections');
const { Corrector } = await import('../../corrector.svelte');
const { emptyLive, liveStep } = await import('../../live-profile');
const { toasts } = await import('../toasts.svelte');
const { default: Record_ } = await import('../../../routes/library/[username]/+page.svelte');
const { default: Person } = await import('../../../routes/people/[name]/+page.svelte');
const { default: LiveProfile } = await import('./LiveProfile.svelte');

let mounted: Record<string, unknown> | null = null;
let root: HTMLElement;

async function settle() {
	for (let i = 0; i < 12; i++) {
		await tick();
		await Promise.resolve();
	}
	flushSync();
}

async function render<P extends Record<string, any>>(component: Component<P>, props: P) {
	root = document.createElement('div');
	document.body.appendChild(root);
	mounted = mount(component, { target: root, props }) as Record<string, unknown>;
	await settle();
}

const open = async (section: string) => {
	page.url = new URL(`http://localhost/library/golden_user?section=${section}`);
	await render(Record_, {});
};
const press = async (key: string, target: EventTarget = document.body) => {
	target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
	await settle();
};
const buttons = (name: RegExp) =>
	Array.from(root.querySelectorAll('button')).filter((b) => name.test(b.getAttribute('aria-label') ?? b.textContent?.trim() ?? ''));
const click = async (name: RegExp) => {
	const [found] = buttons(name);
	if (!found) throw new Error(`no button ${name} in: ${root.textContent}`);
	found.click();
	await settle();
};
const undo = async () => {
	toasts.act(toasts.items[0]!.id);
	await settle();
};
const values = () => Array.from(root.querySelectorAll('[data-testid="profile-value"]')).map((v) => v.textContent?.trim());
const strong = async () => {
	const { record } = await client.getRecord('golden_user');
	return record.known ? record.profile?.strong_profile : undefined;
};
const corrections = async () => (await client.getRecord('golden_user')).corrections;

afterEach(() => {
	if (mounted) void unmount(mounted);
	mounted = null;
	root?.remove();
	toasts.items = [];
	builds.stop();
	builds.shown = null;
	resetMockLibrary();
});

describe('going through the accounts (Evidence)', () => {
	it('one key decides, the same screen says whose decision it is, and A takes it back', async () => {
		await open('evidence');
		await press('n');
		expect((await corrections()).accounts).toMatchObject([{ site_name: 'ExampleSite Alpha', state: 'not_them' }]);
		expect(root.textContent).toContain('Your decision');
		expect(root.querySelector('[role="option"].out')?.textContent).toContain('ExampleSite Alpha');
		await press('a');
		expect((await corrections()).accounts).toEqual([]);
		expect(root.textContent).not.toContain('Your decision');
	});

	it('typing, a key with Ctrl, and an open dialog are left alone', async () => {
		await open('evidence');
		const field = document.createElement('input');
		root.appendChild(field);
		await press('n', field);
		document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', ctrlKey: true, bubbles: true }));
		await press('Delete');
		await press('n', root.querySelector('[role="dialog"] button')!);
		expect((await corrections()).accounts).toEqual([]);
	});

	it('a removed fact stays in the evidence, struck through, and can be put back', async () => {
		await open('evidence');
		await click(/^Remove Location: Zürich$/);
		expect(root.querySelector('.line.removed')?.textContent).toContain('Zürich');
		expect(await strong()).not.toHaveProperty('location');
		await click(/^Put back$/);
		expect(root.querySelector('.line.removed')).toBeNull();
		expect(await strong()).toHaveProperty('location');
	});

	it('only the latest correction has a toast; Undo takes back that one', async () => {
		await open('evidence');
		await press('u');
		await press('n');
		expect(toasts.items.map((t) => t.text)).toEqual(['ExampleSite Alpha: Not them.']);
		await undo();
		expect((await corrections()).accounts).toMatchObject([{ state: 'unsure' }]);
	});
});

describe('on the profile', () => {
	it('removing a fact takes it away at once, and the list of corrections brings it back', async () => {
		await open('profile');
		const before = values();
		expect(before).toContain('Plays chess');
		await click(/^Wrong.*Plays chess$/);
		expect(values()).toEqual(before.filter((v) => v !== 'Plays chess'));
		await click(/^1 correction by you$/);
		expect(root.querySelector('[data-testid="corrections"] li')?.textContent).toContain('Plays chess');
		await click(/^Put back$/);
		expect(values()).toEqual(before);
		expect(root.querySelector('[data-testid="corrections"]')).toBeNull();
	});

	it('a source marked Not them takes its facts along; the copied links leave it out', async () => {
		await open('profile');
		expect(buttons(/^Copy 4 links$/)).toHaveLength(1);
		Array.from(root.querySelectorAll<HTMLButtonElement>('.srcs li > button')).find((b) => b.textContent?.includes('Alpha'))!.click();
		await settle();
		await click(/^Not them$/);
		expect(values()).toEqual(['Plays chess', 'Ada Example']);
		expect(buttons(/^Copy 3 links$/)).toHaveLength(1);
		expect(root.textContent).toMatch(/Accounts found\s*4/);
	});

	it('in a person, an account belongs to its own username, and a fact goes for all of them', async () => {
		page.url = new URL('http://localhost/people/Mara%20Quill?section=profile');
		await render(Person, {});
		root.querySelector<HTMLButtonElement>('.srcs li > button')!.click();
		await settle();
		await click(/^Not them$/);
		const { accounts } = (await client.getPerson('Mara Quill')).corrections;
		expect(accounts).toHaveLength(1);
		expect((await client.getRecord(accounts[0]!.username!)).corrections.accounts).toHaveLength(1);
		await undo();
		await click(/^Wrong.*Mara Quill$/);
		expect(values()).not.toContain('Mara Quill');
		await undo();
		expect(values()).toContain('Mara Quill');
	});

	const levelOf = async (value: string) => {
		const { level, said } = (await client.getRecord('golden_user')).facts.find((fact) => fact.value === value)!;
		return [level, said];
	};
	const inSection = (name: string) =>
		Array.from(root.querySelectorAll(`section[aria-label="${name}"] [data-testid="profile-value"]`)).map((v) => v.textContent?.trim());

	it('one click makes a weak fact strong; clicking back leaves no decision behind', async () => {
		await open('profile');
		expect(inSection('Weak')).toContain('Plays chess');
		await click(/^Make it strong.*Plays chess$/);
		expect(inSection('Strong')).toContain('Plays chess');
		expect(root.textContent).toContain('You marked it strong');
		expect(await levelOf('Plays chess')).toEqual(['strong', 'strong']);
		await click(/^Make it weak.*Plays chess$/);
		expect(await levelOf('Plays chess')).toEqual(['weak', null]);
		expect(root.querySelector('[data-testid="corrections"]')).toBeNull();
	});

	it('the reason opens the choice with the page’s own words, and Undo restores what was said before', async () => {
		await open('profile');
		await click(/^2 accounts say it: ExampleSite Alpha and ExampleSite Beta$/);
		expect(root.querySelector('[data-testid="quote"]')?.textContent).toMatch(/Title\s*Ada Example/);
		await click(/^Weak$/);
		expect(await levelOf('Ada Example')).toEqual(['weak', 'weak']);
		await click(/^Wrong.*Ada Example$/);
		expect(await levelOf('Ada Example')).toEqual(['hidden', 'wrong']);
		await undo();
		expect(await levelOf('Ada Example')).toEqual(['weak', 'weak']);
	});

	it('Show picks how much is on screen; a wrong fact is there under Everything, to bring back', async () => {
		await open('profile');
		await click(/^Strong only/);
		expect(values()).toEqual(['Ada Example']);
		expect(root.textContent).toContain('Not shown: 3 weak.');
		await click(/^Strong and weak/);
		await click(/^Wrong.*Plays chess$/);
		expect(root.textContent).toContain('Not shown: 1 hidden.');
		await click(/^Show everything$/);
		expect(inSection('Hidden')).toEqual(['Plays chess']);
		await click(/^Bring it back.*Plays chess$/);
		expect(await levelOf('Plays chess')).toEqual(['weak', null]);
	});

	it('Undo after moving to another username still writes to the first', async () => {
		// The page stays mounted from one record to the next; only its scope moves.
		let username = 'golden_user';
		const corrector = new Corrector(() => ({
			usernames: [username],
			corrections: NO_CORRECTIONS,
			profile: null,
			reload: async () => {}
		}));
		await corrector.mark({ site_name: 'ExampleSite Alpha' }, 'not_them');
		await corrector.remove('bio', 'Plays chess');
		await corrector.mark({ site_name: 'ExampleSite Beta' }, 'unsure');
		username = 'user2_nonascii';
		await undo();
		expect((await corrections()).accounts.map((a) => a.site_name)).toEqual(['ExampleSite Alpha']);
		expect((await corrections()).removed).toHaveLength(1);
	});
});

describe('while it is built', () => {
	const read = (site_id: number, site_name: string, facts: Record<string, string[]>) => ({
		type: 'ai_job_finished',
		site_id,
		site_name,
		username: 'golden_user',
		outcome: 'with_facts',
		fact_count: Object.values(facts).flat().length,
		facts,
		elapsed_ms: 5,
		model: 'm'
	});

	async function build() {
		await open('profile');
		await press('b');
		Array.from(root.querySelectorAll<HTMLButtonElement>('[role="dialog"] button'))
			.find((b) => b.textContent?.includes('Rebuild'))!
			.click();
		await settle();
		send({ type: 'run_started', kind: 'profile', username: 'golden_user', anchors: ['location:Zürich'] });
		await settle();
	}

	it('shows each fact as its page is read, can be corrected, and survives leaving the screen', async () => {
		await build();
		const live = () => root.querySelector('[data-testid="live-profile"]');
		expect(live()?.textContent).toContain('Building the profile');
		send({ type: 'ai_job_started', site_id: 90, site_name: 'ExampleSite New', username: 'golden_user' });
		await settle();
		expect(live()?.textContent).toContain('Reading ExampleSite New');
		send(read(90, 'ExampleSite New', { occupation: ['Baker', 'Pilot'] }));
		await settle();
		expect(values()).toContain('Baker');

		await click(/^Remove .*Baker$/);
		expect(values()).not.toContain('Baker');
		expect(values()).toContain('Pilot');

		void unmount(mounted!);
		root.remove();
		await open('profile');
		expect(live()).not.toBeNull();
		expect(values()).toContain('Pilot');
		expect(values()).not.toContain('Baker');
	});

	it('an account the matching left out can be brought back', async () => {
		await build();
		send(read(90, 'ExampleSite New', { occupation: ['Baker'] }));
		send({ type: 'synthesis_started' });
		send({ type: 'synthesis_decision', site_id: 90, site_name: 'ExampleSite New', identity_status: 'reject' });
		await settle();
		expect(values()).not.toContain('Baker');
		root.querySelector<HTMLButtonElement>('.out button')!.click();
		await settle();
		Array.from(root.querySelectorAll<HTMLButtonElement>('.out button')).find((b) => b.textContent?.trim() === 'Theirs')!.click();
		await settle();
		expect(values()).toContain('Baker');
	});

	it('Stop goes back to the stored profile', async () => {
		await build();
		await click(/^Stop/);
		expect(root.querySelector('[data-testid="live-profile"]')).toBeNull();
		expect(values()).toContain('Plays chess');
	});

	it('hostile names and facts are text', async () => {
		const facts = { [HOSTILE.imgOnerror]: [HOSTILE.script, HOSTILE.javascriptUrl], bio: [HOSTILE.rtlOverride] };
		const events = [
			{ type: 'run_started', kind: 'profile', username: 'x', anchors: ['a:b'], person: 'P' },
			read(1, HOSTILE.imgOnerror, facts),
			read(2, HOSTILE.script, { bio: ['x'] }),
			{ type: 'synthesis_decision', site_id: 2, site_name: HOSTILE.script, identity_status: 'reject' },
			{ type: 'ai_job_started', site_id: 3, site_name: HOSTILE.imgOnerror, username: HOSTILE.script }
		] as unknown as ScanEvent[];
		await render(LiveProfile, {
			live: events.reduce(liveStep, emptyLive()),
			title: 'T',
			stored: [],
			username: 'x',
			addresses: new Map([[HOSTILE.imgOnerror, HOSTILE.javascriptUrl]])
		});
		for (const text of [HOSTILE.imgOnerror, HOSTILE.script, HOSTILE.javascriptUrl, HOSTILE.rtlOverride]) expect(root.textContent).toContain(text);
		expect(root.querySelectorAll('img, script, iframe, a').length).toBe(0);
	});
});
