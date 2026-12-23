<!--
  Record > Accounts: every site that found the username, then (when their
  filters are pressed) the ones that gave no usable answer. Found only is the
  default. Absent has no rows in a stored record, so it is never a filter.

  Keyboard: the table is one Tab stop; arrows move, Enter opens the selected
  row's address in the default browser, Space opens its Drawer. The address
  itself is the link: a <button> (never an href) that calls open_external,
  only on click or Enter, never on hover or selection.

  An account whose owner the user decided carries a small mark, and one that
  is not theirs is greyed. It is decided on the Evidence tab.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Table, { type Column } from '../Table.svelte';
	import StatusChip from '../ui/StatusChip.svelte';
	import Tag from '../ui/Tag.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import KeyHint from '../ui/KeyHint.svelte';
	import SiteDrawer from '../record/SiteDrawer.svelte';
	import VerdictMark from '../record/VerdictMark.svelte';
	import { openLink } from '../record/actions.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import { domId } from '#lib/dom.ts';
	import type { SiteExtraction, SiteInfo } from '#lib/api/types.ts';
	import { STATUS_META } from '#lib/api/status.ts';
	import { sourceName } from '#lib/profile.ts';
	import {
		FILTER_KINDS,
		FOUND_ONLY,
		accountRows,
		kindCounts,
		middleTruncate,
		sitesEmptyText,
		toggleKind,
		isFoundOnly,
		type FilterKind,
		type KnownRecord,
		type SiteRow
	} from '#lib/library.ts';

	let {
		record,
		extractions,
		sites = null,
		corrector,
		shown = $bindable(FOUND_ONLY)
	}: {
		record: KnownRecord;
		/** null while loading (the Facts column then stays blank, never "—"). */
		extractions: readonly SiteExtraction[] | null;
		/** The manifest (`list_sites`), for the Category column; null until known. */
		sites?: readonly SiteInfo[] | null;
		corrector?: Corrector;
		shown?: ReadonlySet<FilterKind>;
	} = $props();

	const counts = $derived(kindCounts(record));
	const rows = $derived(accountRows(record, extractions ?? [], shown));
	const categories = $derived(new Map((sites ?? []).map((site) => [site.name, site.category])));
	const hasCategories = $derived(sites !== null && sites.some((site) => site.category));
	/** The table box's width; 0 until measured (jsdom, the first frame). */
	let tableWidth = $state(0);
	/** Below this the Category column is dropped so the address keeps room
	 * (48rem; a hidden <col> still reserves width in a fixed-layout table, so
	 * it is left out of the columns rather than hidden with CSS). */
	const CATEGORY_MIN_PX = 768;
	/** A person's record: every row says which username it is. */
	const owners = $derived(record.accounts.some((a) => a.username !== undefined) || record.unresolved.some((u) => u.username !== undefined));
	const showCategory = $derived(hasCategories && !owners && (tableWidth === 0 || tableWidth >= CATEGORY_MIN_PX));
	let tableEl: HTMLDivElement | undefined = $state();

	function measureTable() {
		if (tableEl) tableWidth = tableEl.clientWidth;
	}
	$effect(() => {
		if (!tableEl) return;
		measureTable();
		const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measureTable) : null;
		observer?.observe(tableEl);
		return () => observer?.disconnect();
	});
	// Opening or closing the drawer narrows the table: measure once laid out
	// too, not only when an observer frame comes (a hidden window has none).
	$effect(() => {
		void detail;
		void tick().then(measureTable);
	});
	const oneKind = $derived(shown.size === 1);
	const extractionBySite = $derived(new Map((extractions ?? []).map((e) => [sourceName(e), e])));

	let current: SiteRow | null = $state(null);
	let detail: SiteRow | null = $state(null);

	const columns: Column[] = $derived([
		{ key: 'status', label: 'Result', className: 'c-status' },
		{ key: 'site', label: 'Site', className: 'c-site' },
		...(owners ? [{ key: 'user', label: 'Username', className: 'c-user' } as Column] : []),
		...(showCategory ? [{ key: 'cat', label: 'Category', className: 'c-cat' } as Column] : []),
		{ key: 'facts', label: 'Facts', className: 'c-facts' },
		{ key: 'tags', label: 'Tags', className: 'c-tags' },
		{ key: 'url', label: 'Address', className: 'c-url' },
		{ key: 'act', label: 'Details', className: 'c-act' }
	]);

	function tagsOf(row: SiteRow): string[] {
		if (row.hit) return row.annotations;
		return row.transport === 'http' ? ['fast check'] : [];
	}

	function press(kind: FilterKind) {
		shown = toggleKind(shown, kind);
	}

	function onTableKeydown(event: KeyboardEvent) {
		if (event.key !== ' ' || !(event.target instanceof HTMLElement) || event.target.getAttribute('role') !== 'grid') return;
		event.preventDefault();
		if (current) detail = current;
	}

	// The drawer follows the rows: a row filtered away closes it.
	$effect(() => {
		if (detail && !rows.some((row) => row.key === detail?.key)) detail = null;
	});
</script>

<div class="accounts">
	<div class="filters">
		<div class="seg" role="group" aria-label="Filter by result">
			{#each FILTER_KINDS as kind (kind)}
				{#if counts[kind] === 0 && kind !== 'found'}
					<Tooltip text="Nothing {STATUS_META[kind].word} in this record">
						{#snippet children(tip)}
							<button type="button" class="sm" aria-pressed="false" aria-disabled="true" aria-describedby={domId(tip, 0)}>
								<StatusChip {kind} />
								<span class="n num">0</span>
							</button>
						{/snippet}
					</Tooltip>
				{:else}
					<button
						type="button"
						class="sm"
						aria-pressed={shown.has(kind)}
						aria-keyshortcuts={kind === 'found' ? 'F' : undefined}
						onclick={() => press(kind)}
					>
						<StatusChip {kind} />
						<span class="n num">{counts[kind]}</span>
					</button>
				{/if}
			{/each}
		</div>
		<span class="meta hint">
			{#if detail}
				<span class="wrap-anywhere">{detail.site_name} open</span> · <KeyHint keys={['Esc']} /> closes
			{:else}
				<KeyHint keys={['Enter']} /> opens the link · <KeyHint keys={['Space']} /> shows details ·
				<KeyHint keys={['F']} /> {isFoundOnly(shown) ? 'shows every result' : 'found only'}
			{/if}
		</span>
	</div>

	<div class="split" class:has-drawer={detail !== null}>
		<!-- svelte-ignore a11y_no_static_element_interactions -->
		<div class="table" onkeydown={onTableKeydown} bind:this={tableEl} data-icon-status={oneKind ? '' : undefined}>
			<Table
				{rows}
				{columns}
				rowKey={(row) => row.key}
				label="Accounts"
				onActivate={(row) => void openLink(row.url)}
				onSelect={(row) => (current = row)}
			>
				{#snippet cell(row, column)}
					{#if column.key === 'status'}
						<StatusChip kind={row.kind} iconOnly={oneKind} />
					{:else if column.key === 'site'}
						{@const verdict = row.hit ? corrector?.verdictOf(row) : undefined}
						<span class="site" class:out={verdict?.state === 'not_them'} data-testid="site-name">{row.site_name}</span>
						{#if verdict?.yours}<VerdictMark {verdict} icon />{/if}
					{:else if column.key === 'user'}
						<span class="owner">{row.username ?? ''}</span>
					{:else if column.key === 'cat'}
						<span class="quiet">{categories.get(row.site_name) ?? ''}</span>
					{:else if column.key === 'facts'}
						{#if !row.hit}
							<span class="quiet num">—</span>
						{:else if extractions !== null}
							<span class="num" class:quiet={row.facts.tone !== 'some'}>{row.facts.text}</span>
						{/if}
					{:else if column.key === 'tags'}
						<span class="tags">
							{#each tagsOf(row) as note (note)}<Tag variant={note === 'fast check' ? 'caution' : 'default'} text={note} />{/each}
						</span>
					{:else if column.key === 'url'}
						{#if row.url}
							<button
								type="button"
								class="addr"
								tabindex="-1"
								aria-label="Open {row.url} in your browser"
								onclick={(event) => {
									event.stopPropagation();
									void openLink(row.url);
								}}
								><span class="url" aria-hidden="true" data-testid="site-url">{middleTruncate(row.url)}</span><span
									class="arrow"
									aria-hidden="true"><Icon name="arrow-up-right" /></span
								></button
							>
						{:else}
							<span class="quiet">no address</span>
						{/if}
					{:else}
						<button
							type="button"
							class="ghost sm icon"
							tabindex="-1"
							aria-label="Details for {row.site_name}"
							onclick={(event) => {
								event.stopPropagation();
								detail = row;
							}}><Icon name="eye" /></button
						>
					{/if}
				{/snippet}
				{#snippet empty()}
					<span class="quiet">{sitesEmptyText(isFoundOnly(shown), record.unresolved.length)}</span>
				{/snippet}
			</Table>
		</div>
		<SiteDrawer
			row={detail}
			transport={detail?.transport ?? null}
			extraction={detail ? (extractions === null ? undefined : (extractionBySite.get(sourceName(detail)) ?? null)) : null}
			category={detail ? (categories.get(detail.site_name) ?? null) : null}
			onClose={() => (detail = null)}
		/>
	</div>
</div>

<style>
	.accounts {
		display: grid;
		grid-template-rows: auto minmax(0, 1fr);
		gap: var(--s-3);
		height: 100%;
		min-height: 0;
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2) var(--s-4);
		align-items: center;
	}
	.seg {
		display: inline-flex;
		flex-wrap: wrap;
	}
	.seg button,
	.seg :global(.tt-anchor) {
		position: relative;
	}
	.seg button {
		border-radius: 0;
		margin-left: -1px;
		gap: var(--s-2);
		background: var(--raise-1);
	}
	.seg > button:first-child {
		margin-left: 0;
		border-radius: var(--r-1) 0 0 var(--r-1);
	}
	.seg > :last-child button,
	.seg > button:last-child {
		border-radius: 0 var(--r-1) var(--r-1) 0;
	}
	.seg button:hover:not([aria-disabled='true']) {
		z-index: 2;
	}
	.seg button:focus-visible {
		z-index: 3;
	}
	.seg button[aria-pressed='true'] {
		background: var(--tint-accent);
		border-color: var(--primary);
		z-index: 1;
	}
	.seg button[aria-disabled='true'] :global(.chip) {
		color: var(--ink-3);
	}
	/* "Found 187", as the mockup: a filter is a label, the chip's word is not. */
	.seg button :global(.w) {
		text-transform: capitalize;
	}
	.n {
		font: 500 var(--t-meta) / 1 var(--font-mono);
		color: var(--ink-2);
	}
	.seg button[aria-pressed='true'] .n {
		color: var(--ink-1);
	}
	.hint {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1);
	}
	.meta,
	.quiet {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.split {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--s-4);
		min-height: 0;
		align-items: stretch;
	}
	/* Columns size to the table's own box (a container), not the window, so
	 * the drawer narrowing it counts too. The address is what the row is for:
	 * the other columns give way first (narrower, then Category goes, see
	 * CATEGORY_MIN_PX), and
	 * below the table's minimum it scrolls inside its viewport rather than
	 * squeezing the address to nothing. */
	.table {
		min-height: 12rem;
		height: 100%;
		container-type: inline-size;
	}
	.table :global(table) {
		min-width: 38rem;
	}
	.table :global(.c-status) {
		width: 7.5rem;
	}
	.table :global(.c-site) {
		width: 12rem;
	}
	.table :global(.c-cat) {
		width: 8rem;
	}
	.table :global(.c-user) {
		width: 10rem;
	}
	.table :global(.c-facts) {
		width: 4rem;
		text-align: right;
	}
	.table :global(.c-tags) {
		width: 9rem;
	}
	@container (max-width: 60rem) {
		.table :global(.c-status) {
			width: 6.5rem;
		}
		.table :global(.c-site) {
			width: 9.5rem;
		}
		.table :global(.c-cat) {
			width: 6.5rem;
		}
		.table :global(.c-tags) {
			width: 7rem;
		}
	}
	@container (max-width: 48rem) {
		.table :global(.c-site) {
			width: 8.5rem;
		}
		.table :global(.c-tags) {
			width: 6.5rem;
		}
	}
	/* One result kind shown: the column holds only its icon. */
	.table[data-icon-status] :global(.c-status) {
		width: 5rem;
	}
	.table :global(.c-act) {
		width: 3.25rem;
		text-align: right;
	}
	.table :global(th.c-act) {
		font-size: 0;
	}
	.site {
		font-weight: 500;
	}
	.site.out {
		color: var(--ink-3);
	}
	.owner {
		display: block;
		font: 400 var(--t-cell) / 1.3 var(--font-mono);
		color: var(--ink-2);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.num {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
	}
	.tags {
		display: inline-flex;
		gap: var(--s-1);
	}
	.addr {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		min-height: 0;
		max-width: 100%;
		padding: 0.15rem 0.3rem;
		margin-left: -0.3rem;
		background: none;
		border: 0;
		border-radius: var(--r-1);
		color: var(--ink-2);
		font: 400 var(--t-cell) / 1.2 var(--font-mono);
	}
	.addr .url {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		text-decoration: underline;
		text-decoration-color: color-mix(in srgb, var(--fg) 25%, transparent);
		text-underline-offset: 3px;
	}
	.addr .arrow {
		display: inline-flex;
		opacity: 0;
		transform: translate(-3px, 3px);
		transition:
			opacity var(--m-fast) var(--ease),
			transform var(--m-fast) var(--ease);
	}
	.addr:hover:not(:disabled),
	.addr:focus-visible {
		color: var(--primary);
		background: color-mix(in srgb, var(--primary) 10%, transparent);
		border-color: transparent;
	}
	.addr:hover .url,
	.addr:focus-visible .url {
		text-decoration-color: var(--primary);
	}
	.addr:hover .arrow,
	.addr:focus-visible .arrow,
	:global(tr.selected) .addr .arrow {
		opacity: 1;
		transform: none;
	}
	:global(tr.selected) .addr {
		color: var(--ink-1);
	}
	/* The grid is the Tab stop: when it has focus, the selected row's address
	 * glows like a focused one, so Enter's target is visible. */
	:global(table:focus-visible tr.selected) .addr {
		color: var(--primary);
	}
	.icon {
		width: 1.75rem;
		padding: 0;
	}
	@media (min-width: 1100px) {
		.split.has-drawer {
			grid-template-columns: minmax(0, 1fr) 24rem;
		}
	}
	@media (max-width: 1099px) {
		.split.has-drawer > :global(.drawer) {
			order: -1;
		}
	}
</style>
