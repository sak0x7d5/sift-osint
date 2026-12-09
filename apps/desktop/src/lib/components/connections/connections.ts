// Connections (TAURI_UI_DESIGN.md 6, 8 row D8, 9.6): values two or more
// usernames' stored profiles hold exactly. Pure helpers; the view is
// ConnectionsView.svelte, the data comes from `sharedFacts()`.

import type { SharedFact } from '#lib/api/types.ts';
import { fieldLabel } from '#lib/library.ts';

/** Owner choice 9.6: the ONE switch for the whole feature. false hides the
 * Library entry, the palette's "Go to Connections" and sends /connections
 * back to the Library. */
export const CONNECTIONS_ENABLED = true;

/** The line the view always shows. Exact matches never mean one person. */
export const CAUTION = 'Exact matches only. Two usernames sharing a value are not proof they are one person.';

export function connectionsPath(): string {
	return '/connections';
}

/** Every distinct username that shares at least one value. */
export function holderCount(facts: readonly SharedFact[]): number {
	const names = new Set<string>();
	for (const fact of facts) for (const holder of fact.holders) names.add(holder.username);
	return names.size;
}

/** The Library entry is drawn only when the feature is on and there is at
 * least one shared value (an empty or unreadable answer draws nothing). */
export function showEntry(facts: readonly SharedFact[] | null, enabled = CONNECTIONS_ENABLED): boolean {
	return enabled && facts !== null && facts.length > 0;
}

/** Case-insensitive filter over the field (raw and label), the value and
 * the holders' usernames. Order is the engine's (most holders first). */
export function filterFacts(facts: readonly SharedFact[], query: string): SharedFact[] {
	const needle = query.trim().toLowerCase();
	if (needle === '') return [...facts];
	return facts.filter(
		(fact) =>
			fact.field.toLowerCase().includes(needle) ||
			fieldLabel(fact.field).toLowerCase().includes(needle) ||
			fact.value.toLowerCase().includes(needle) ||
			fact.holders.some((h) => h.username.toLowerCase().includes(needle))
	);
}

/** Facts grouped by field, fields in order of first appearance. */
export function groupByField(facts: readonly SharedFact[]): { field: string; facts: SharedFact[] }[] {
	const groups = new Map<string, SharedFact[]>();
	for (const fact of facts) {
		const list = groups.get(fact.field) ?? [];
		list.push(fact);
		groups.set(fact.field, list);
	}
	return [...groups.entries()].map(([field, list]) => ({ field, facts: list }));
}

/** How many shared values are drawn at first, and how many more each
 * "Show more" adds: a large library must not draw hundreds of cards. */
export const FACT_STEP = 50;
/** Holders drawn per value before a "+N more" that reveals the rest. */
export const HOLDER_CAP = 6;

/** The first `cap` facts, still grouped by field in first-appearance order,
 * and how many were left out. The filter runs before this, over all facts. */
export function capGroups(
	facts: readonly SharedFact[],
	cap: number
): { groups: { field: string; facts: SharedFact[] }[]; hidden: number } {
	const limit = Math.max(0, cap);
	return { groups: groupByField(facts.slice(0, limit)), hidden: Math.max(0, facts.length - limit) };
}
