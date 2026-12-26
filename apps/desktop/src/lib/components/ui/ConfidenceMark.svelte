<!--
	ConfidenceMark (TAURI_UI_DESIGN.md 11.3), square mono caps: an account's
	facts are CONFIDENT or UNSURE while a profile is built, and a single fact is
	STRONG, WEAK or HIDDEN. What holds has a solid box, what may not a dashed
	one, what is left out a dotted grey one. The word is the signal; the border
	style is the second cue, colour the third.
-->
<script lang="ts">
	let { level }: { level: 'confident' | 'unsure' | 'strong' | 'weak' | 'hidden' } = $props();
	const WORDS = { confident: 'Confident', unsure: 'Unsure', strong: 'Strong', weak: 'Weak', hidden: 'Hidden' };
</script>

<span class="conf" class:unsure={level === 'unsure' || level === 'weak'} class:hidden={level === 'hidden'}>{WORDS[level]}</span>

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
	.hidden {
		color: var(--ink-2);
		border-style: dotted;
		border-color: var(--line-strong);
	}
	.unsure {
		color: var(--caution);
		border-style: dashed;
		border-color: color-mix(in srgb, var(--caution) 55%, var(--bg));
	}
</style>
