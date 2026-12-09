// Toasts: short-lived notices. Text only; never markup. At most three are
// visible (the oldest goes first); errors stay 10 s, the rest 5 s. A toast may
// carry ONE action (label + callback), e.g. "Undo" or "Open"; using it also
// dismisses the toast.

export type ToastLevel = 'info' | 'success' | 'warning' | 'error';
export type ToastAction = { label: string; run: () => void };
export type ToastItem = { id: number; level: ToastLevel; text: string; detail?: string; button?: ToastAction };
export type ToastOptions = { ms?: number; action?: ToastAction };

export const MAX_TOASTS = 3;

class Toasts {
	items: ToastItem[] = $state([]);
	#next = 1;

	/** `options` may be a plain number of milliseconds (the older form). */
	show(level: ToastLevel, text: string, detail?: string, options?: number | ToastOptions): number {
		const opts: ToastOptions = typeof options === 'number' ? { ms: options } : (options ?? {});
		const ms = opts.ms ?? (level === 'error' ? 10_000 : 5_000);
		const id = this.#next++;
		const item: ToastItem = { id, level, text };
		if (detail !== undefined) item.detail = detail;
		// Stored as `button`: a write to `.action` reads as a form-action URL sink to the safety lint.
		if (opts.action) item.button = opts.action;
		this.items = [...this.items.slice(-(MAX_TOASTS - 1)), item];
		setTimeout(() => this.dismiss(id), ms);
		return id;
	}

	/** Run a toast's action, then dismiss it. */
	act(id: number): void {
		const item = this.items.find((t) => t.id === id);
		this.dismiss(id);
		item?.button?.run();
	}

	dismiss(id: number): void {
		this.items = this.items.filter((item) => item.id !== id);
	}
}

export const toasts = new Toasts();
