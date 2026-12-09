// "Play a recorded scan…": the developer replay, moved out of the Scan
// screen's main flow (TAURI_UI_DESIGN.md 7.3). The command palette will call
// `openRecordedScan()`; until it exists the idle Scan screen keeps one small
// entry labelled as a preview. The dialog itself is drawn by the Scan screen
// (ReplayDialog.svelte), so opening it from anywhere goes to Scan first.

import { goto } from '$app/navigation';
import { page } from '$app/state';
import { run } from '../../run/run.svelte';
import { RECORDINGS, type RecordingKey } from './recordings';
import { to, routeUrl } from '#lib/route.ts';

class ReplayDialogState {
	open = $state(false);
	recording: RecordingKey = $state('basic');
	speed = $state(0.25);

	show(): void {
		this.open = true;
	}

	close(): void {
		this.open = false;
	}

	/** Start the chosen recording through the live reducer. */
	play(): void {
		const recording = RECORDINGS.find((r) => r.key === this.recording) ?? RECORDINGS[0];
		if (!recording) return;
		this.open = false;
		run.play(recording.text(), this.speed);
	}
}

export const replay = new ReplayDialogState();

/** The palette's entry point: open the recorded-scan picker on Scan. */
export function openRecordedScan(): void {
	if (run.running) return;
	replay.show();
	if (!routeUrl(page.url).pathname.startsWith('/scan')) void goto(to('/scan'));
}
