<!--
	The run's five steps (TAURI_UI_DESIGN.md 7.3): browser, model, sites,
	analysis, profile, each with its state and duration. Flat: a coloured top
	rule per step (found when done, primary while running, dashed when
	skipped), the state word always beside its icon, never colour alone.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import type { StepTone, TimelineStep } from './scan';

	let { steps }: { steps: readonly TimelineStep[] } = $props();

	const ICON: Record<StepTone, IconName> = { done: 'check', now: 'play', wait: 'clock', skip: 'minus', fail: 'x' };
</script>

<ol class="tl" aria-label="Timeline">
	{#each steps as step (step.key)}
		<li data-tone={step.tone}>
			<span class="label">{step.label}</span>
			<span class="state"><Icon name={ICON[step.tone]} />{step.state}</span>
			{#if step.detail}<span class="dur">{step.detail}</span>{/if}
		</li>
	{/each}
</ol>

<style>
	.tl {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr));
		gap: var(--s-2) var(--s-4);
	}
	li {
		border-top: 2px solid var(--line-strong);
		padding-top: var(--s-2);
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
		min-width: 0;
	}
	li[data-tone='done'] {
		border-top-color: var(--st-found);
	}
	li[data-tone='now'] {
		border-top-color: var(--primary);
	}
	li[data-tone='skip'] {
		border-top-style: dashed;
	}
	li[data-tone='fail'] {
		border-top-color: var(--danger);
	}
	.state {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		font: 500 0.75rem / 1.2 var(--font-mono);
		letter-spacing: 0.04em;
		text-transform: uppercase;
	}
	.state :global(.icon) {
		width: 14px;
		height: 14px;
		color: var(--ink-3);
	}
	li[data-tone='done'] .state :global(.icon) {
		color: var(--st-found);
	}
	li[data-tone='now'] .state :global(.icon) {
		color: var(--primary);
	}
	li[data-tone='fail'] .state :global(.icon) {
		color: var(--danger);
	}
	.dur {
		font: 400 var(--t-meta) / 1.3 var(--font-mono);
		color: var(--ink-2);
	}
</style>
