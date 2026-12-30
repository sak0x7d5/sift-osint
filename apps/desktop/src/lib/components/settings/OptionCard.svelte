<!--
	One card of a "pick one" setting: how pages are fetched, where the AI runs.
	A native radio underneath, so arrow keys and screen readers work; checked =
	primary outline and tint, amber with `caution`. Icon, name, an optional tag,
	a sentence, and the facts people compare on one mono line at the foot. Put
	the cards in an element with role="radiogroup" and class "option-cards".
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';

	type Props = {
		name: string;
		value: string;
		checked: boolean;
		disabled?: boolean;
		caution?: boolean;
		icon: IconName;
		title: string;
		tag?: Snippet;
		children: Snippet;
		facts: readonly { key: string; value: string }[];
		onChoose: () => void;
	};
	let { name, value, checked, disabled = false, caution = false, icon, title, tag, children, facts, onChoose }: Props = $props();
</script>

<label class="opt" class:caution>
	<input type="radio" {name} {value} {checked} {disabled} onchange={onChoose} />
	<span class="opt-body">
		<span class="opt-h"><span class="i"><Icon name={icon} /></span><b>{title}</b>{#if tag}{@render tag()}{/if}</span>
		<span class="opt-d">{@render children()}</span>
		<span class="kv">{#each facts as fact (fact.key)}<span>{fact.key} <b>{fact.value}</b></span>{/each}</span>
	</span>
</label>

<style>
	.opt {
		position: relative;
		display: block;
		cursor: pointer;
		min-width: 0;
	}
	.opt input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.opt-body {
		display: flex;
		flex-direction: column;
		gap: 0.55rem;
		height: 100%;
		padding: var(--s-3) var(--s-4);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		background: var(--bg);
		transition:
			border-color var(--m-fast) var(--ease),
			background-color var(--m-fast) var(--ease);
	}
	.opt:hover .opt-body {
		border-color: color-mix(in srgb, var(--primary) 55%, var(--line-strong));
	}
	.opt input:focus-visible + .opt-body {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.opt input:checked + .opt-body {
		border-color: var(--primary);
		background: var(--tint-accent);
		box-shadow: inset 0 0 0 1px var(--primary);
	}
	.opt.caution input:checked + .opt-body {
		border-color: var(--caution);
		background: var(--tint-caution);
		box-shadow: inset 0 0 0 1px var(--caution);
	}
	.opt input:disabled + .opt-body {
		cursor: not-allowed;
		opacity: 0.7;
	}
	.opt-h {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		flex-wrap: wrap;
	}
	.opt-h b {
		font-weight: 600;
		color: var(--ink-1);
	}
	.opt-h :global(.tag) {
		margin-left: auto;
	}
	.i {
		display: inline-flex;
		color: var(--ink-2);
	}
	.opt input:checked + .opt-body .i {
		color: var(--primary);
	}
	.opt.caution input:checked + .opt-body .i {
		color: var(--caution);
	}
	.opt-d {
		color: var(--ink-2);
		font-size: var(--t-dense);
		line-height: 1.45;
	}
	.opt-d :global(.link) {
		font-size: inherit;
	}
	.kv {
		margin-top: auto;
		display: flex;
		flex-wrap: wrap;
		gap: 0.2rem 0.9rem;
		font: 400 0.6875rem / 1.5 var(--font-mono);
		letter-spacing: 0.04em;
		color: var(--ink-2);
	}
	.kv b {
		color: var(--ink-1);
		font-weight: 500;
	}
</style>
