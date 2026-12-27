// "A new version is out", shared by the start-up check, the button in
// Settings, the item in the status dock and the dialog. The app only tells:
// the download page opens in the browser and the user installs it from there.

import { app } from './app-state.svelte.ts';
import { checkUpdate, dataSource, openExternal, toAppError } from './api/client.ts';
import type { UpdateCheck } from './api/types.ts';
import { toasts } from './components/toasts.svelte.ts';

class Updates {
	/** The later version, once one was found. It stays until the app closes. */
	found: UpdateCheck | null = $state(null);
	/** The dialog is showing. */
	open = $state(false);
	checking = $state(false);

	/** Whether this build can ask at all (a plain browser cannot). */
	get supported(): boolean {
		return dataSource('check_update') === 'engine' && app.status?.capabilities.updater === true;
	}

	/** Once per start. The engine asks only if it was switched on in Settings,
	 * and at most every six hours. Failing is silent: nobody asked. */
	async checkOnStart(): Promise<void> {
		if (!this.supported || app.settings?.values.update.check_on_startup !== true) return;
		try {
			const result = await checkUpdate(false);
			if (!result.available) return;
			this.found = result;
			toasts.show('info', `sift-osint ${result.latest} is out.`, undefined, {
				ms: 10_000,
				action: { label: 'Show', run: () => (this.open = true) }
			});
		} catch {
			// The button in Settings says why.
		}
	}

	/** The button: always asks, and always answers. */
	async checkNow(): Promise<void> {
		this.checking = true;
		try {
			const result = await checkUpdate(true);
			if (result.available) {
				this.found = result;
				this.open = true;
			} else {
				this.found = null;
				toasts.show('success', `No newer version. This is sift-osint ${result.current}.`);
			}
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		} finally {
			this.checking = false;
		}
	}

	async download(): Promise<void> {
		try {
			await openExternal(this.found?.notes_url ?? '');
			this.open = false;
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', e.message, e.detail);
		}
	}
}

export const updates = new Updates();
