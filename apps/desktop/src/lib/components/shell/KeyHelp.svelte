<!--
	The ? sheet: every keyboard shortcut (TAURI_UI_PLAN.md 3.10 + Ctrl/Cmd+K, ?).
	Opened by ? when no text box has focus; Esc closes (Dialog).
	Keep this list in step with the handlers in +layout.svelte and the screens.
-->
<script lang="ts">
	import Dialog from '../Dialog.svelte';
	import KeyHint from '../ui/KeyHint.svelte';
	import { overlays } from './overlays.svelte.ts';

	type Row = { keys: string[]; what: string };
	const GROUPS: { title: string; rows: Row[] }[] = [
		{
			title: 'Anywhere',
			rows: [
				{ keys: ['Ctrl', '1'], what: 'Scan' },
				{ keys: ['Ctrl', '2'], what: 'Library' },
				{ keys: ['Ctrl', '3'], what: 'People' },
				{ keys: ['Ctrl', '4'], what: 'Settings' },
				// Mod = Ctrl on Windows and Linux, ⌘ on macOS (KeyHint draws it).
				{ keys: ['Mod', 'K'], what: 'Search or run a command (the palette)' },
				{ keys: ['Ctrl', 'F'], what: 'Focus the filter of the list on screen' },
				{ keys: ['?'], what: 'This list of keys' },
				{ keys: ['Esc'], what: 'Close a dialog or a details panel' }
			]
		},
		{
			title: 'Scan',
			rows: [{ keys: ['Esc'], what: 'Stop the running scan' }]
		},
		{
			title: 'Library, a username record and a person',
			rows: [
				{ keys: ['Delete'], what: 'Delete the selected username, or the open person (asks first)' },
				{ keys: ['Ctrl', '←'], what: 'Previous section of the record' },
				{ keys: ['Ctrl', '→'], what: 'Next section of the record' },
				{ keys: ['Ctrl', 'R'], what: 'Reload the record' },
				{ keys: ['B'], what: 'Build or rebuild the profile' },
				{ keys: ['Ctrl', 'E'], what: 'Export the record as JSON' },
				{ keys: ['F'], what: 'Toggle found only (Accounts)' },
				{ keys: ['Space'], what: 'Open the selected account’s details (Accounts)' },
				{ keys: ['S'], what: 'All sources (Profile)' },
				{ keys: ['V'], what: 'Notes about how the profile was built (Profile)' },
				{ keys: ['T'], what: 'The selected account is theirs (Evidence)' },
				{ keys: ['U'], what: 'Unsure whose the selected account is (Evidence)' },
				{ keys: ['N'], what: 'The selected account is not them (Evidence)' },
				{ keys: ['A'], what: 'Back to the automatic decision (Evidence)' }
			]
		},
		{
			title: 'Command palette',
			rows: [
				{ keys: ['↑', '↓'], what: 'Move through the results' },
				{ keys: ['Home', 'End'], what: 'First or last result' },
				{ keys: ['Enter'], what: 'Run the selected result' },
				{ keys: ['Esc'], what: 'Close the palette' }
			]
		},
		{
			title: 'Lists',
			rows: [
				{ keys: ['↑', '↓'], what: 'Move the selection' },
				{ keys: ['Enter'], what: 'Open the selected row' }
			]
		}
	];
</script>

<Dialog open={overlays.open === 'keys'} title="Keyboard shortcuts" onClose={() => overlays.close()} wide>
	<div class="groups">
		{#each GROUPS as group (group.title)}
			<section>
				<h2>{group.title}</h2>
				<dl>
					{#each group.rows as row, i (i)}
						<div class="row">
							<dt><KeyHint keys={row.keys} /></dt>
							<dd>{row.what}</dd>
						</div>
					{/each}
				</dl>
			</section>
		{/each}
		<p class="note">Single-letter keys and ? work only when no text box has focus.</p>
	</div>
</Dialog>

<style>
	.groups {
		display: grid;
		gap: var(--s-4);
	}
	section {
		display: grid;
		gap: var(--s-2);
	}
	dl {
		margin: 0;
		display: grid;
		gap: var(--s-1);
	}
	.row {
		display: grid;
		grid-template-columns: 7rem 1fr;
		gap: var(--s-3);
		align-items: center;
	}
	dd {
		margin: 0;
	}
	.note {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
