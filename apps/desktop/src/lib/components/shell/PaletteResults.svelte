<!--
	The palette's result list (TAURI_UI_DESIGN.md 7.8): a listbox of grouped
	options, driven from the palette's input through aria-activedescendant
	(the options themselves are never Tab stops). Presentational: sections in,
	`onPick` / `onActive` out. Labels and metas can be usernames, so they are
	plain interpolated text; option ids come from domId(), never from data.
	A disabled command stays listed, aria-disabled, with its reason in the row.
-->
<script lang="ts">
	import { domId } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import KeyHint from '../ui/KeyHint.svelte';
	import type { PaletteItem, PaletteSection } from '#lib/palette.ts';

	type Props = {
		sections: PaletteSection[];
		/** Index into the flattened rows; -1 = none. */
		active: number;
		/** Prefix for the listbox (`domId(prefix, 0)`), group labels and options. */
		prefix: string;
		/** A quiet line under the usernames ("2 more usernames: type to find one"). */
		usernamesNote?: string;
		/** Shown instead of the usernames while they load or could not be read. */
		usernamesStatus?: string;
		onPick: (item: PaletteItem) => void;
		onActive: (index: number) => void;
	};

	let { sections, active, prefix, usernamesNote, usernamesStatus, onPick, onActive }: Props = $props();

	/** Each section's first flat index, so an option knows its own. */
	const offsets = $derived.by(() => {
		const out: number[] = [];
		let n = 0;
		for (const section of sections) {
			out.push(n);
			n += section.items.length;
		}
		return out;
	});

	let list: HTMLDivElement | undefined = $state();

	// Keep the active option in view as the keys move it.
	$effect(() => {
		if (!list || active < 0) return;
		const el = list.querySelector<HTMLElement>(`[data-index="${String(Math.trunc(active))}"]`);
		el?.scrollIntoView?.({ block: 'nearest' });
	});
</script>

<div class="list" role="listbox" id={domId(prefix, 0)} aria-label="Results" bind:this={list}>
	{#if usernamesStatus && !sections.some((s) => s.group === 'usernames')}
		<p class="status" role="presentation">{usernamesStatus}</p>
	{/if}
	{#each sections as section, s (section.group)}
		<div class="group" role="group" aria-labelledby={domId(prefix, 1, s)}>
			<div class="label" id={domId(prefix, 1, s)} role="presentation">{section.label}</div>
			{#each section.items as item, i (item.key)}
				{@const index = (offsets[s] ?? 0) + i}
				<div
					class="opt"
					role="option"
					tabindex="-1"
					id={domId(prefix, 2, index)}
					data-index={index}
					aria-selected={index === active}
					aria-disabled={item.disabled ? 'true' : undefined}
					onmousedown={(event) => event.preventDefault()}
					onmousemove={() => {
						if (index !== active) onActive(index);
					}}
					onclick={() => onPick(item)}
					onkeydown={(event) => {
						if (event.key === 'Enter') onPick(item);
					}}
				>
					{#if item.identicon !== undefined}
						<Identicon username={item.identicon} size="sm" />
					{:else if item.icon}
						<span class="ic"><Icon name={item.icon} /></span>
					{/if}
					<span class="text">{item.label}</span>
					{#if item.disabled}
						<span class="meta why">{item.disabled}</span>
					{:else if item.meta}
						<span class="meta">{item.meta}</span>
					{/if}
					{#if item.keys}<span class="keys"><KeyHint keys={item.keys} /></span>{/if}
				</div>
			{/each}
			{#if section.group === 'usernames' && usernamesNote}
				<p class="note" role="presentation">{usernamesNote}</p>
			{/if}
		</div>
	{/each}
</div>

<style>
	.list {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		max-height: 22rem;
		overflow: auto;
		margin: 0 calc(-1 * var(--s-2));
		padding: 0 var(--s-2);
	}
	.group {
		display: flex;
		flex-direction: column;
	}
	.label {
		padding: var(--s-2) var(--s-2) var(--s-1);
		font: 500 var(--t-label) / 1.2 var(--font-mono);
		letter-spacing: 0.14em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.opt {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		min-height: 2.25rem;
		padding: 0 var(--s-2);
		border-radius: var(--r-1);
		color: var(--ink-1);
		cursor: pointer;
		min-width: 0;
	}
	.opt[aria-selected='true'] {
		background: var(--tint-accent);
		box-shadow: inset 2px 0 0 var(--primary);
	}
	.opt[aria-disabled='true'] {
		cursor: default;
	}
	.opt[aria-disabled='true'] .text,
	.opt[aria-disabled='true'] .ic {
		color: var(--ink-2);
	}
	.ic {
		display: inline-flex;
		color: var(--ink-2);
		flex: none;
	}
	.text {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		flex: 0 1 auto;
	}
	.meta {
		margin-left: auto;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: 500 var(--t-meta) / 1.3 var(--font-mono);
		color: var(--ink-2);
		flex: 0 1 auto;
		text-align: right;
	}
	.opt[aria-selected='true'] .why {
		white-space: normal;
	}
	.keys {
		flex: none;
		margin-left: auto;
	}
	.meta + .keys {
		margin-left: 0;
	}
	.note,
	.status {
		margin: 0;
		padding: var(--s-1) var(--s-2);
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
</style>
