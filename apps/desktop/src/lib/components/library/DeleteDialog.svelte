<!--
  "Delete <username>?" (TAURI_UI_DESIGN.md 7.10, library.html's delete
  state). Lists what goes, counted from the stored record: the saved site
  results with the found accounts among them, the pages facts were read from,
  the profile. "Keep it" has the focus, so Enter or Esc keeps the record;
  deleting takes a deliberate move to the red Delete on the right.
  Presentational: the caller deletes.
-->
<script lang="ts">
	import Dialog from '../Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import { plural } from '#lib/format.ts';
	import type { KnownRecord } from '#lib/library.ts';

	type Props = {
		/** null = closed. */
		record: KnownRecord | null;
		busy?: boolean;
		onKeep: () => void;
		onDelete: () => void;
	};

	let { record, busy = false, onKeep, onDelete }: Props = $props();

	const pages = $derived(record ? record.extraction_models.reduce((sum, row) => sum + row.count, 0) : 0);
	const hasProfile = $derived(record !== null && (record.profile !== null || record.profile_unreadable));
</script>

<Dialog open={record !== null} title={record ? `Delete ${record.username}?` : 'Delete'} onClose={onKeep} initialFocus=".keep">
	{#if record}
		<div class="stack">
			<p class="ink2">This removes everything stored for this username:</p>
			<ul class="rm">
				<li>
					the {plural(record.sites_checked, 'saved site result')}{#if record.accounts_found > 0}, including the {plural(record.accounts_found, 'found account')}{/if}
				</li>
				{#if pages > 0}<li>the facts read from {plural(pages, 'page')}</li>{/if}
				{#if hasProfile}<li>the profile built from them</li>{/if}
			</ul>
			<p class="ink2">Nothing on the sites themselves changes. You can scan the username again later.</p>
		</div>
	{/if}
	{#snippet actions()}
		<button type="button" class="keep" onclick={onKeep} disabled={busy}>Keep it</button>
		<button type="button" class="danger solid" onclick={onDelete} disabled={busy} aria-busy={busy}>
			<Icon name="trash" />{busy ? 'Deleting…' : 'Delete'}
		</button>
	{/snippet}
</Dialog>

<style>
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
	}
	.ink2 {
		color: var(--ink-2);
		margin: 0;
	}
	.rm {
		margin: 0;
		padding-left: var(--s-5);
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	.solid {
		background: var(--danger);
		border-color: var(--danger);
		color: var(--bg);
		font-weight: 600;
	}
	.solid:hover:not(:disabled) {
		background: color-mix(in srgb, var(--danger) 86%, var(--fg));
	}
</style>
