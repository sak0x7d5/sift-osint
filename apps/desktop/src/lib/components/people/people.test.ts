// The People screens: the page itself on the mock, one build at a time, and
// hostile names shown as text.

import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount, type Component } from 'svelte';
import { HOSTILE } from '../../api/hostile';
import * as client from '../../api/client';
import { resetMockLibrary } from '../../api/mock';

const goto = vi.fn(async (..._args: unknown[]) => {});
const page = { url: new URL('http://localhost/people/Mara%20Quill'), params: { name: 'Mara Quill' } };
vi.mock('$app/navigation', () => ({ goto: (...args: unknown[]) => goto(...args) }));
vi.mock('$app/state', () => ({ page }));

const { default: People } = await import('../../../routes/people/+page.svelte');
const { default: Person } = await import('../../../routes/people/[name]/+page.svelte');
const { default: AddToPersonDialog } = await import('./AddToPersonDialog.svelte');
const { default: PeopleTable } = await import('./PeopleTable.svelte');
const { default: Suggestions } = await import('./Suggestions.svelte');
const { toasts } = await import('../toasts.svelte.ts');

let mounted: Record<string, unknown> | null = null;
let root: HTMLElement;

async function render<P extends Record<string, any>>(component: Component<P>, props: P) {
	root = document.createElement('div');
	document.body.appendChild(root);
	mounted = mount(component, { target: root, props }) as Record<string, unknown>;
	await settle();
	return root;
}

async function settle() {
	for (let i = 0; i < 10; i++) {
		await tick();
		await Promise.resolve();
	}
	flushSync();
}

const button = (name: string | RegExp) => {
	const found = Array.from(root.querySelectorAll('button')).find((b) => {
		const text = b.getAttribute('aria-label') ?? b.textContent?.trim() ?? '';
		return typeof name === 'string' ? text === name : name.test(text);
	});
	if (!found) throw new Error(`no button ${String(name)} in: ${root.textContent}`);
	return found;
};

const click = async (name: string | RegExp) => {
	button(name).click();
	await settle();
};

const type = (input: HTMLInputElement, value: string) => {
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	flushSync();
};

afterEach(() => {
	if (mounted) void unmount(mounted);
	mounted = null;
	root?.remove();
	goto.mockClear();
	toasts.items = [];
	resetMockLibrary();
});

describe('the People list', () => {
	it('adds a suggested username only on the click, and can take it back', async () => {
		await render(People, {});
		expect(root.textContent).toContain('both show m.quill@example.org');
		expect((await client.getRecord('m4ria')).person).toBeNull();
		await click('Add to Mara Quill');
		expect((await client.getRecord('m4ria')).person).toBe('Mara Quill');
		expect(root.querySelector('[data-testid="suggestion"]')).toBeNull();
		toasts.act(toasts.items[0]!.id);
		await settle();
		expect((await client.getRecord('m4ria')).person).toBeNull();
	});

	it('creates a person from ticked usernames and opens them', async () => {
		await render(People, {});
		await click('New person');
		const [name] = Array.from(root.querySelectorAll<HTMLInputElement>('[role="dialog"] input[type="text"]'));
		const boxes = Array.from(root.querySelectorAll<HTMLInputElement>('[role="dialog"] input[type="checkbox"]'));
		const row = (username: string) => boxes.find((box) => box.closest('label')?.textContent?.includes(username))!;
		expect(row('night_owl').disabled).toBe(true);
		row('lumen').click();
		row('orbitfox').click();
		type(name!, 'mara quill');
		await click('Create person');
		expect(root.querySelector('[role="alert"]')?.textContent).toContain('already a person called Mara Quill');
		type(name!, 'Lumen & fox');
		await click('Create person');
		expect((await client.getPerson('Lumen & fox')).usernames.map((u) => u.username)).toEqual(['lumen', 'orbitfox']);
		expect(goto).toHaveBeenCalledWith(expect.stringMatching(/^\/people\/Lumen/));
	});
});

describe('one person', () => {
	it('shows every username and takes one out, with an undo', async () => {
		await render(Person, {});
		const names = () => Array.from(root.querySelectorAll('[data-testid="linked-username"]')).map((e) => e.textContent);
		expect(root.querySelector('[data-testid="person-name"]')?.textContent).toBe('Mara Quill');
		expect(names()).toEqual(['night_owl', 'kestrel.dev']);
		await click('Take kestrel.dev out of Mara Quill');
		expect(names()).toEqual(['night_owl']);
		expect(root.textContent).toContain('This profile is out of date');
		toasts.act(toasts.items[0]!.id);
		await settle();
		expect(names()).toEqual(['night_owl', 'kestrel.dev']);
		expect(root.textContent).not.toContain('This profile is out of date');
	});

	it('Delete asks first and keeps the usernames', async () => {
		await render(Person, {});
		window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete' }));
		await settle();
		expect(root.querySelector('[role="dialog"]')?.textContent).toContain('their own profiles stay');
		expect(document.activeElement?.textContent).toBe('Keep it');
		await click('Delete');
		await expect(client.getPerson('Mara Quill')).rejects.toMatchObject({ code: 'not_found' });
		expect((await client.getRecord('night_owl')).record.known).toBe(true);
		expect(goto).toHaveBeenCalledWith('/people');
	});
});

describe('hostile names are text', () => {
	const inert = () => {
		expect(root.querySelectorAll('img, script, iframe, a, b').length).toBe(0);
	};

	it('in the list', async () => {
		await render(PeopleTable, {
			rows: [
				{
					name: HOSTILE.imgOnerror,
					usernames: [HOSTILE.rtlOverride],
					sites_checked: 1,
					accounts_found: 1,
					last_scanned_at: null,
					profile: 'none',
					profile_updated_at: null,
					confident_facts: 0
				}
			],
			onOpen: () => undefined
		});
		expect(root.textContent).toContain(HOSTILE.imgOnerror);
		expect(root.textContent).toContain(HOSTILE.rtlOverride);
		inert();
	});

	it('in a suggestion, and in the dialog that asks who someone is', async () => {
		const reasons = [{ username: 'a', site_name: 'b', text: HOSTILE.imgOnerror }];
		await render(Suggestions, {
			suggestions: [{ kind: 'conflict', key: 'k', people: [HOSTILE.imgOnerror, 'Q'], usernames: ['a', HOSTILE.rtlOverride], reasons }],
			busy: null,
			onCreate: () => undefined,
			onAdd: () => undefined,
			onHide: () => undefined
		});
		expect(root.textContent).toContain(HOSTILE.imgOnerror);
		expect(root.textContent).not.toContain('Add to');
		inert();
		void unmount(mounted!);
		root.remove();
		await render(AddToPersonDialog, { username: HOSTILE.imgOnerror, onClose: () => undefined, onChanged: () => undefined });
		expect(root.textContent).toContain(`Who is ${HOSTILE.imgOnerror}?`);
		inert();
	});
});
