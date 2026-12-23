<!--
  Whose account is this? Theirs, Unsure or Not them, with the one that holds
  pressed. A decision of the user's is filled in and says so, with the way
  back to the automatic one; an automatic decision is only outlined, so the
  two are told apart at a glance. `keys` shows the single-letter keys (the
  screen handles them).
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { AccountState } from '#lib/api/types.ts';
	import { ACCOUNT_STATES, AUTOMATIC_KEY, stateLabel, type Verdict } from '#lib/corrections.ts';

	type Props = {
		site: string;
		verdict: Verdict;
		/** What an automatic decision rests on. */
		automatic?: string;
		keys?: boolean;
		onMark: (state: AccountState | null) => void;
	};

	let { site, verdict, automatic = 'Automatic', keys = false, onMark }: Props = $props();
</script>

<div class="who">
	<div class="seg" role="group" aria-label="Whose account is {site}?">
		{#each ACCOUNT_STATES as option (option.id)}
			<button
				type="button"
				class="sm"
				class:yours={verdict.yours}
				aria-pressed={verdict.state === option.id}
				aria-keyshortcuts={keys ? option.key : undefined}
				onclick={() => onMark(option.id)}
				>{option.label}{#if keys}<kbd aria-hidden="true">{option.key}</kbd>{/if}</button
			>
		{/each}
	</div>
	{#if verdict.yours}
		<span class="by yours"><Icon name="user" />Your decision</span>
		<button type="button" class="ghost sm" aria-keyshortcuts={keys ? AUTOMATIC_KEY : undefined} onclick={() => onMark(null)}
			><Icon name="rotate-ccw" />Back to automatic{verdict.automatic ? ` (${stateLabel(verdict.automatic)})` : ''}{#if keys}<kbd
					aria-hidden="true">{AUTOMATIC_KEY}</kbd
				>{/if}</button
		>
	{:else}
		<span class="by">{verdict.state === null ? 'Not judged yet' : automatic}</span>
	{/if}
</div>

<style>
	.who {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-3);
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
