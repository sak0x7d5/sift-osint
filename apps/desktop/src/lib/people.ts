// What the People screens show, worked out from `list_people`, `get_person`
// and `suggest_links`. Pure functions, unit-tested apart from the markup.

import { codePointCompare } from './profile';
import type { CaseSummary, LinkSuggestion, PersonSummary } from './api/types';

/** The engine's own limit (sift-store people.rs MAX_PERSON_NAME). */
export const MAX_PERSON_NAME = 80;

export type LinkReason = LinkSuggestion['reasons'][number];

/** One thing the user can say yes to. The engine answers pairs; several pairs
 * that would do the same thing (two of a person's usernames both point at one
 * other username) are one suggestion with all the reasons. */
export type Suggestion = { key: string; reasons: LinkReason[] } & (
	| { kind: 'create'; usernames: [string, string] }
	| { kind: 'add'; person: string; username: string }
	/** Both are in a person already, and not the same one: shown so the
	 * connection is not hidden, but nothing to accept with one click. */
	| { kind: 'conflict'; people: [string, string]; usernames: [string, string] }
);

function suggestionOf(pair: LinkSuggestion): Suggestion {
	const { first, second, first_person, second_person, reasons } = pair;
	if (first_person !== null && second_person !== null) {
		return {
			kind: 'conflict',
			key: ['conflict', first, second].join('\u0000'),
			people: [first_person, second_person],
			usernames: [first, second],
			reasons
		};
	}
	const person = first_person ?? second_person;
	if (person !== null) {
		const username = first_person === null ? first : second;
		return { kind: 'add', key: ['add', person, username].join('\u0000'), person, username, reasons };
	}
	return { kind: 'create', key: ['create', first, second].join('\u0000'), usernames: [first, second], reasons };
}

/** Things to accept first, then the connections between two people. */
export function groupSuggestions(pairs: readonly LinkSuggestion[], hidden: ReadonlySet<string> = new Set()): Suggestion[] {
	const byKey = new Map<string, Suggestion>();
	for (const pair of pairs) {
		const next = suggestionOf(pair);
		if (hidden.has(next.key)) continue;
		const known = byKey.get(next.key);
		if (!known) {
			byKey.set(next.key, next);
			continue;
		}
		const texts = new Set(known.reasons.map((reason) => reason.text));
		byKey.set(next.key, { ...known, reasons: [...known.reasons, ...next.reasons.filter((reason) => !texts.has(reason.text))] });
	}
	const all = [...byKey.values()];
	return [...all.filter((s) => s.kind !== 'conflict'), ...all.filter((s) => s.kind === 'conflict')];
}

export type UsernameChoice = {
	username: string;
	found: number;
	last_scanned_at: string | null;
	/** Set: it is in this person, so it cannot be picked. */
	person: string | null;
};

/** The usernames to pick from: free ones first, then those already in a
 * person, each part by name. `query` matches anywhere, ignoring case. */
export function usernameChoices(cases: readonly CaseSummary[], query = ''): UsernameChoice[] {
	const needle = query.trim().toLowerCase();
	return cases
		.filter((row) => row.username.toLowerCase().includes(needle))
		.map((row) => ({
			username: row.username,
			found: row.counts.found,
			last_scanned_at: row.last_scanned_at,
			person: row.person
		}))
		.sort(
			(a, b) =>
				Number(a.person !== null) - Number(b.person !== null) ||
				codePointCompare(a.username.toLowerCase(), b.username.toLowerCase()) ||
				codePointCompare(a.username, b.username)
		);
}

/** Filter by the name or any username (ignoring case); the engine's order. */
export function shownPeople(people: readonly PersonSummary[], query: string): PersonSummary[] {
	const needle = query.trim().toLowerCase();
	return people.filter(
		(person) => person.name.toLowerCase().includes(needle) || person.usernames.some((name) => name.toLowerCase().includes(needle))
	);
}
