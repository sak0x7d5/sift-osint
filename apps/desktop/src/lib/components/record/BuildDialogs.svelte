<!--
  The two dialogs a profile build can open, the same on a username's record
  and on a person: the anchors for the next build, and "Rebuild the profile?"
  (a rebuild replaces the stored one). State and actions live in BuildPage.
-->
<script lang="ts">
	import AnchorsDialog from '../AnchorsDialog.svelte';
	import Dialog from '../Dialog.svelte';
	import Callout from '../ui/Callout.svelte';
	import type { BuildPage } from '#lib/build.svelte.ts';
	import { plural } from '#lib/format.ts';

	let { build }: { build: BuildPage } = $props();
</script>

<AnchorsDialog
	open={build.anchorsOpen}
	anchors={build.anchors}
	scope="this profile"
	onDone={(next) => {
		build.anchors = next;
		build.anchorsOpen = false;
	}}
	onCancel={() => (build.anchorsOpen = false)}
/>

<Dialog open={build.confirmOpen} title="Rebuild the profile?" onClose={() => (build.confirmOpen = false)} initialFocus=".keep">
	<p class="lead">This replaces the stored profile.</p>
	<p class="meta">It is built again from the facts already saved, and from stored pages still waiting to be read. Nothing is fetched from the sites.</p>
	{#if build.storedAnchors > 0 && build.anchors.length === 0}
		<Callout
			tone="caution"
			title="The stored profile used anchors"
			text={`It was matched to ${plural(build.storedAnchors, 'anchor')}. None are set now, so the rebuilt profile will not separate people who share this name.`}
		/>
	{/if}
	{#snippet actions()}
		<button type="button" class="keep" onclick={() => (build.confirmOpen = false)}>Cancel</button>
		<button type="button" class="primary" onclick={() => build.run({ rebuild: true })}>Rebuild</button>
	{/snippet}
</Dialog>

<style>
	.lead {
		margin: 0;
		font-weight: 600;
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
