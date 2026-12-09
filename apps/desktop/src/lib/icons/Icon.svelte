<!--
	One icon from the committed set in paths.ts (Lucide subset + status glyphs).
	Decorative by default (aria-hidden). Pass `label` only when the icon is the
	sole content of something and must be announced; an icon-only BUTTON still
	takes its own aria-label instead, and leaves this decorative.
	Colour is currentColor, so the icon takes the text colour of its parent.
-->
<script lang="ts">
	import { iconParts, type IconName } from './paths';

	let { name, size = 16, label }: { name: IconName; size?: 16 | 20; label?: string } = $props();

	const parts = $derived(iconParts(name));
</script>

{#if label}
	<svg class="icon" width={size} height={size} viewBox="0 0 24 24" role="img" aria-label={label} focusable="false">
		{#each parts as part, i (i)}
			<path d={part.d} class:fill={part.fill === true} class:dash={part.dash === true} />
		{/each}
	</svg>
{:else}
	<svg class="icon" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true" focusable="false">
		{#each parts as part, i (i)}
			<path d={part.d} class:fill={part.fill === true} class:dash={part.dash === true} />
		{/each}
	</svg>
{/if}

<style>
	.icon {
		flex: none;
		display: inline-block;
		vertical-align: middle;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.75;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.fill {
		fill: currentColor;
		stroke: none;
	}
	.dash {
		stroke-dasharray: 3 2.4;
		stroke-linecap: butt;
	}
</style>
