<!--
	The found feed (TAURI_UI_DESIGN.md 7.3, scan.html): the latest hits as
	rows (site, `fast check` tag, time on the run clock or `stored`, the URL as
	plain text, Open for an http(s) address only). "Show all findings" swaps in the full virtual Findings
	table, filtered by the scoreboard. Site names and URLs are data: text only,
	and links open through the caller (openExternal), never an href.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import { looksLikeUrl } from '#lib/profile.ts';
	import type { FeedRow } from './scan';

	type Props = {
		title: string;
		rows: readonly FeedRow[];
		/** Found rows in all, for "N more" when the feed is cut. */
		total: number;
		showAll: boolean;
		onShowAll: (on: boolean) => void;
		onOpen: (row: FeedRow) => void;
		/** The full table, drawn when showAll is on. */
		table: Snippet;
	};

	let { title, rows, total, showAll, onShowAll, onOpen, table }: Props = $props();
	const prefix = uniquePrefix('feed');
</script>

<section class="panel" aria-labelledby={domId(prefix, 0)}>
	<div class="panel-h">
		<span class="g"><Icon name="found" /></span>
		<h2 id={domId(prefix, 0)} class="label">{showAll ? 'All findings' : title}</h2>
		<span class="spacer"></span>
		{#if !showAll}<span class="meta">latest first</span>{/if}
	</div>
	{#if showAll}
		<div class="table">{@render table()}</div>
	{:else if rows.length === 0}
		<p class="empty">No accounts found yet.</p>
	{:else}
		<ul class="feed">
			{#each rows as row (row.id)}
				<li class="frow">
					<div class="fmain">
						<div class="fl1">
							<span class="site"><span class="g"><Icon name="found" /></span><span class="w wrap-anywhere">{row.site_name}</span><span
									class="visually-hidden">found</span
								></span>
							{#if row.no_browser}<Tag variant="caution" text="fast check" />{/if}
							{#if row.restored}<Tag text="stored" />{:else if row.when}<span class="meta num">{row.when}</span>{/if}
						</div>
						{#if row.url}<span class="url">{row.url}</span>{/if}
					</div>
					<!-- Open only for an http(s) address, as the record's SourceChip: any
					     other scheme (javascript:, file:) stays text with no button. -->
					{#if row.url && looksLikeUrl(row.url)}
						<button type="button" class="sm" aria-label="Open {row.site_name}" onclick={() => onOpen(row)}
							><Icon name="arrow-up-right" />Open</button
						>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	<div class="panel-f">
		<button type="button" class="sm" onclick={() => onShowAll(!showAll)}
			><Icon name="file-text" />{showAll ? 'Show latest found' : 'Show all findings'}</button
		>
		{#if !showAll && total > rows.length}<span class="meta">{total - rows.length} more found</span>{/if}
	</div>
</section>

<style>
	.panel {
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		min-width: 0;
	}
	.panel-h {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
	}
	.panel-h h2 {
		margin: 0;
	}
	.spacer {
		flex: 1;
	}
	.g {
		display: inline-flex;
		color: var(--st-found);
	}
	.g :global(.icon) {
		width: 12px;
		height: 12px;
	}
	.meta {
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.empty {
		margin: 0;
		padding: var(--s-4) var(--s-3);
		color: var(--ink-2);
	}
	.feed {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.frow {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: var(--s-3);
		align-items: center;
		padding: var(--s-2) var(--s-3);
		border-top: 1px solid var(--line);
	}
	.frow:first-child {
		border-top: 0;
	}
	.fmain {
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
		min-width: 0;
	}
	.fl1 {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-3);
		min-width: 0;
	}
	.site {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
	}
	.w {
		font-weight: 500;
		min-width: 0;
	}
	.url {
		display: block;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		color: var(--ink-2);
	}
	.table {
		height: 24rem;
		min-height: 0;
	}
	.panel-f {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3);
		padding: var(--s-2) var(--s-3);
		border-top: 1px solid var(--line);
	}
</style>
