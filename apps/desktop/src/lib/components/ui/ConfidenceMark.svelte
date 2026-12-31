<!--
	ConfidenceMark (TAURI_UI_DESIGN.md 11.3): CONFIDENT in a solid box, UNSURE
	in a dashed one, NOT CHECKED in a quiet one (no known fact to check
	against), square mono caps. The word is the signal; the border style
	is the second cue, colour the third.
-->
<script lang="ts">
	import type { FactLevel } from '#lib/library.ts';

	const WORD: Record<FactLevel, string> = { confident: 'Confident', unsure: 'Unsure', unchecked: 'Not checked' };
	let { level }: { level: FactLevel } = $props();
</script>

<span class="conf" class:unsure={level === 'unsure'} class:unchecked={level === 'unchecked'}>{WORD[level]}</span>

<style>
	.conf {
		display: inline-flex;
		align-items: center;
		font: 600 0.625rem / 1 var(--font-mono);
		letter-spacing: 0.14em;
		text-transform: uppercase;
		padding: 0.3rem 0.4rem;
		border: 1px solid color-mix(in srgb, var(--st-found) 50%, var(--bg));
		border-radius: var(--r-1);
		color: var(--st-found);
		white-space: nowrap;
	}
	.unsure {
		color: var(--caution);
		border-style: dashed;
		border-color: color-mix(in srgb, var(--caution) 55%, var(--bg));
	}
	.unchecked {
		color: var(--ink-1);
		border-color: var(--line-strong);
	}
</style>
