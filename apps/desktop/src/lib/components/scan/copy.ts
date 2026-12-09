// Copy plain text to the clipboard (Copy details, Copy diagnostics). The
// window has no clipboard permission of its own; the webview's clipboard API
// works on a user gesture, with the old copy command as the fallback.

import { toasts } from '../toasts.svelte';

export async function copyText(text: string, what: string): Promise<void> {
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
		toasts.show('success', `Copied ${what}.`);
	} catch (error) {
		toasts.show('error', `The ${what} could not be copied.`, error instanceof Error ? error.message : String(error));
	}
}
