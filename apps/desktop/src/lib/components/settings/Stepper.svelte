<!--
	A vertical stepper (TAURI_UI_DESIGN.md 7.6): a mono number box per step
	(check when done, ! on an error, tinted when current), the title, a
	one-line summary, and the current step's body. `aria-current="step"` on
	the current step; each title carries a hidden "Step n: ". A step with
	`open` shows its body even while it is not current (controls that belong
	to it, shown disabled with their reason, rather than moved to another step).
-->
<script lang="ts" module>
	export type StepState = 'done' | 'current' | 'error' | 'pending';
	export type Step = { title: string; summary: string; state: StepState; open?: boolean };
</script>

<script lang="ts">
	import type { Snippet } from 'svelte';

	type Props = { steps: readonly Step[]; label: string; body?: Snippet<[number]> };
	let { steps, label, body }: Props = $props();
</script>

<ol class="stepper" aria-label={label}>
	{#each steps as step, i (i)}
		<li
			class="stp"
			class:done={step.state === 'done'}
			class:cur={step.state === 'current'}
			class:err={step.state === 'error'}
			class:pend={step.state === 'pending'}
			aria-current={step.state === 'current' || step.state === 'error' ? 'step' : undefined}
		>
			<span class="dot" aria-hidden="true">{String(i + 1).padStart(2, '0')}</span>
			<div class="sb">
				<h3>
					<span class="visually-hidden">Step {i + 1}: </span>{step.title}{#if step.state === 'done'}<span class="visually-hidden">
							(done)</span
						>{/if}
				</h3>
				<p class="sum wrap-anywhere">{step.summary}</p>
				{#if body && (step.state === 'current' || step.state === 'error' || step.open)}{@render body(i)}{/if}
			</div>
		</li>
	{/each}
</ol>

<style>
	.stepper {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		max-width: 52rem;
	}
	.stp {
		display: grid;
		grid-template-columns: 3rem minmax(0, 1fr);
		gap: var(--s-3);
		position: relative;
		padding-bottom: var(--s-5);
	}
	.stp:last-child {
		padding-bottom: 0;
	}
	.stp::before {
		content: '';
		position: absolute;
		left: calc(1.5rem - 1px);
		top: 2.25rem;
		bottom: 0.25rem;
		width: 2px;
		background: var(--line);
	}
	.stp:last-child::before {
		display: none;
	}
	.dot {
		width: 3rem;
		height: 2rem;
		border-radius: var(--r-1);
		display: grid;
		grid-auto-flow: column;
		gap: 0.25rem;
		place-items: center;
		justify-content: center;
		border: 1px solid var(--line-strong);
		color: var(--ink-3);
		font: 500 var(--t-meta) / 1 var(--font-mono);
		letter-spacing: 0.08em;
		background: var(--bg);
	}
	.done .dot::after {
		content: '\2713';
	}
	.err .dot::after {
		content: '!';
	}
	.done .dot {
		border-color: var(--st-found);
		color: var(--st-found);
	}
	.cur .dot {
		border-color: var(--primary);
		color: var(--primary);
		background: var(--tint-accent);
	}
	.err .dot {
		border-color: var(--danger);
		color: var(--danger);
	}
	.sb {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		padding-top: 0.3rem;
	}
	h3 {
		font: 600 var(--t-title) / 1.3 var(--font-sans);
	}
	.pend h3,
	.pend .sum {
		color: var(--ink-3);
	}
	.sum {
		margin: 0;
		color: var(--ink-2);
	}
</style>
