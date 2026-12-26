// How strong each fact is, as the screens draw it. The engine weighs the facts
// (crates/sift-app levels.rs) and sends the level, what it rests on and the
// page's own words; this file only groups them and says it in plain language.

import { sourceName } from './profile';
import type { LevelFact, Words } from './api/types';

export type Level = LevelFact['level'];

export const LEVELS: readonly { id: Level; label: string; note: string }[] = [
	{ id: 'strong', label: 'Strong', note: 'several sites agree, or their own profile text says it' },
	{ id: 'weak', label: 'Weak', note: 'not backed up yet, worth a look' },
	{ id: 'hidden', label: 'Hidden', note: 'left out of the profile' }
];

export const levelLabel = (level: Level): string => LEVELS.find((l) => l.id === level)?.label ?? level;

/** One field with its facts of one level, in the engine's order. */
export type LevelRow = { field: string; facts: LevelFact[] };

export function levelRows(facts: readonly LevelFact[], level: Level): LevelRow[] {
	const rows = new Map<string, LevelFact[]>();
	for (const fact of facts) {
		if (fact.level === level) rows.set(fact.field, [...(rows.get(fact.field) ?? []), fact]);
	}
	return [...rows].map(([field, own]) => ({ field, facts: own }));
}

export function levelCounts(facts: readonly LevelFact[]): Record<Level, number> {
	const of = (level: Level) => facts.filter((fact) => fact.level === level).length;
	return { strong: of('strong'), weak: of('weak'), hidden: of('hidden') };
}

/** `A`, `A and B`, `A, B and 3 more`. */
function names(sources: LevelFact['sources']): string {
	const all = sources.map(sourceName);
	if (all.length < 3) return all.join(' and ');
	return `${all.slice(0, 2).join(', ')} and ${all.length - 2} more`;
}

/** The part of a page that says it: "title", "description", else the name the
 * page has for it. */
export function placeLabel(words: Words): string {
	const label = words.label ?? '';
	if (/title$/i.test(label)) return 'title';
	if (/(description|biography)$/i.test(label)) return 'description';
	return label === '' ? 'profile' : `“${label.replaceAll('_', ' ')}”`;
}

/** Why a fact has its automatic level, in one short line. */
export function reasonText({ reason, sources }: Pick<LevelFact, 'reason' | 'sources'>): string {
	const who = names(sources);
	const one = sources.length === 1;
	switch (reason) {
		case 'agree':
			return `${sources.length} accounts say it: ${who}`;
		case 'about': {
			const source = sources.find(({ words }) => words?.place === 'about');
			return source?.words ? `In the ${placeLabel(source.words)} on ${sourceName(source)}` : `In the profile on ${who}`;
		}
		case 'once':
			if (sources.some(({ words }) => words?.place === 'text')) return `Only ${who}, somewhere on the page`;
			return sources.some(({ words }) => words?.place === 'reworded') ? `Only ${who}, and not in these words` : `Only ${who} says it`;
		case 'unchecked':
			return `Only ${who}, and nothing shows whose account that is`;
		case 'unsure':
			return `${who} may not be ${one ? 'their account' : 'their accounts'}`;
		case 'not_them':
			return `${who} ${one ? 'is not their account' : 'are not their accounts'}`;
		case 'no_source':
			return 'No source recorded';
	}
}

/** What the user said, for the mark beside it. */
export const saidLabel = (said: NonNullable<LevelFact['said']>): string => ({ strong: 'Strong', weak: 'Weak', wrong: 'Wrong' })[said];

