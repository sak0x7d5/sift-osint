// The controls that correct a profile by hand, for whatever screen shows one:
// a record, a person, or a profile still being built. Each correction is
// saved at once, the profile is read again with it laid over, and a toast
// offers to take it back.

import { removeFact, restoreFact, setAccountState, setFactLevel, toAppError } from './api/client';
import type { AccountState, CorrectionsView, LevelFact, ProfileSynthesis } from './api/types';
import { removal, stateLabel, verdictOf, verdicts, type AccountRef, type Verdict } from './corrections';
import { toasts } from './components/toasts.svelte';
import { saidLabel } from './levels';
import { fieldLabel } from './library';
import { sourceName } from './profile';

export type CorrectorScope = {
	/** Whose profile it is: one username, or every username of a person. */
	usernames: readonly string[];
	corrections: CorrectionsView;
	profile: ProfileSynthesis | null;
	/** Read the corrected profile again. */
	reload: () => Promise<unknown>;
};

const UNDO_MS = 8_000;
const short = (value: string) => (value.length > 60 ? `${value.slice(0, 57)}…` : value);

/** Built in a component: `new Corrector(() => scope)`. */
export class Corrector {
	readonly #scope: () => CorrectorScope;
	#toast = 0;
	readonly #verdicts: ReadonlyMap<string, Verdict> = $derived.by(() => verdicts(this.#scope().profile, this.corrections));

	constructor(scope: () => CorrectorScope) {
		this.#scope = scope;
	}

	get corrections(): CorrectionsView {
		return this.#scope().corrections;
	}

	verdictOf(account: AccountRef): Verdict {
		return verdictOf(this.#verdicts, account);
	}

	removed(field: string, value: string): CorrectionsView['removed'][number] | undefined {
		return removal(this.corrections, field, value);
	}

	/** Say whose an account is; null goes back to the automatic decision. */
	mark(account: AccountRef, state: AccountState | null): Promise<void> {
		const { yours, state: now } = this.verdictOf(account);
		const before = yours ? now : null;
		if (state === before) return Promise.resolve();
		const owner = account.username ?? this.#scope().usernames[0] ?? '';
		const save = (next: AccountState | null) => setAccountState(owner, account.site_name, next);
		return this.#correct(
			`${sourceName(account)}: ${state === null ? 'back to the automatic decision' : stateLabel(state)}.`,
			() => save(state),
			() => save(before)
		);
	}

	/** Leave a fact out. `from`: the usernames whose pages say it; when that is
	 * not known, everyone's. */
	remove(field: string, value: string, from: readonly (string | undefined)[] = []): Promise<void> {
		const usernames = this.#owners(from);
		return this.#correct(
			`Removed ${fieldLabel(field)}: ${short(value)}`,
			() => removeFact(usernames, field, value),
			() => restoreFact(usernames, field, value)
		);
	}

	/** Say how strong a fact is, or that it is wrong; null goes back to the
	 * automatic level. */
	setLevel(fact: Pick<LevelFact, 'field' | 'value' | 'said' | 'sources'>, said: LevelFact['said']): Promise<void> {
		const { field, value, said: before } = fact;
		if (said === before) return Promise.resolve();
		const usernames = this.#owners(fact.sources.map((source) => source.username));
		// Being wrong and having a level are kept apart, and one ends the other.
		const save = async (next: LevelFact['said'], now: LevelFact['said']) => {
			if (next === 'wrong') await removeFact(usernames, field, value);
			else if (next === null && now === 'wrong') await restoreFact(usernames, field, value);
			else await setFactLevel(usernames, field, value, next);
		};
		return this.#correct(
			`${fieldLabel(field)}: ${short(value)} ${said === null ? 'is back to the automatic level' : `marked ${saidLabel(said).toLowerCase()}`}.`,
			() => save(said, before),
			() => save(before, said)
		);
	}

	/** Take back a level from the list of corrections. */
	clearLevel(fact: CorrectionsView['levels'][number]): Promise<void> {
		const usernames = fact.usernames ?? [...this.#scope().usernames];
		return this.#correct(
			`${fieldLabel(fact.field)}: ${short(fact.value)} is back to the automatic level.`,
			() => setFactLevel(usernames, fact.field, fact.value, null),
			() => setFactLevel(usernames, fact.field, fact.value, fact.level)
		);
	}

	/** The usernames a correction of a fact is for: those whose pages say it;
	 * when that is not known, everyone's. */
	#owners(from: readonly (string | undefined)[]): string[] {
		const named = [...new Set(from.filter((name) => name !== undefined))];
		return named.length > 0 ? named : [...this.#scope().usernames];
	}

	restore(fact: CorrectionsView['removed'][number]): Promise<void> {
		const usernames = fact.usernames ?? [...this.#scope().usernames];
		return this.#correct(
			`Put back ${fieldLabel(fact.field)}: ${short(fact.value)}`,
			() => restoreFact(usernames, fact.field, fact.value),
			() => removeFact(usernames, fact.field, fact.value)
		);
	}

	async #correct(done: string, save: () => Promise<unknown>, undo: () => Promise<unknown>): Promise<void> {
		if (await this.#save(save)) {
			// One at a time: a run of decisions would pile up over the page, and
			// the older ones are in the list of corrections.
			toasts.dismiss(this.#toast);
			this.#toast = toasts.show('success', done, undefined, { ms: UNDO_MS, action: { label: 'Undo', run: () => void this.#save(undo) } });
		}
	}

	async #save(write: () => Promise<unknown>): Promise<boolean> {
		try {
			await write();
		} catch (error) {
			const e = toAppError(error);
			toasts.show('error', `That was not saved: ${e.message}`, e.detail);
			return false;
		}
		await this.#scope().reload();
		return true;
	}
}
