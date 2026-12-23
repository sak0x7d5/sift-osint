<!--
  An account's verdict in a list, small: a person's outline when the user
  decided it, and the word when it is not simply theirs. Nothing for an
  automatic "Theirs", which is what a list is full of. `icon`: the outline
  alone, where there is no room for the word.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import { stateLabel, type Verdict } from '#lib/corrections.ts';

	let { verdict, icon = false }: { verdict: Verdict; icon?: boolean } = $props();
</script>

{#if verdict.state !== null && (verdict.yours || verdict.state !== 'theirs')}
	<span class="mark" class:yours={verdict.yours}
		>{#if verdict.yours}<Icon name="user" /><span class="visually-hidden">Your decision:</span>{/if}<span class:visually-hidden={icon}>{stateLabel(verdict.state)}</span></span
	>
{/if}

<style>
	.mark {
		display: inline-flex;
		align-items: center;
		gap: 0.2rem;
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1.2 var(--font-sans);
		white-space: nowrap;
	}
	.yours {
		color: var(--primary);
	}
</style>
