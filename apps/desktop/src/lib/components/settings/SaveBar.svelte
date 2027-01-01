<!--
	The shared save bar (TAURI_UI_DESIGN.md 7.4): sticky at the bottom of the
	settings panel, shown only while something is changed. "3 unsaved changes"
	· Revert · Save (Ctrl+S). `note` is the honest line when Save cannot
	write the file in this build.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import KeyHint from '#lib/components/ui/KeyHint.svelte';
	import { unsavedLabel } from '#lib/settings.ts';

	type Props = {
		count: number;
		saving?: boolean;
		blocked?: string | null;
		note?: string | null;
		onRevert: () => void;
		onSave: () => void;
	};

	let { count, saving = false, blocked = null, note = null, onRevert, onSave }: Props = $props();
</script>

<div class="savebar" role="region" aria-label="Unsaved changes">
	<span class="msg"><span class="i"><Icon name="alert-triangle" /></span>{unsavedLabel(count)}</span>
	{#if blocked}<span class="why">{blocked}</span>{:else if note}<span class="why">{note}</span>{/if}
	<span class="spacer"></span>
	<button type="button" onclick={onRevert} disabled={saving}>Revert</button>
	<button type="button" class="primary" onclick={onSave} disabled={saving || blocked !== null}>
		Save <KeyHint keys={['Mod', 'S']} />
	</button>
</div>

<style>
	.savebar {
		position: sticky;
		bottom: 0;
		/* Covers the strip of page between the bar and the window's edge. */
		box-shadow: 0 var(--s-5) 0 var(--bg);
		z-index: 5;
		display: flex;
		align-items: center;
		gap: var(--s-3);
		flex-wrap: wrap;
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		border-top-color: var(--primary);
		padding: var(--s-3) var(--s-4);
	}
	.msg {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		font-weight: 500;
	}
	.i {
		display: inline-flex;
		color: var(--caution);
	}
	.why {
		color: var(--ink-2);
		font-size: var(--t-meta);
		min-width: 0;
	}
	.spacer {
		flex: 1;
	}
	.primary :global(kbd) {
		background: transparent;
		color: inherit;
		border-color: color-mix(in srgb, var(--on-primary) 40%, transparent);
	}
</style>
