<!--
  The Scan screen's Findings table: status, site, time, detail.
  Rows in completion order; stored rows are tagged `stored` with no time;
  hits fetched without the browser carry a `fast check` tag. Every value is
  user-derived text and rendered only by interpolation.
-->
<script lang="ts">
	import Table, { type Column } from './Table.svelte';
	import StatusChip from './ui/StatusChip.svelte';
	import ExternalLink from './ExternalLink.svelte';
	import { openExternal } from '#lib/api/client.ts';
	import type { AppError } from '#lib/api/types.ts';
	import type { Finding } from '#lib/run/reducer.ts';
	import { toasts } from './toasts.svelte.ts';
	import { responseLabel } from '#lib/format.ts';

	let { rows, follow = true }: { rows: readonly Finding[]; follow?: boolean } = $props();

	const columns: Column[] = [
		{ key: 'status', label: 'Status', className: 'c-status' },
		{ key: 'site', label: 'Site', className: 'c-site' },
		{ key: 'time', label: 'Time', className: 'c-time' },
		{ key: 'detail', label: 'Detail', className: 'c-detail' }
	];

	async function activate(row: Finding) {
		if (!row.url) {
			toasts.show('warning', 'No link for that row.');
			return;
		}
		try {
			await openExternal(row.url);
		} catch (error) {
			const e = error as AppError;
			toasts.show(e.code === 'not_available_yet' ? 'info' : 'warning', e.message, e.detail);
		}
	}
</script>

<div class="findings">
	<Table {rows} {columns} rowKey={(row) => row.id} label="Findings" onActivate={activate} {follow}>
		{#snippet cell(row, column)}
			{#if column.key === 'status'}
				<StatusChip kind={row.kind} />
			{:else if column.key === 'site'}
				<span class="site">{row.site_name}</span>
			{:else if column.key === 'time'}
				<span class="time">{row.restored || row.elapsed_ms === null ? '' : responseLabel(row.elapsed_ms)}</span>
			{:else}
				<span class="detail">
					{#if row.restored}<span class="tag">stored</span>{/if}
					{#if row.no_browser}<span class="tag caution">no browser</span>{/if}
					{#if row.confidence && row.confidence !== 'confirmed'}<span class="tag">{row.confidence}</span>{/if}
					{#if row.context}
						<span class="context muted">{row.context}</span>
					{:else if row.url}
						<ExternalLink url={row.url} inTable />
					{/if}
				</span>
			{/if}
		{/snippet}
		{#snippet empty()}
			<span class="muted">No rows match the selected kinds.</span>
		{/snippet}
	</Table>
</div>

<style>
	.findings {
		height: 100%;
		min-height: 0;
	}
	.findings :global(.c-status) {
		width: 9.5rem;
	}
	.findings :global(.c-site) {
		width: 13rem;
	}
	.findings :global(.c-time) {
		width: 4.5rem;
		text-align: right;
	}
	.detail {
		display: inline-flex;
		gap: 0.4rem;
		align-items: baseline;
		max-width: 100%;
		min-width: 0;
	}
	.context {
		overflow: hidden;
		text-overflow: ellipsis;
	}
</style>
