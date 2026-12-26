// What the user corrected by hand, as the screens draw it. The engine lays the
// corrections over a stored profile (crates/sift-app corrections.rs); this
// file only names the states and says whose decision each account carries.

import { sourceName } from './profile';
import type { AccountState, CorrectionsView, ProfileSynthesis, Standing } from './api/types';

export const NO_CORRECTIONS: CorrectionsView = { accounts: [], removed: [], levels: [] };

/** The three states, in the order they are offered, each with its key. */
export const ACCOUNT_STATES: readonly { id: AccountState; label: string; key: string }[] = [
	{ id: 'theirs', label: 'Theirs', key: 'T' },
	{ id: 'unsure', label: 'Unsure', key: 'U' },
	{ id: 'not_them', label: 'Not them', key: 'N' }
];
/** Back to the automatic decision. */
export const AUTOMATIC_KEY = 'A';

export const stateLabel = (state: AccountState): string => ACCOUNT_STATES.find((s) => s.id === state)?.label ?? state;

/** An account as a correction names it. `username` only in a person's record. */
export type AccountRef = { site_name: string; username?: string };

/** Whose an account is said to be, and by whom. */
export type Verdict = {
	/** null: nobody has judged it. */
	state: AccountState | null;
	/** The user decided it; otherwise the build did. */
	yours: boolean;
	automatic: AccountState | null;
};

const UNJUDGED: Verdict = { state: null, yours: false, automatic: null };

const AS_STATE: Readonly<Record<Standing, AccountState>> = { confident: 'theirs', unsure: 'unsure', excluded: 'not_them' };

/** What a build decided about a page, as the engine reads it. */
export function decidedState(decision: { disposition: string; identity_status: string | null }): AccountState | null {
	if (decision.disposition === 'aggregated' || decision.identity_status === 'strong_match') return 'theirs';
	if (decision.identity_status === 'unsure') return 'unsure';
	if (decision.disposition === 'excluded' || decision.identity_status === 'reject') return 'not_them';
	return null;
}

/** Every account that has a verdict, by the name its source is shown under. */
export function verdicts(profile: ProfileSynthesis | null, corrections: CorrectionsView): Map<string, Verdict> {
	const all = new Map<string, Verdict>();
	for (const decision of profile?.source_decisions ?? []) {
		const state = decidedState(decision);
		all.set(sourceName(decision), { state, yours: false, automatic: state });
	}
	for (const account of corrections.accounts) {
		const automatic = account.automatic === null ? null : AS_STATE[account.automatic];
		all.set(sourceName(account), { state: account.state, yours: true, automatic });
	}
	return all;
}

export const verdictOf = (all: ReadonlyMap<string, Verdict>, account: AccountRef): Verdict => all.get(sourceName(account)) ?? UNJUDGED;

/** Two spellings of one fact: capitals and extra spaces don't matter. Splits
 * where the engine does (Rust's `split_whitespace`), which `\s` does not. */
export const factKey = (value: string): string =>
	value
		.split(/\p{White_Space}+/u)
		.filter((part) => part !== '')
		.join(' ')
		.toLowerCase();

/** What a fact can be said to be, in the order it is offered. */
export const FACT_CHOICES: readonly { id: 'strong' | 'weak' | 'wrong'; label: string }[] = [
	{ id: 'strong', label: 'Strong' },
	{ id: 'weak', label: 'Weak' },
	{ id: 'wrong', label: 'Wrong' }
];

/** The user's removal of this fact, if there is one. */
export function removal(corrections: CorrectionsView, field: string, value: string): CorrectionsView['removed'][number] | undefined {
	const key = factKey(value);
	return corrections.removed.find((fact) => fact.field === field && factKey(fact.value) === key);
}

export const correctionCount = (corrections: CorrectionsView): number =>
	corrections.accounts.length + corrections.removed.length + corrections.levels.length;
