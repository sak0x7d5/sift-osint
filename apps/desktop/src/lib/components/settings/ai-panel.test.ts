// Settings → AI model against the browser mock: each place asks only for what
// it needs, looking at the other one loses nothing, and a missing key is said.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import AiPanelHost from './fixtures/AiPanelHost.svelte';
import { resetMockCloud, resetMockSettings } from '../../api/mock';
import { getSettings } from '../../api/client';
import { draftFrom, type Draft } from '../../settings';

let mounted: Record<string, unknown> | null = null;
let target: HTMLElement;
let draft: Draft;
let missing: string | null;

async function open(over: Partial<Draft> = {}) {
	const view = await getSettings();
	const defaults = draftFrom(view.defaults, view.defaults);
	target = document.createElement('div');
	document.body.appendChild(target);
	mounted = mount(AiPanelHost, {
		target,
		props: {
			saved: { ...defaults, ...over },
			defaults,
			onState: (d: Draft, m: string | null) => {
				draft = d;
				missing = m;
			}
		}
	}) as Record<string, unknown>;
	flushSync();
}

const place = (value: string) => {
	target.querySelector<HTMLInputElement>(`input[type="radio"][value="${value}"]`)!.click();
	flushSync();
};
const provider = (id: string) => {
	const select = target.querySelector('select')!;
	select.value = id;
	select.dispatchEvent(new Event('change', { bubbles: true }));
	flushSync();
};
const visibleLabels = () =>
	Array.from(target.querySelectorAll('.srow .t'))
		.filter((el) => el.closest('[hidden]') === null)
		.map((el) => el.textContent);

beforeEach(() => {
	resetMockSettings();
	resetMockCloud();
});
afterEach(() => {
	if (mounted) unmount(mounted);
	mounted = null;
	target?.remove();
});

describe('AiPanel', () => {
	it('shows only the rows the chosen place needs', async () => {
		await open();
		expect(visibleLabels()).toEqual(['Models folder', 'llama-server', 'Model']);
		place('cloud');
		expect(visibleLabels()).toEqual(['Provider', 'API key', 'Model']);
		expect(draft['ai.provider']).toBe('gemini');
		provider('openai_compatible');
		expect(visibleLabels()).toEqual(['Provider', 'Server address', 'API key', 'Model']);
		expect(draft['ai.base_url']).toBe('');
	});

	it('fills in the recommended model once the list loads', async () => {
		await open();
		place('cloud');
		await vi.waitFor(() => expect(draft['ai.model']).toBe('gemini-2.5-flash'), { timeout: 2000 });
		expect(missing).toBeNull();
	});

	it('says a key is missing, and says nothing once the place needs none', async () => {
		await open();
		place('cloud');
		provider('anthropic');
		await vi.waitFor(() => expect(missing).toBe('Add your API key first.'));
		place('local');
		expect(missing).toBeNull();
	});

	it('keeps a model on this PC while the cloud is looked at', async () => {
		await open({ 'ai.model': 'qwen3', 'ai.base_url': 'http://127.0.0.1:9000' });
		const before = draft;
		place('cloud');
		expect(draft['ai.model']).not.toBe('qwen3');
		place('local');
		expect(draft).toEqual(before);
	});

	it('says the AI is paused when a saved provider has no consent', async () => {
		await open({
			'ai.provider': 'gemini',
			'ai.model': 'gemini-2.5-flash',
			'ai.base_url': 'https://generativelanguage.googleapis.com/v1beta/openai'
		});
		await vi.waitFor(() => expect(target.textContent).toContain('The AI is paused'));
		expect(target.textContent).not.toContain('In use');
	});
});
