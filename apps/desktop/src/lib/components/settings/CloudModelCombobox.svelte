<!--
	The hosted model field (Settings → AI model): a text field that is
	also a combobox over the models the provider lists, the same pattern as
	the username prompt. Focus or ↓ opens the list; typing narrows it; ↑/↓ +
	Enter picks one; Esc closes. Free text always works: a name that is not
	in the list (or no list at all) is saved as typed. Each option shows the
	model's name and id, "Recommended", and on OpenRouter whether it is free
	or what it costs. Model names come from the provider: text only.
-->
<script lang="ts">
	import type { CloudModelListing } from '#lib/api/types.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { MAX_OPTIONS, contextLabel, priceLabel, visibleModels } from '#lib/ai/model-picker.ts';

	type Props = {
		value: string;
		provider: string;
		/** Null: no list (no key yet, failed, or still loading). */
		listings: readonly CloudModelListing[] | null;
		recommended: string | null;
		freeOnly: boolean;
		/** The input's id, as the domId(prefix, n) parts the owner's label
		 * points at; the owner renders the label. */
		inputId: { prefix: string; n: number };
		/** The element describing the field, as domId(prefix, n) parts. */
		describedBy?: { prefix: string; n: number };
		disabled?: boolean;
	};

	let { value = $bindable(), provider, listings, recommended, freeOnly, inputId, describedBy, disabled = false }: Props = $props();

	const prefix = uniquePrefix('cloud-model');
	let open = $state(false);
	let sel = $state(-1);

	const matches = $derived(listings ? visibleModels(listings, { provider, query: value, freeOnly, recommended }) : []);
	const options = $derived(matches.slice(0, MAX_OPTIONS));
	const hasList = $derived(listings !== null && listings.length > 0);

	function show() {
		if (disabled || !hasList) return;
		open = true;
	}
	function hide() {
		open = false;
		sel = -1;
	}
	function pick(l: CloudModelListing) {
		value = l.id;
		hide();
	}

	function onKeydown(event: KeyboardEvent) {
		if (event.key === 'ArrowDown') {
			event.preventDefault();
			show();
			sel = Math.min(sel + 1, options.length - 1);
		} else if (event.key === 'ArrowUp') {
			event.preventDefault();
			sel = Math.max(sel - 1, -1);
		} else if (event.key === 'Enter') {
			const l = open && sel >= 0 ? options[sel] : undefined;
			event.preventDefault(); // never submits anything: the page saves with its own button
			if (l) pick(l);
			else hide();
		} else if (event.key === 'Escape' && open) {
			event.preventDefault();
			event.stopPropagation();
			hide();
		}
	}
</script>

<div class="combo">
	<input
		id={domId(inputId.prefix, inputId.n)}
		type="text"
		role="combobox"
		aria-expanded={open}
		aria-controls={domId(prefix, 0)}
		aria-autocomplete="list"
		aria-activedescendant={open && sel >= 0 ? domId(prefix, 1, sel) : undefined}
		aria-describedby={describedBy ? domId(describedBy.prefix, describedBy.n) : undefined}
		spellcheck="false"
		autocomplete="off"
		placeholder={hasList ? 'Type to search, or ↓ for the list' : 'Model name'}
		bind:value
		{disabled}
		onfocus={show}
		oninput={() => {
			sel = -1;
			show();
		}}
		onblur={hide}
		onkeydown={onKeydown}
	/>
	{#if hasList}<span class="chev"><Icon name="chevron-down" /></span>{/if}
	<div class="pop" hidden={!open}>
		<ul id={domId(prefix, 0)} role="listbox" aria-label="Models">
			{#each options as l, i (l.id)}
				{@const price = priceLabel(l)}
				{@const ctx = contextLabel(l)}
				<li
					id={domId(prefix, 1, i)}
					role="option"
					aria-selected={i === sel}
					onmousedown={(event) => {
						event.preventDefault();
						pick(l);
					}}
				>
					<span class="name wrap-anywhere">{l.display_name}</span>
					<span class="tags">
						{#if l.id === recommended}<span class="tag rec">Recommended</span>{/if}
						{#if price}<span class="tag" class:free={l.free}>{price}</span>{/if}
					</span>
					<span class="id mono wrap-anywhere">{l.id}{ctx ? ` · ${ctx}` : ''}</span>
				</li>
			{/each}
		</ul>
		{#if options.length === 0}
			<p class="none">No listed model matches. What you typed is used as the model name.</p>
		{:else if matches.length > options.length}
			<p class="none">Showing {options.length} of {matches.length}. Type to narrow the list.</p>
		{/if}
	</div>
</div>

<style>
	.combo {
		position: relative;
		min-width: 0;
	}
	input {
		width: 100%;
		padding-right: 2rem;
	}
	.chev {
		position: absolute;
		right: var(--s-2);
		top: 50%;
		display: inline-flex;
		transform: translateY(-50%);
		color: var(--ink-2);
		pointer-events: none;
	}
	.pop {
		position: absolute;
		left: 0;
		right: 0;
		top: calc(100% + 4px);
		z-index: 25;
		max-height: 22rem;
		overflow-y: auto;
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		box-shadow: var(--shadow);
		padding: var(--s-2);
	}
	.pop[hidden] {
		display: none;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 0.15rem var(--s-3);
		align-items: center;
		padding: 0.35rem 0.5rem;
		border-radius: var(--r-1);
		cursor: pointer;
	}
	li:hover,
	li[aria-selected='true'] {
		background: var(--tint-accent);
	}
	li[aria-selected='true'] {
		box-shadow: inset 2px 0 0 var(--primary);
	}
	.name {
		color: var(--ink-1);
		font-weight: 500;
	}
	.id {
		grid-column: 1 / -1;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.tags {
		display: flex;
		gap: var(--s-1);
		flex-wrap: wrap;
		justify-content: flex-end;
	}
	.tag {
		font: 500 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
		border: 1px solid var(--line);
		border-radius: var(--r-1);
		padding: 0 0.3rem;
		white-space: nowrap;
	}
	.tag.free {
		color: var(--st-found);
	}
	.tag.rec {
		color: var(--primary);
		border-color: var(--primary);
	}
	.none {
		margin: 0;
		padding: 0.5rem;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
