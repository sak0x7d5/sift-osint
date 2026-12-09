<!-- Test fixture: a Tooltip around a button, wired the documented way. -->
<script lang="ts">
	import { domId } from '#lib/dom.ts';
	import Tooltip from '../Tooltip.svelte';

	let { text, label }: { text: string; label: string } = $props();
</script>

<Tooltip {text}>
	{#snippet children(tip)}
		<button type="button" aria-describedby={domId(tip, 0)}>{label}</button>
	{/snippet}
</Tooltip>
