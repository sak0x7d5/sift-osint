<!--
  The Library's case table (virtual): identicon + username (plain text, not a
  link: the row opens), a mark when it is part of a person (the preview and
  the record say who), found, checked, hit rate, profile, last scanned, and a
  `fast check` note. Enter or double-click opens a case. Usernames are
  user-derived text: interpolated only. No tooltips in cells (a cell clips).
-->
<script lang="ts">
	import Table, { type Column } from '../Table.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import Tag from '../ui/Tag.svelte';
	import type { CaseSummary } from '#lib/api/types.ts';
	import { plainDate, relativeLabel } from '#lib/format.ts';
	import { PROFILE_CHIP, hitRate } from '#lib/library.ts';

	let {
		rows,
		onOpen,
		onSelect,
		selectFirst = false,
		narrow = false,
		empty
	}: {
		rows: readonly CaseSummary[];
		onOpen: (row: CaseSummary) => void;
		onSelect?: (row: CaseSummary) => void;
		selectFirst?: boolean;
		/** The preview panel is open beside the table: "Checked" moves into the
		 * preview, so the username keeps its width at 1280 px. */
		narrow?: boolean;
		empty?: import('svelte').Snippet;
	} = $props();

	const ALL_COLUMNS: Column[] = [
		{ key: 'username', label: 'Username', className: 'c-user' },
		{ key: 'found', label: 'Found', className: 'c-num' },
		{ key: 'checked', label: 'Checked', className: 'c-num' },
		{ key: 'rate', label: 'Hit rate', className: 'c-rate' },
		{ key: 'profile', label: 'Profile', className: 'c-profile' },
		{ key: 'scanned', label: 'Last scanned', className: 'c-time' },
		{ key: 'note', label: 'Note', className: 'c-note' }
	];
	const columns = $derived(narrow ? ALL_COLUMNS.filter((c) => c.key !== 'checked') : ALL_COLUMNS);
</script>

<div class="cases" class:narrow>
	<Table {rows} {columns} rowKey={(row) => row.username} label="Cases" onActivate={onOpen} {onSelect} {selectFirst} {empty}>
		{#snippet cell(row, column)}
			{#if column.key === 'username'}
				<span class="who">
					<span class="face">
						<Identicon username={row.username} size="sm" />
						{#if row.person !== null}<span class="of" data-testid="person"><Icon name="users" /></span>{/if}
					</span>
					<span class="name" data-testid="username">{row.username}</span>
					{#if row.person !== null}<span class="visually-hidden">part of {row.person}</span>{/if}
				</span>
			{:else if column.key === 'found'}
				<span class="num" class:hits={row.counts.found > 0}>{row.counts.found}</span>
			{:else if column.key === 'checked'}
				<span class="num quiet">{row.sites_checked}</span>
			{:else if column.key === 'rate'}
				<span class="num mono">{hitRate(row.counts.found, row.sites_checked)}</span>
			{:else if column.key === 'profile'}
				<span class="tag pchip" data-state={row.profile}>{PROFILE_CHIP[row.profile]}</span>
			{:else if column.key === 'scanned'}
				{#if row.last_scanned_at}
					<!-- The separator is an expression: Svelte drops whitespace at the
					     edges of a tag's content, so " · " in markup rendered "ago· 10 Oct". -->
					<time datetime={row.last_scanned_at}
						>{relativeLabel(row.last_scanned_at)}<span class="quiet">{' · '}{plainDate(row.last_scanned_at)}</span></time
					>
				{:else}
					<span class="quiet">never</span>
				{/if}
			{:else if row.fetched_without_browser > 0}
				<Tag variant="caution" text="fast check" />
			{/if}
		{/snippet}
	</Table>
</div>

<style>
	.cases {
		min-height: 0;
		height: 100%;
	}
	/* Fixed columns; the username takes the rest. Below the table's minimum
	 * width it scrolls inside its own box rather than squeezing the names. */
	.cases :global(table) {
		min-width: 50rem;
	}
	/* Less the Checked column's 4.75rem. */
	.cases.narrow :global(table) {
		min-width: 45.25rem;
	}
	.cases :global(.c-num) {
		width: 4.75rem;
		text-align: right;
	}
	.cases :global(.c-rate) {
		width: 5.5rem;
	}
	.cases :global(.c-profile) {
		width: 7.5rem;
	}
	.cases :global(.c-time) {
		width: 10.5rem;
	}
	.cases :global(.c-note) {
		width: 7.5rem;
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
	/* On the corner of the square, so that the name keeps its width. */
	.face {
		position: relative;
		display: inline-flex;
		flex: none;
	}
	.of {
		display: inline-flex;
		position: absolute;
		right: -0.45rem;
		bottom: -0.3rem;
		padding: 1px;
		background: var(--panel);
		border-radius: var(--r-1);
		color: var(--ink-1);
	}
	.of :global(.icon) {
		width: 12px;
		height: 12px;
	}
	.num {
		font-variant-numeric: tabular-nums;
	}
	.mono {
		font-family: var(--font-mono);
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
