<!--
  The Library's case table (virtual): identicon + username (plain text, not a
  link: the row opens), the person it is part of, accounts found, profile,
  last scanned. Only what tells one row from the next: sites checked and hit
  rate are on the record. Enter or double-click opens a case. Usernames are
  user-derived text: interpolated only. No tooltips in cells (a cell clips).
-->
<script lang="ts">
	import Table, { type Column } from '../Table.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import type { CaseSummary } from '#lib/api/types.ts';
	import { plainDate, relativeLabel } from '#lib/format.ts';
	import { PROFILE_CHIP } from '#lib/library.ts';

	let {
		rows,
		onOpen,
		onSelect,
		selectFirst = false,
		empty
	}: {
		rows: readonly CaseSummary[];
		onOpen: (row: CaseSummary) => void;
		onSelect?: (row: CaseSummary) => void;
		selectFirst?: boolean;
		empty?: import('svelte').Snippet;
	} = $props();

	/** Only once someone is grouped: an empty column says nothing. */
	const people = $derived(rows.some((row) => row.person !== null));
	const columns: Column[] = $derived([
		{ key: 'username', label: 'Username', className: 'c-user' },
		...(people ? [{ key: 'person', label: 'Person', className: 'c-person' } as Column] : []),
		{ key: 'found', label: 'Found', className: 'c-num' },
		{ key: 'profile', label: 'Profile', className: 'c-profile' },
		{ key: 'scanned', label: 'Last scanned', className: 'c-time' }
	]);
</script>

<div class="cases">
	<Table {rows} {columns} rowKey={(row) => row.username} label="Cases" onActivate={onOpen} {onSelect} {selectFirst} {empty}>
		{#snippet cell(row, column)}
			{#if column.key === 'username'}
				<span class="who">
					<Identicon username={row.username} size="sm" />
					<span class="name" data-testid="username">{row.username}</span>
				</span>
			{:else if column.key === 'person'}
				<span class="person" data-testid="person">{row.person ?? ''}</span>
			{:else if column.key === 'found'}
				<span class="num" class:hits={row.counts.found > 0}>{row.counts.found}</span>
			{:else if column.key === 'profile'}
				{#if row.profile === 'none'}<span class="quiet">—<span class="visually-hidden">not built</span></span>{:else}<span
						class="tag pchip"
						data-state={row.profile}>{PROFILE_CHIP[row.profile]}</span
					>{/if}
			{:else}
				{#if row.last_scanned_at}
					<!-- The separator is an expression: Svelte drops whitespace at the
					     edges of a tag's content, so " · " in markup rendered "ago· 10 Oct". -->
					<time datetime={row.last_scanned_at}
						>{relativeLabel(row.last_scanned_at)}<span class="quiet">{' · '}{plainDate(row.last_scanned_at)}</span></time
					>
				{:else}
					<span class="quiet">never</span>
				{/if}
			{/if}
		{/snippet}
	</Table>
</div>

<style>
	.cases {
		min-height: 0;
		height: 100%;
		container-type: inline-size;
	}
	/* Fixed columns; the username takes the rest. In a narrow window the date
	 * goes first, then the person: the names are not squeezed. */
	.cases :global(.c-num) {
		width: 4.75rem;
		text-align: right;
	}
	.cases :global(.c-person) {
		width: 8.25rem;
	}
	.cases :global(.c-profile) {
		width: 7.5rem;
	}
	.cases :global(.c-time) {
		width: 10.5rem;
	}
	@container (max-width: 46rem) {
		time .quiet {
			display: none;
		}
		.cases :global(.c-time) {
			width: 8.5rem;
		}
	}
	@container (max-width: 38rem) {
		.cases :global(.c-person) {
			display: none;
		}
	}
	.who {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		min-width: 0;
	}
	.name {
		font-family: var(--font-mono);
		font-weight: 500;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		min-width: 0;
	}
	.person {
		display: block;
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
