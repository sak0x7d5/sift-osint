<!--
	The Scan screen's dialog for facts already known about the person, which
	separate people who share a username. Works on a copy: Done hands the list
	back, Esc / Cancel leaves the caller's list as it was.
-->
<script lang="ts">
	import Dialog from '#lib/components/Dialog.svelte';
	import KnownFacts from '#lib/components/KnownFacts.svelte';
	import type { AnchorInput } from '#lib/api/types.ts';

	type Props = {
		open: boolean;
		anchors: readonly AnchorInput[];
		/** What the list is for ("this scan"). */
		scope: string;
		onDone: (anchors: AnchorInput[]) => void;
		onCancel: () => void;
	};
	let { open, anchors, scope, onDone, onCancel }: Props = $props();

	let facts = $state<AnchorInput[]>([]);
	let known: { commit: () => AnchorInput[] | null } | undefined = $state();

	// A fresh copy each time the dialog opens.
	$effect(() => {
		if (open) facts = anchors.map((a) => ({ ...a }));
	});

	function done() {
		const next = known?.commit() ?? null;
		if (next) onDone(next.map((a) => ({ ...a })));
	}
</script>

<Dialog {open} title="What do you already know?" onClose={onCancel} wide initialFocus="input">
	<p class="meta">For {scope}. Every account found is checked against it, so that people who share the username are not mixed up.</p>
	<KnownFacts bind:this={known} {facts} onChange={(next) => (facts = next)} />
	{#snippet actions()}
		<button type="button" onclick={onCancel}>Cancel</button>
		<button type="button" class="primary" onclick={done}>Done</button>
	{/snippet}
</Dialog>

<style>
	.meta {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
