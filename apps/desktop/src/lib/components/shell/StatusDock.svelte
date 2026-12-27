<!--
	Status dock (TAURI_UI_DESIGN.md 7.0), at the bottom of the rail; replaces
	the old footer. Database / Browser / Model, each a button showing its OWN
	icon (database, globe, cpu) lit by state: glowing green when ready, amber
	for a cloud model, red when broken, greyed out when not set up, a soft
	pulse while checking. Expanded, the icon sits beside its name; collapsed,
	the icon alone. The detail (file name, browser version, model name) is not
	printed: it lives in the tooltip, which opens on hover and keyboard focus
	and is also the button's description, so the state never rests on colour.
	One source: app.status. Database reveals its folder; Browser and Model open
	their Settings pages. If the status cannot be read: "Status unavailable" +
	Retry. When a later version was found, one more item above the three opens
	the dialog about it.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import { revealPath } from '#lib/api/client.ts';
	import type { AppError } from '#lib/api/types.ts';
	import { domId } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { updates } from '#lib/updates.svelte.ts';
	import { toasts } from '../toasts.svelte.ts';
	import Tooltip from '../ui/Tooltip.svelte';
	import { dockItems, type DockItem } from './dock';

	let { collapsed = false }: { collapsed?: boolean } = $props();

	const items = $derived(dockItems(app.status));
	let retrying = $state(false);

	async function activate(item: DockItem) {
		if (item.id === 'browser') return void goto(to('/settings/browser'));
		if (item.id === 'model' && app.status?.ai.is_cloud) return void goto(to('/settings/cloud'));
		if (item.id === 'model') return void goto(to('/settings/model'));
		try {
			await revealPath('database');
		} catch (error) {
			const e = error as AppError;
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'warning', e.message, e.detail);
		}
	}

	async function retry() {
		retrying = true;
		await app.refreshStatus();
		retrying = false;
	}
</script>

<div class="dock" class:collapsed role="group" aria-label="Status">
	{#if updates.found}
		<Tooltip text={`sift-osint ${updates.found.latest} is out. Select to see how to get it.`} side="right">
			{#snippet children(tip)}
				<button
					type="button"
					class="item"
					data-light="ok"
					aria-label="New version"
					aria-describedby={domId(tip, 0)}
					onclick={() => (updates.open = true)}
				>
					<span class="glyph new"><Icon name="download" /></span>
					{#if !collapsed}<span class="k">New version</span>{/if}
				</button>
			{/snippet}
		</Tooltip>
	{/if}
	{#if app.statusError}
		<Tooltip text={app.statusError.message} side="right">
			{#snippet children(tip)}
				<button
					type="button"
					class="item"
					aria-describedby={domId(tip, 0)}
					aria-label={collapsed ? 'Status unavailable. Retry' : undefined}
					disabled={retrying}
					onclick={retry}
				>
					<span class="glyph" data-light="bad"><Icon name="octagon-alert" /></span>
					{#if !collapsed}
						<span class="k">Status unavailable</span>
						<span class="retry">Retry</span>
					{/if}
				</button>
			{/snippet}
		</Tooltip>
	{:else}
		{#each items as item (item.id)}
			<Tooltip text={item.sentence} side="right">
				{#snippet children(tip)}
					<button
						type="button"
						class="item"
						data-light={item.light}
						aria-label={item.key}
						aria-describedby={domId(tip, 0)}
						onclick={() => activate(item)}
					>
						<span class="glyph" data-light={item.light}><Icon name={item.icon} /></span>
						{#if !collapsed}
							<span class="k">{item.key}</span>
						{/if}
					</button>
				{/snippet}
			</Tooltip>
		{/each}
	{/if}
</div>

<style>
	.dock {
		margin-top: auto;
		display: flex;
		flex-direction: column;
		gap: 2px;
		border-top: 1px solid var(--line);
		padding-top: var(--s-2);
	}
	.dock > :global(.tt-anchor) {
		display: flex;
	}
	.item {
		flex: 1;
		justify-content: flex-start;
		gap: var(--s-2);
		min-width: 0;
		min-height: 1.75rem;
		padding: 0 var(--s-2);
		background: none;
		border: 0;
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1.2 var(--font-sans);
		text-align: left;
	}
	.item:hover:not(:disabled) {
		background: var(--raise-2);
	}
	.collapsed .item {
		justify-content: center;
		padding: 0;
	}
	.k {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: 500 0.625rem / 1 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	/* The name follows its light: full ink when on, faded with the icon when off. */
	.item[data-light='ok'] .k,
	.item[data-light='warn'] .k {
		color: var(--ink-1);
	}
	.item[data-light='off'] .k,
	.item[data-light='busy'] .k {
		color: var(--ink-3);
	}
	.retry {
		margin-left: auto;
		color: var(--primary);
		text-decoration: underline;
	}

	/* The icon is the light. */
	.glyph {
		flex: none;
		display: inline-flex;
		color: var(--ink-3);
		transition:
			color var(--m-fast) var(--ease),
			filter var(--m-fast) var(--ease),
			opacity var(--m-fast) var(--ease);
	}
	.glyph[data-light='ok'] {
		color: var(--st-found);
		filter: drop-shadow(0 0 2px color-mix(in srgb, var(--st-found) 80%, transparent))
			drop-shadow(0 0 6px color-mix(in srgb, var(--st-found) 45%, transparent));
	}
	.glyph[data-light='warn'] {
		color: var(--caution);
		filter: drop-shadow(0 0 2px color-mix(in srgb, var(--caution) 70%, transparent))
			drop-shadow(0 0 6px color-mix(in srgb, var(--caution) 35%, transparent));
	}
	.glyph.new {
		color: var(--primary);
	}
	.glyph[data-light='bad'] {
		color: var(--danger);
	}
	.glyph[data-light='off'] {
		opacity: 0.55;
	}
	.glyph[data-light='busy'] {
		animation: pulse 1.4s var(--ease) infinite alternate;
	}
	/* Hovering an unlit item brings it up a little, so it still reads as a control. */
	.item:hover .glyph[data-light='off'] {
		opacity: 0.85;
	}
	@media (max-width: 760px) {
		.dock {
			flex-direction: row;
			margin: 0 0 0 auto;
			border: 0;
			padding: 0;
		}
		.collapsed .item {
			width: 2rem;
		}
	}
	@keyframes pulse {
		from {
			opacity: 0.35;
		}
		to {
			opacity: 0.8;
		}
	}
</style>
