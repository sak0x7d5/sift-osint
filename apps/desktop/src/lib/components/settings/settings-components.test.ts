// Settings parts in jsdom: the consent box re-arms and gates Download, the
// browser card reaches every state, and stored / server text (calibration
// site names and details, model names) stays text.

import { afterEach, describe, expect, it } from 'vitest';
import { flushSync, mount, unmount, type Component } from 'svelte';
import ConsentBox from './ConsentBox.svelte';
import BrowserCard from './BrowserCard.svelte';
import CalibrationTable from './CalibrationTable.svelte';
import ModelPicker from './ModelPicker.svelte';
import CloudModelCombobox from './CloudModelCombobox.svelte';
import AiPausedBanner from '../AiPausedBanner.svelte';
import { pauseBanner } from '../../ai/quota';
import type { CloudModelListing } from '../../api/types';
import { HOSTILE_LIST } from '../../api/hostile';
import type { CalibrationRow } from '../../api/types';
import { initialInstall, type BrowserView } from '../../settings';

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

function assertInert(root: HTMLElement) {
	expect(root.querySelectorAll('img, script, iframe, object, embed, style, link').length).toBe(0);
	for (const el of Array.from(root.querySelectorAll('*'))) {
		for (const attr of Array.from(el.attributes)) {
			expect(attr.name.startsWith('on'), `handler attribute ${attr.name}`).toBe(false);
			expect(/javascript:/i.test(attr.value) && ['href', 'src', 'action'].includes(attr.name)).toBe(false);
		}
	}
}

const noop = () => {};

describe('ConsentBox', () => {
	it('keeps Download off until the box is ticked, and starts unticked every time', () => {
		const root = render(ConsentBox, { sizeText: '562 MB', onDownload: noop });
		const box = root.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
		const download = Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Download'))!;
		expect(box.checked).toBe(false);
		expect(download.disabled).toBe(true);
		expect(root.textContent).toContain('Tick the box to enable Download.');
		box.click();
		flushSync();
		expect(download.disabled).toBe(false);
	});

	it('stays off with the engine reason when there is no downloader', () => {
		const root = render(ConsentBox, { sizeText: '562 MB', engineReason: 'Needs the new engine.', onDownload: noop });
		root.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click();
		flushSync();
		const download = Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Download'))!;
		expect(download.disabled).toBe(true);
		expect(root.textContent).toContain('Needs the new engine.');
	});
});

describe('BrowserCard', () => {
	const views: [BrowserView, string][] = [
		['unknown', 'Not checked'],
		['not_installed', 'Not installed'],
		['cancelled', 'Download cancelled. Nothing was installed.'],
		['downloading', 'Downloading'],
		['verifying', 'Checking the download'],
		['installed', 'Installed'],
		['override', 'CLOAKBROWSER_BINARY_PATH is set'],
		['override_missing', 'The browser file is not there'],
		['unsupported', 'does not publish a browser build'],
		['verification_failed', 'Verification failed: possible tampering'],
		['blocked', 'Windows stopped the browser from starting']
	];
	for (const [view, text] of views) {
		it(`draws the ${view} state`, () => {
			const root = render(BrowserCard, {
				state: { ...initialInstall(view), total: 562_000_000, downloaded: 231_000_000 },
				sizeText: '562 MB',
				onDownload: noop,
				onCancel: noop,
				onCheckAgain: noop,
				onFastMode: noop,
				onReveal: noop,
				onRemove: noop,
				onCopyDetails: noop
			});
			expect(root.textContent).toContain(text);
		});
	}
	it('shows why a download did not start, with the license box unticked again', () => {
		const root = render(BrowserCard, {
			state: { ...initialInstall('not_installed'), error: { message: 'Something is already running.', detail: 'busy' } },
			attempt: 1,
			sizeText: '562 MB',
			onDownload: noop,
			onCancel: noop,
			onCheckAgain: noop,
			onFastMode: noop,
			onReveal: noop,
			onRemove: noop,
			onCopyDetails: noop
		});
		expect(root.textContent).toContain('The browser was not installed');
		expect(root.textContent).toContain('Something is already running.');
		expect(root.querySelector<HTMLInputElement>('input[type="checkbox"]')!.checked).toBe(false);
	});
	it('never advises turning protection off', () => {
		const root = render(BrowserCard, {
			state: initialInstall('blocked'),
			sizeText: '562 MB',
			onDownload: noop,
			onCancel: noop,
			onCheckAgain: noop,
			onFastMode: noop,
			onReveal: noop,
			onRemove: noop,
			onCopyDetails: noop
		});
		expect(root.textContent?.toLowerCase()).not.toMatch(/turn off|disable/);
	});
});

describe('hostile strings stay text', () => {
	it('in the calibration table and its read-out', () => {
		const rows: CalibrationRow[] = HOSTILE_LIST.map((s, i) => ({
			site_name: `${s}${i}`,
			tier: 'unverified',
			reason: s,
			detail: s,
			known_user: s,
			calibrated_at: '2026-11-01T10:00:00Z',
			stale: i % 2 === 0
		}));
		const root = render(CalibrationTable, { rows, ticked: new Set<string>(), onToggle: noop });
		const grid = root.querySelector<HTMLElement>('[role="grid"]')!;
		grid.focus();
		grid.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
		flushSync();
		expect(root.textContent).toContain(HOSTILE_LIST[0]);
		assertInert(root);
	});

	it('in the model picker', () => {
		const models = HOSTILE_LIST.map((id, i) => ({
			id: `${id}${i}`,
			size_bytes: 4_900_000_000,
			quant: id,
			context_length: 40960,
			can_disable_thinking: i % 2 === 0 ? false : null,
			selected: false,
			loaded: i === 0
		}));
		const root = render(ModelPicker, { models, selected: null, onChoose: noop, onChangeFolder: noop });
		expect(root.textContent).toContain('allowed, slower');
		expect(root.textContent).toContain('Change models folder');
		assertInert(root);
	});

	it('in the cloud model list', () => {
		const listings: CloudModelListing[] = HOSTILE_LIST.map((text, i) => ({
			id: `${text.slice(0, 200)}${i}`,
			display_name: text,
			context_length: null,
			free: i % 2 === 0,
			prompt_price_per_million: i % 2 === 0 ? 0 : 1,
			completion_price_per_million: i % 2 === 0 ? 0 : 2,
			structured_output: null
		}));
		const root = render(CloudModelCombobox, {
			value: '',
			provider: 'openrouter',
			listings,
			recommended: null,
			freeOnly: false,
			inputId: { prefix: 'cm', n: 0 }
		});
		root.querySelector<HTMLInputElement>('input')!.dispatchEvent(new FocusEvent('focus'));
		flushSync();
		expect(root.textContent).toContain(HOSTILE_LIST[0]);
		assertInert(root);
	});
});

const listing = (id: string, over: Partial<CloudModelListing> = {}): CloudModelListing => ({
	id,
	display_name: id,
	context_length: null,
	free: false,
	prompt_price_per_million: null,
	completion_price_per_million: null,
	structured_output: null,
	...over
});

describe('CloudModelCombobox', () => {
	const listings = [
		listing('a/free-one:free', { display_name: 'Free One', free: true, prompt_price_per_million: 0, completion_price_per_million: 0 }),
		listing('b/paid', { display_name: 'Paid', prompt_price_per_million: 0.15, completion_price_per_million: 0.6 }),
		listing('c/rec:free', { display_name: 'Rec', free: true })
	];
	const key = (input: HTMLInputElement, k: string) => {
		input.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
		flushSync();
	};

	it('is a labelled combobox: ↓ opens, ↑/↓ move, Enter picks, Esc closes', () => {
		const root = render(CloudModelCombobox, {
			value: '',
			provider: 'openrouter',
			listings,
			recommended: 'c/rec:free',
			freeOnly: false,
			inputId: { prefix: 'cm', n: 1 }
		});
		const input = root.querySelector<HTMLInputElement>('input')!;
		expect(input.getAttribute('role')).toBe('combobox');
		expect(input.id).toBe('cm-1');
		expect(input.getAttribute('aria-expanded')).toBe('false');
		key(input, 'ArrowDown');
		expect(input.getAttribute('aria-expanded')).toBe('true');
		const options = Array.from(root.querySelectorAll('[role="option"]'));
		// Recommended first, badged; prices and Free shown as text.
		expect(options[0]?.textContent).toContain('Recommended');
		expect(options[0]?.textContent).toContain('Rec');
		expect(root.textContent).toContain('$0.15 in / $0.60 out per 1M tokens');
		expect(root.textContent).toContain('Free');
		expect(input.getAttribute('aria-activedescendant')).toBe(options[0]?.id);
		key(input, 'ArrowDown');
		expect(input.getAttribute('aria-activedescendant')).toBe(options[1]?.id);
		key(input, 'Enter');
		expect(input.value).toBe('a/free-one:free');
		expect(input.getAttribute('aria-expanded')).toBe('false');
		key(input, 'ArrowDown');
		key(input, 'Escape');
		expect(input.getAttribute('aria-expanded')).toBe('false');
	});

	it('hides paid models while "Free only" is on, and takes free text with no list', () => {
		const root = render(CloudModelCombobox, {
			value: '',
			provider: 'openrouter',
			listings,
			recommended: null,
			freeOnly: true,
			inputId: { prefix: 'cm', n: 2 }
		});
		const input = root.querySelector<HTMLInputElement>('input')!;
		key(input, 'ArrowDown');
		expect(root.textContent).not.toContain('Paid');
		expect(root.querySelectorAll('[role="option"]')).toHaveLength(2);
	});

	it('stays a plain text field when there is no list', () => {
		const root = render(CloudModelCombobox, {
			value: '',
			provider: 'openai',
			listings: null,
			recommended: null,
			freeOnly: true,
			inputId: { prefix: 'cm', n: 3 }
		});
		const input = root.querySelector<HTMLInputElement>('input')!;
		key(input, 'ArrowDown');
		expect(input.getAttribute('aria-expanded')).toBe('false');
		input.value = 'my-own-model';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		flushSync();
		expect(input.value).toBe('my-own-model');
		expect(input.getAttribute('aria-expanded')).toBe('false');
	});
});

describe('AiPausedBanner', () => {
	it('offers Resume AI, off with the reset time while the allowance is spent', () => {
		let resumed = 0;
		const spent = pauseBanner(
			true,
			12,
			{ kind: 'daily_free', used: 50, limit: 50, remaining: 0, resets_at: '2026-12-09T00:00:00Z' },
			{ cause: 'usage_limit' }
		)!;
		let root = render(AiPausedBanner, { banner: spent, progress: null, onResume: () => resumed++, onStop: noop });
		expect(root.textContent).toContain("AI paused: the provider's daily limit for free requests was reached. 12 pages are queued and nothing is lost.");
		const button = Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Resume AI'))!;
		expect(button.disabled).toBe(true);
		expect(root.textContent).toMatch(/Available after \d\d:\d\d/);
		if (mounted) unmount(mounted);
		mounted = null;
		target.remove();

		root = render(AiPausedBanner, { banner: pauseBanner(true, 2, null)!, progress: null, onResume: () => resumed++, onStop: noop });
		const again = Array.from(root.querySelectorAll('button')).find((b) => b.textContent?.includes('Resume AI'))!;
		expect(again.disabled).toBe(false);
		again.click();
		expect(resumed).toBe(1);
	});
});
