import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRawSnippet, flushSync, mount, unmount, type ComponentProps } from 'svelte';
import Dialog from './Dialog.svelte';
import DeleteDialog from './library/DeleteDialog.svelte';
import { FIXTURES } from '../api/mock';
import type { RecordView } from '../api/types';

const body = createRawSnippet(() => ({ render: () => '<p>Body</p>' }));
const actions = createRawSnippet(() => ({
	render: () => '<span><button class="keep">Keep it</button><button class="danger">Delete</button></span>'
}));

let instance: Record<string, unknown> | null = null;
afterEach(() => {
	if (instance) unmount(instance);
	instance = null;
	document.body.innerHTML = '';
});

function setup(props: Pick<ComponentProps<typeof Dialog>, 'open' | 'onClose'> & Partial<ComponentProps<typeof Dialog>>) {
	const opener = document.createElement('button');
	opener.textContent = 'open';
	document.body.appendChild(opener);
	opener.focus();
	const target = document.createElement('div');
	document.body.appendChild(target);
	instance = mount(Dialog, { target, props: { title: 'Delete x?', children: body, actions, ...props } }) as Record<
		string,
		unknown
	>;
	flushSync();
	return { opener, target };
}

describe('Dialog', () => {
	it('focuses the requested safe button first, traps Tab, and closes on Esc', () => {
		const onClose = vi.fn();
		const { target } = setup({ open: true, onClose, initialFocus: '.keep' });
		const keep = target.querySelector<HTMLButtonElement>('.keep');
		const del = target.querySelector<HTMLButtonElement>('.danger');
		expect(document.activeElement).toBe(keep);
		expect(target.querySelector('[role="dialog"]')?.getAttribute('aria-modal')).toBe('true');

		del?.focus();
		del?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }));
		expect(document.activeElement).toBe(keep); // wrapped from last to first

		keep?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, bubbles: true, cancelable: true }));
		expect(document.activeElement).toBe(del); // wrapped from first to last

		del?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
		expect(onClose).toHaveBeenCalledOnce();
	});

	it('restores focus to the opener when it closes', () => {
		const { opener } = setup({ open: true, onClose: () => undefined });
		expect(document.activeElement).not.toBe(opener);
		if (instance) unmount(instance);
		instance = null;
		flushSync();
		expect(document.activeElement).toBe(opener);
	});
});

describe('DeleteDialog', () => {
	it('counts what goes from the record, focuses Keep it, and puts the red Delete on the right', () => {
		const view = FIXTURES['record.golden_user.json'] as RecordView;
		if (!view.record.known) throw new Error('fixture');
		const record = view.record;
		const onKeep = vi.fn();
		const onDelete = vi.fn();
		const target = document.createElement('div');
		document.body.appendChild(target);
		instance = mount(DeleteDialog, { target, props: { record, onKeep, onDelete } }) as Record<string, unknown>;
		flushSync();
		const buttons = Array.from(target.querySelectorAll<HTMLButtonElement>('.actions button'));
		expect(buttons.map((b) => b.textContent?.trim())).toEqual(['Keep it', 'Delete']);
		expect(document.activeElement).toBe(buttons[0]);
		expect(buttons[1]?.classList.contains('danger')).toBe(true);
		const text = target.textContent ?? '';
		expect(text).toContain(`Delete ${record.username}?`);
		expect(text).toContain(`the ${record.sites_checked} saved site results`);
		buttons[0]?.click();
		expect(onKeep).toHaveBeenCalledOnce();
		expect(onDelete).not.toHaveBeenCalled();
		buttons[1]?.click();
		expect(onDelete).toHaveBeenCalledOnce();
	});

	it('is closed without a record', () => {
		const target = document.createElement('div');
		document.body.appendChild(target);
		instance = mount(DeleteDialog, { target, props: { record: null, onKeep: () => {}, onDelete: () => {} } }) as Record<
			string,
			unknown
		>;
		flushSync();
		expect(target.querySelector('[role="dialog"]')).toBeNull();
	});
});
