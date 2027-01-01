<!--
  Every person: their mark, name, usernames, accounts found, profile and last
  scan. Enter or double-click opens one. Names and usernames are user text:
  interpolated only. No tooltips in cells (a cell clips).
-->
<script lang="ts">
	import Table, { type Column } from '../Table.svelte';
	import PersonMark from './PersonMark.svelte';
	import type { PersonSummary } from '#lib/api/types.ts';
	import { plainDate, relativeLabel } from '#lib/format.ts';
	import { PROFILE_CHIP } from '#lib/library.ts';

	type Props = { rows: readonly PersonSummary[]; onOpen: (row: PersonSummary) => void };
	let { rows, onOpen }: Props = $props();

	const columns: Column[] = [
		{ key: 'person', label: 'Person', className: 'c-user' },
		{ key: 'usernames', label: 'Usernames', className: 'c-detail' },
		{ key: 'found', label: 'Found', className: 'c-num' },
		{ key: 'profile', label: 'Profile', className: 'c-profile' },
		{ key: 'scanned', label: 'Last scanned', className: 'c-time' }
	];
</script>

<div class="people">
	<Table {rows} {columns} rowKey={(row) => row.name} label="People" onActivate={onOpen}>
		{#snippet cell(row, column)}
			{#if column.key === 'person'}
				<button
					type="button"
					class="who"
					tabindex="-1"
					onclick={(event) => {
						event.stopPropagation();
						onOpen(row);
					}}
				>
					<PersonMark usernames={row.usernames} />
					<span class="name" data-testid="person">{row.name}</span>
				</button>
			{:else if column.key === 'usernames'}
				{#if row.usernames.length === 0}
					<span class="quiet">none yet</span>
				{:else}
					<span class="names">{row.usernames.join(', ')}</span>
				{/if}
			{:else if column.key === 'found'}
				<span class="num" class:hits={row.accounts_found > 0}>{row.accounts_found}</span>
			{:else if column.key === 'profile'}
				<span class="tag pchip" data-state={row.profile}>{PROFILE_CHIP[row.profile]}</span>
			{:else if row.last_scanned_at}
				<time datetime={row.last_scanned_at}
					>{relativeLabel(row.last_scanned_at)}<span class="quiet">{' · '}{plainDate(row.last_scanned_at)}</span></time
				>
			{:else}
				<span class="quiet">never</span>
			{/if}
		{/snippet}
	</Table>
</div>

<style>
	.people {
		min-height: 0;
		height: 100%;
		container-type: inline-size;
	}
	.people :global(.c-user) {
		width: 28%;
	}
	.people :global(.c-num) {
		width: 4.75rem;
		text-align: right;
	}
	.people :global(.c-profile) {
		width: 7.5rem;
	}
	.people :global(.c-time) {
		width: 10.5rem;
	}
	@container (max-width: 48rem) {
		time .quiet {
			display: none;
		}
		.people :global(.c-time) {
			width: 8.5rem;
		}
	}
	@container (max-width: 44rem) {
		.people :global(.c-time) {
			display: none;
		}
	}
	.who {
		display: flex;
		justify-content: flex-start;
		gap: var(--s-3);
		width: 100%;
		min-height: 0;
		padding: 0;
		background: none;
		border: 0;
	}
	.name {
		font: 600 var(--t-cell) / 1.3 var(--font-sans);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		min-width: 0;
	}
	.who:hover .name {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.names {
		display: block;
		font-family: var(--font-mono);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	.hits {
		color: var(--st-found);
		font-weight: 600;
	}
	.quiet {
		color: var(--ink-2);
	}
	.pchip {
		font-weight: 600;
		letter-spacing: 0.14em;
	}
	.pchip[data-state='built'] {
		color: var(--st-found);
		border-color: color-mix(in srgb, var(--st-found) 50%, var(--bg));
	}
	.pchip[data-state='unreadable'] {
		color: var(--danger);
		border-color: color-mix(in srgb, var(--danger) 55%, var(--bg));
	}
</style>
