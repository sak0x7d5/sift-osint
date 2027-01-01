// Whose each account is, as the user says it on the Scan screen. A mark shows at
// once and is saved behind it, one at a time and in order. The list of accounts
// and the profile below it read the same corrections, so they always agree.

import { getRecord, setAccountState, toAppError } from '../../api/client';
import type { AccountState, CorrectionsView } from '../../api/types';
import { NO_CORRECTIONS } from '../../corrections';
import { toasts } from '../toasts.svelte';

export class Marks {
	#view = $state.raw<CorrectionsView>(NO_CORRECTIONS);
	readonly #states: ReadonlyMap<string, AccountState> = $derived(new Map(this.#view.accounts.map((a) => [a.site_name, a.state])));
	/** Whose record the marks go to; null in a preview, which saves nothing. */
	#username: string | null = null;
	#saves: Promise<unknown> = Promise.resolve();
	#waiting = 0;

	get corrections(): CorrectionsView {
		return this.#view;
	}

	/** What the user said of an account that the site list may have under several names. */
	of(sites: readonly string[]): AccountState | null {
		for (const site of sites) {
			const state = this.#states.get(site);
			if (state !== undefined) return state;
		}
		return null;
	}

	/** Start on a username: what was said of its accounts before is there. */
	load(username: string | null): Promise<void> {
		this.#username = username;
		this.#view = NO_CORRECTIONS;
		return this.reload();
	}

	/** Read the saved corrections again. */
	reload = async (): Promise<void> => {
		const name = this.#username;
		if (name === null) return;
		const record = await getRecord(name).catch(() => null);
		// A mark made since is newer than what was read.
		if (record !== null && name === this.#username && this.#waiting === 0) this.#view = record.corrections;
	};

	/** null takes a mark back. */
	set(sites: readonly string[], state: AccountState | null): void {
		const before = new Map(this.#view.accounts.map((a) => [a.site_name, a]));
		const others = this.#view.accounts.filter((a) => !sites.includes(a.site_name));
		const marked = state === null ? [] : sites.map((site_name) => ({ site_name, state, automatic: before.get(site_name)?.automatic ?? null }));
		this.#view = { ...this.#view, accounts: [...others, ...marked] };
		const name = this.#username;
		if (name === null) return;
		this.#waiting++;
		this.#saves = this.#saves.then(async () => {
			try {
				for (const site of sites) await setAccountState(name, site, state);
			} catch (error) {
				const e = toAppError(error);
				toasts.show('error', `That was not saved: ${e.message}`, e.detail);
			}
			this.#waiting--;
			await this.reload();
		});
	}
}
