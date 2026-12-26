<!--
  One decision with the choice that holds pressed. A decision of the user's is
  filled in and says so, with the way back to the automatic one; an automatic
  decision is only outlined, so the two are told apart at a glance. Whose an
  account is and how strong a fact is are both asked with it.
-->
<script lang="ts" generics="Id extends string">
	import Icon from '#lib/icons/Icon.svelte';

	type Props = {
		/** The question, for a screen reader. */
		label: string;
		options: readonly { id: Id; label: string; key?: string }[];
		/** null: nothing is decided. */
		value: Id | null;
		/** Asks the question on a line of its own, which also says who decided. */
		caption?: string;
		/** The user decided it. */
		yours: boolean;
		/** Beside an automatic decision: what it rests on. */
		by: string;
		/** What going back leads to. */
		back?: string | null;
		/** The key that goes back; with it the options show their keys too (the
		 * screen handles them). */
		backKey?: string;
		onPick: (id: Id | null) => void;
	};

	let { label, caption, options, value, yours, by, back = null, backKey, onPick }: Props = $props();
</script>

{#snippet who()}
	{#if yours}
		<span class="by yours"><Icon name="user" />Your decision</span>
	{:else}
		<span class="by">{by}</span>
	{/if}
{/snippet}

{#if caption}<div class="cap"><span class="by">{caption}</span>{@render who()}</div>{/if}
<div class="who">
	<div class="seg" role="group" aria-label={label}>
		{#each options as option (option.id)}
			<button
				type="button"
				class="sm"
				class:yours
				aria-pressed={value === option.id}
				aria-keyshortcuts={backKey ? option.key : undefined}
				onclick={() => onPick(option.id)}
				>{option.label}{#if backKey && option.key}<kbd aria-hidden="true">{option.key}</kbd>{/if}</button
			>
		{/each}
	</div>
	{#if !caption}{@render who()}{/if}
	{#if yours}
		<button type="button" class="ghost sm" aria-keyshortcuts={backKey} onclick={() => onPick(null)}
			><Icon name="rotate-ccw" />Back to automatic{back ? ` (${back})` : ''}{#if backKey}<kbd aria-hidden="true">{backKey}</kbd>{/if}</button
		>
	{/if}
</div>

<style>
	.who {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-3);
	}
	.cap {
		display: flex;
		justify-content: space-between;
		gap: var(--s-2);
		margin-bottom: var(--s-1);
	}
	.seg {
		display: inline-flex;
	}
	.seg button {
		position: relative;
		margin-left: -1px;
		border-radius: 0;
		background: var(--raise-1);
		color: var(--ink-2);
	}
	.seg button:first-child {
		margin-left: 0;
		border-radius: var(--r-1) 0 0 var(--r-1);
	}
	.seg button:last-child {
		border-radius: 0 var(--r-1) var(--r-1) 0;
	}
	.seg button:hover {
		z-index: 2;
		color: var(--ink-1);
	}
	.seg button:focus-visible {
		z-index: 3;
	}
	.seg button[aria-pressed='true'] {
		z-index: 1;
		border: 1px dashed var(--ink-2);
		color: var(--ink-1);
	}
	.seg button.yours[aria-pressed='true'] {
		border: 1px solid var(--primary);
		background: var(--tint-accent);
		font-weight: 600;
	}
	.by {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.by.yours {
		color: var(--primary);
	}
</style>
