// The window's own title bar in jsdom: when it has window buttons, what they
// ask the engine for, and what is drawn from the engine's word alone.

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import TitleBar from './shell/TitleBar.svelte';
import { NO_WINDOW } from '../window-state.svelte.ts';
import type { WindowState } from '../api/types';

const engine = vi.hoisted(() => ({ windowAction: vi.fn(), placeMaximizeButton: vi.fn() }));
vi.mock('#lib/api/client.ts', async (original) => ({ ...(await original<object>()), ...engine }));

const OWN: WindowState = { ...NO_WINDOW, own_bar: true };
let mounted: Record<string, unknown> | null = null;

function bar(win: WindowState, bare = false): HTMLElement {
	mounted = mount(TitleBar, { target: document.body, props: { collapsed: false, bare, win } });
	flushSync();
	return document.querySelector<HTMLElement>('.titlebar')!;
}
const names = (root: HTMLElement) =>
	[...root.querySelectorAll('.controls button')].map((b) => b.getAttribute('aria-label'));

beforeEach(() => {
	engine.windowAction.mockReset().mockResolvedValue(null);
	engine.placeMaximizeButton.mockReset().mockResolvedValue(null);
});
afterEach(() => {
	if (mounted) void unmount(mounted);
	mounted = null;
	document.body.replaceChildren();
});

describe('the title bar', () => {
	it('has no window buttons where the system draws them', () => {
		expect(names(bar(NO_WINDOW))).toEqual([]);
		expect(engine.placeMaximizeButton).not.toHaveBeenCalled();
	});

	it('asks the engine for each button, in the order Windows has them', () => {
		const root = bar(OWN);
		expect(names(root)).toEqual(['Minimize', 'Maximize', 'Close']);
		for (const button of root.querySelectorAll<HTMLButtonElement>('.controls button')) button.click();
		expect(engine.windowAction.mock.calls).toEqual([['minimize'], ['toggle_maximize'], ['close']]);
	});

	it('says where maximize is, and again when the window changes', () => {
		bar(OWN);
		expect(engine.placeMaximizeButton).toHaveBeenCalledTimes(1);
		window.dispatchEvent(new Event('resize'));
		expect(engine.placeMaximizeButton).toHaveBeenCalledTimes(2);
	});

	it('draws maximize from the engine, which alone sees the pointer there', () => {
		const root = bar({ ...OWN, maximized: true, maximize_button: 'over' });
		expect(names(root)[1]).toBe('Restore');
		expect(root.querySelector('.over')?.getAttribute('aria-label')).toBe('Restore');
	});

	it('leaves the focus where it was, so a dialog keeps its keys', () => {
		const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
		bar(OWN).querySelector('.close')!.dispatchEvent(press);
		expect(press.defaultPrevented).toBe(true);
	});

	it('is only the window buttons on the first run', () => {
		const root = bar(OWN, true);
		expect(root.querySelector('.search')).toBeNull();
		expect(names(root)).toHaveLength(3);
	});
});
