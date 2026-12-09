<!--
	Status dock (TAURI_UI_DESIGN.md 7.0), at the bottom of the rail; replaces
	the old footer. Database / Browser / Model, each a button with a WORD.
	One source: app.status. Database reveals its folder; Browser and Model open
	their Settings pages. On the collapsed rail each light becomes a state ICON
	(check / dash / cross / spinner) whose full sentence is its accessible name
	and tooltip. If the status cannot be read: "Status unavailable" + Retry.
-->
<script lang="ts">
	import { goto } from '$app/navigation';
	import { to } from '#lib/route.ts';
	import { app } from '#lib/app-state.svelte.ts';
	import { revealPath } from '#lib/api/client.ts';
	import type { AppError } from '#lib/api/types.ts';
	import { domId } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import { toasts } from '../toasts.svelte.ts';
	import Tooltip from '../ui/Tooltip.svelte';
	import { dockItems, type DockItem, type Light } from './dock';

	let { collapsed = false }: { collapsed?: boolean } = $props();

	const items = $derived(dockItems(app.status));
	let retrying = $state(false);

	const STATE_ICON: Record<Light, IconName> = {
		ok: 'check',
		warn: 'alert-triangle',
		off: 'minus',
		bad: 'x',
		busy: 'refresh-cw'
	};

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
					{#if collapsed}
						<span class="state bad"><Icon name="x" /></span>
					{:else}
						<span class="light bad" aria-hidden="true"></span>
						<span class="v">Status unavailable</span>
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
						aria-describedby={collapsed ? undefined : domId(tip, 0)}
						aria-label={collapsed ? item.sentence : undefined}
						onclick={() => activate(item)}
					>
						{#if collapsed}
							<span class="state" data-light={item.light} class:spin={item.light === 'busy'}
								><Icon name={STATE_ICON[item.light]} /></span
							>
						{:else}
							<span class="light" data-light={item.light} aria-hidden="true"></span>
							<span class="k">{item.key}</span>
							<span class="v">{item.word}</span>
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
		color: var(--ink-1);
	}
	.collapsed .item {
		justify-content: center;
		padding: 0;
	}
	.k {
		flex: none;
		width: 4.25rem;
		font: 500 0.625rem / 1 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.v {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--ink-1);
	}
	.retry {
		margin-left: auto;
		color: var(--primary);
		text-decoration: underline;
	}
	.light {
		flex: none;
		width: 7px;
		height: 7px;
		border-radius: 50%;
		background: transparent;
		box-shadow: inset 0 0 0 1.5px var(--ink-2);
	}
	.light[data-light='ok'] {
		background: var(--st-found);
		box-shadow: none;
	}
	.light[data-light='warn'] {
		background: var(--caution);
		box-shadow: none;
	}
	.light[data-light='bad'],
	.light.bad {
		background: var(--danger);
		box-shadow: none;
	}
	.state {
		display: inline-flex;
		color: var(--ink-2);
	}
	.state[data-light='ok'] {
		color: var(--st-found);
	}
	.state[data-light='warn'] {
		color: var(--caution);
	}
	.state[data-light='bad'],
	.state.bad {
		color: var(--danger);
	}
	.spin :global(.icon) {
		animation: spin 1.2s linear infinite;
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
	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
</style>
