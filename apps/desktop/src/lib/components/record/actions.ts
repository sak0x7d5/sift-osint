// What the Library and the record say about the controls this build cannot
// run yet, and the small side effects they share (copy, open a link, export,
// delete).
// One place for the wording, so the same control gives the same reason on
// every screen.

import { deleteUsername, exportRecord, openExternal, toAppError } from '#lib/api/client.ts';
import type { AppError, ExportFormat } from '#lib/api/types.ts';
import { toasts } from '../toasts.svelte.ts';

export const REASONS = {
	build: 'Building a profile runs in the desktop app.',
	anchors: 'Anchors are used when a profile is built, which runs in the desktop app.',
	recheck: 'Arrives with calibration.',
	analyse: 'Analysing stored pages needs the new engine.',
	/** What `export_record` answers while the Pass 1 contract hash is unknown. */
	export:
		'Export JSON arrives in a later version. The file must hold the analysis counts, and this version cannot work them out yet.'
} as const;

/** The Export menu's formats: what each writes, in the menu's words. */
export const EXPORT_FORMATS: readonly { format: ExportFormat; label: string; note: string }[] = [
	{ format: 'json', label: 'Export JSON', note: 'The whole record, as sift-osint show --json writes it.' },
	{ format: 'txt', label: 'Export found links (.txt)', note: 'One link per found account, as the scan’s --txt writes it.' }
];

/** Why a format cannot be exported here, or undefined when it can. JSON
 * needs the analysis counts (`analysis_counts_known`); the text list does
 * not. */
export function exportReason(format: ExportFormat, countsKnown: boolean): string | undefined {
	return format === 'json' && !countsKnown ? REASONS.export : undefined;
}

/** Ask the engine to export (it opens the Save dialog); a toast says how it
 * went. A cancelled dialog says nothing. */
export async function exportAs(username: string, format: ExportFormat): Promise<void> {
	try {
		const result = await exportRecord(username, format);
		if ('path' in result) toasts.show('success', `Wrote ${result.path}`);
	} catch (error) {
		const e = toAppError(error);
		toasts.show(e.code === 'not_available_yet' ? 'info' : 'error', e.message, e.detail);
	}
}

/** Delete a username after the dialog confirmed it. True when it went; a
 * toast says how it went either way. */
export async function deleteRecord(username: string): Promise<boolean> {
	try {
		const result = await deleteUsername(username);
		const rows = result.deleted_results;
		toasts.show('success', `Deleted ${username} and its ${rows} saved ${rows === 1 ? 'result' : 'results'}.`);
		return true;
	} catch (error) {
		const e = toAppError(error);
		toasts.show('error', `${username} was not deleted: ${e.message}`, e.detail);
		return false;
	}
}

/** Copy text to the clipboard; a toast says how it went. */
export async function copyText(text: string, done: string): Promise<void> {
	try {
		if (navigator.clipboard?.writeText) {
			await navigator.clipboard.writeText(text);
		} else {
			const area = document.createElement('textarea');
			area.value = text;
			document.body.appendChild(area);
			area.select();
			const copied = document.execCommand('copy');
			area.remove();
			if (!copied) throw new Error('copy refused');
		}
		toasts.show('success', done);
	} catch (error) {
		toasts.show('error', 'That could not be copied.', error instanceof Error ? error.message : String(error));
	}
}

/** Ask the engine to open a link in the default browser (http/https only,
 * validated in Rust). Only ever on a click or Enter, never on hover. */
export async function openLink(url: string): Promise<void> {
	if (!url) {
		toasts.show('warning', 'No link for that row.');
		return;
	}
	try {
		await openExternal(url);
	} catch (error) {
		const e = error as AppError;
		toasts.show(e.code === 'not_available_yet' ? 'info' : 'warning', e.message, e.detail);
	}
}
