<!--
	"Play a recorded scan…" (TAURI_UI_DESIGN.md 7.3: the developer replay,
	out of the main flow). Replays a hand-written event file through the same
	reducer a live run uses. Nothing is fetched and nothing is saved.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { RECORDINGS, SPEEDS } from './recordings';
	import { replay } from './replay.svelte';

	const prefix = uniquePrefix('replay');
</script>

<Dialog open={replay.open} title="Play a recorded scan" onClose={() => replay.close()} initialFocus="select">
	<p class="ink2">
		A preview of how a run looks: a recorded event file replayed through the same code a real scan will use. Nothing is
		fetched and nothing is saved.
	</p>
	<div class="fields">
		<label for={domId(prefix, 0)} class="label">Recording</label>
		<select id={domId(prefix, 0)} bind:value={replay.recording}>
			{#each RECORDINGS as item (item.key)}
				<option value={item.key}>{item.label}</option>
			{/each}
		</select>
		<label for={domId(prefix, 1)} class="label">Speed</label>
		<select id={domId(prefix, 1)} bind:value={replay.speed}>
			{#each SPEEDS as item (item.value)}
				<option value={item.value}>{item.label}</option>
			{/each}
		</select>
	</div>
	{#snippet actions()}
		<button type="button" class="ghost" onclick={() => replay.close()}>Cancel</button>
		<button type="button" class="primary" onclick={() => replay.play()}><Icon name="play" />Play</button>
	{/snippet}
</Dialog>

<style>
	.ink2 {
		margin: 0 0 var(--s-3);
		color: var(--ink-2);
	}
	.fields {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--s-2) var(--s-3);
		align-items: center;
	}
</style>
