<!--
  A list of facts, one row per field (FactCard): one box per level, solid for
  what can be relied on, dashed for UNSURE, so the level is never colour alone.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	let { unsure = false, children }: { unsure?: boolean; children: Snippet } = $props();
</script>

<div class="facts" class:unsure>{@render children()}</div>

<style>
	.facts {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		min-width: 0;
		container-type: inline-size;
	}
	.facts.unsure {
		background: transparent;
		border-style: dashed;
		border-color: color-mix(in srgb, var(--caution) 45%, var(--bg));
	}
	.facts > :global(.fact + .fact) {
		border-top: 1px solid var(--line);
	}
</style>
