// People state that lasts for this session only (in memory, never stored):
// the suggestions the user hid.

export const peopleSession = $state<{ hidden: ReadonlySet<string> }>({ hidden: new Set() });

export function hideSuggestion(key: string): void {
	peopleSession.hidden = new Set([...peopleSession.hidden, key]);
}
