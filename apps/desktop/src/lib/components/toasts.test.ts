import { afterEach, describe, expect, it, vi } from 'vitest';
import { MAX_TOASTS, toasts } from './toasts.svelte.ts';

afterEach(() => {
	for (const t of toasts.items) toasts.dismiss(t.id);
	vi.useRealTimers();
});

describe('toasts', () => {
	it('keeps at most three, dropping the oldest', () => {
		for (let i = 0; i < 5; i++) toasts.show('info', `t${i}`);
		expect(toasts.items.map((t) => t.text)).toEqual(['t2', 't3', 't4']);
		expect(MAX_TOASTS).toBe(3);
	});

	it('runs the one action and dismisses the toast', () => {
		const run = vi.fn();
		const id = toasts.show('success', 'Copied', undefined, { action: { label: 'Undo', run } });
		expect(toasts.items.find((t) => t.id === id)?.button?.label).toBe('Undo');
		toasts.act(id);
		expect(run).toHaveBeenCalledOnce();
		expect(toasts.items.some((t) => t.id === id)).toBe(false);
	});

	it('keeps errors for 10 s and the rest for 5 s', () => {
		vi.useFakeTimers();
		const info = toasts.show('info', 'i');
		const error = toasts.show('error', 'e');
		vi.advanceTimersByTime(5_001);
		expect(toasts.items.map((t) => t.id)).toEqual([error]);
		expect(info).not.toBe(error);
		vi.advanceTimersByTime(5_000);
		expect(toasts.items).toHaveLength(0);
	});
});
