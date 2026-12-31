// Linking and unlinking usernames, with what was done said in a toast that
// can take it back. `changed` runs after every write that went through, so the
// screen reads again (after an Undo as well).

import { linkUsernames, toAppError, unlinkUsername } from '#lib/api/client.ts';
import { toasts } from '../toasts.svelte.ts';

export async function addToPerson(person: string, username: string, changed: () => void): Promise<boolean> {
	try {
		await linkUsernames(person, [username]);
	} catch (error) {
		const e = toAppError(error);
		toasts.show('error', `${username} was not added: ${e.message}`, e.detail);
		return false;
	}
	changed();
	toasts.show('success', `Added ${username} to ${person}.`, undefined, {
		action: { label: 'Undo', run: () => void removeFromPerson(person, username, changed, false) }
	});
	return true;
}

export async function removeFromPerson(person: string, username: string, changed: () => void, undo = true): Promise<boolean> {
	try {
		await unlinkUsername(person, username);
	} catch (error) {
		const e = toAppError(error);
		toasts.show('error', `${username} was not removed: ${e.message}`, e.detail);
		return false;
	}
	changed();
	toasts.show('success', `Removed ${username} from ${person}. Its scans are kept.`, undefined, {
		...(undo ? { action: { label: 'Undo', run: () => void addToPerson(person, username, changed) } } : {})
	});
	return true;
}
