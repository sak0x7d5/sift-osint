<!--
  One stored site, in the record's Drawer: the full address with Open and
  Copy, how it was fetched, the facts read from it, and Check this site again
  (needs calibration, disabled with that reason). HTTP status and time are not
  shown: the stored record does not hold them.
-->
<script lang="ts">
	import Drawer from '../ui/Drawer.svelte';
	import StatusChip from '../ui/StatusChip.svelte';
	import Tag from '../ui/Tag.svelte';
	import ExternalLink from '../ExternalLink.svelte';
	import DisabledAction from './DisabledAction.svelte';
	import { REASONS, copyText, openLink } from './actions.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { SiteExtraction } from '#lib/api/types.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { fieldLabel, type SiteRow } from '#lib/library.ts';

	type Props = {
		row: SiteRow | null;
		/** How the page was fetched, as stored ("http", "browser", ...). */
		transport: string | null;
		/** This site's extraction; null when none is stored, undefined while loading. */
		extraction: SiteExtraction | null | undefined;
		category: string | null;
		onClose: () => void;
	};

	let { row, transport, extraction, category, onClose }: Props = $props();
</script>

<Drawer open={row !== null} title={row?.site_name ?? ''} {onClose}>
	{#if row}
		<div class="status">
			<StatusChip kind={row.kind} />
			{#if category}<span class="cat">{category}</span>{/if}
		</div>
		<div class="urlbox">
			<span class="label">Address</span>
			{#if row.url}
				<span class="url" data-testid="drawer-url">{row.url}</span>
				<div class="row">
					{#if looksLikeUrl(row.url)}
						<button type="button" class="sm" onclick={() => void openLink(row.url)}><Icon name="arrow-up-right" />Open</button>
					{/if}
					<button type="button" class="sm ghost" onclick={() => void copyText(row.url, 'Address copied.')}
						><Icon name="copy" />Copy</button
					>
				</div>
			{:else}
				<span class="quiet">No address stored for this site.</span>
			{/if}
		</div>
		<dl class="dl">
			{#if row.username !== undefined}
				<dt>Username</dt>
				<dd><span class="mono wrap-anywhere">{row.username}</span></dd>
			{/if}
			<dt>Fetched</dt>
			<dd>
				{#if transport === 'http'}
					<Tag variant="caution" text="fast check" />
					<span class="meta" data-testid="drawer-fast-check"
						>Fast check: no browser, so a 'not found' here is weaker evidence, especially for sites that build their page with
						scripts.</span
					>
				{:else if transport === 'browser'}
					<Tag text="with the browser" />
				{:else if transport}
					<span class="mono wrap-anywhere">{transport}</span>
				{:else}
					<span class="quiet">Not recorded.</span>
				{/if}
			</dd>
			{#if !row.hit}
				<dt>Why</dt>
				<dd><span class="wrap-anywhere" data-testid="drawer-detail">{row.detail}</span></dd>
			{:else}
				{#each row.annotations.filter((a) => a !== 'fast check') as note (note)}
					<dt>Confidence</dt>
					<dd><Tag text={note} /></dd>
				{/each}
				<dt>Facts from this site</dt>
				<dd>
					{#if extraction === undefined}
						<span class="quiet">Reading…</span>
					{:else if extraction === null || extraction.facts === null}
						<span class="quiet">Not analysed yet. The page is stored and waits for the next analysis.</span>
					{:else if extraction.fact_count === 0}
						<span class="quiet">None. The page was read, and nothing usable was on it.</span>
					{:else}
						<dl class="facts">
							{#each Object.entries(extraction.facts) as [field, values] (field)}
								<div>
									<dt>{fieldLabel(field)}</dt>
									{#each values as value, i (i)}
										<dd class="wrap-anywhere" data-testid="drawer-fact">
											{#if looksLikeUrl(value)}<ExternalLink url={value} />{:else}{value}{/if}
										</dd>
									{/each}
								</div>
							{/each}
						</dl>
					{/if}
				</dd>
			{/if}
		</dl>
		<div class="acts">
			<DisabledAction label="Check this site again" icon="refresh-cw" reason={REASONS.recheck} side="bottom" />
			<span class="meta">{REASONS.recheck}</span>
		</div>
	{/if}
</Drawer>

<style>
	.status {
		display: flex;
		align-items: center;
		gap: var(--s-3);
	}
	.cat {
		color: var(--ink-2);
		font: 500 var(--t-label) / 1 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
	}
	.urlbox {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.url {
		font-family: var(--font-mono);
		font-size: var(--t-dense);
		color: var(--ink-1);
		overflow-wrap: anywhere;
		word-break: break-all;
	}
	.row {
		display: flex;
		gap: var(--s-2);
	}
	.dl {
		margin: 0;
		display: grid;
		grid-template-columns: 7rem minmax(0, 1fr);
		gap: var(--s-2) var(--s-3);
		align-items: baseline;
	}
	.dl > dt {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.dl > dd {
		margin: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		align-items: flex-start;
		min-width: 0;
	}
	/* Long values wrap inside the drawer: the dd is a column flexbox that
	 * shrink-wraps its children, so they are capped at its width. */
	.dl > dd > * {
		max-width: 100%;
	}
	.facts {
		margin: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		width: 100%;
		min-width: 0;
	}
	.facts dt {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.facts dd {
		margin: 0;
		color: var(--ink-1);
		overflow-wrap: anywhere;
	}
	.acts {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		align-items: flex-start;
		padding-top: var(--s-3);
		border-top: 1px solid var(--line);
	}
	.meta,
	.quiet {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.mono {
		font-family: var(--font-mono);
	}
	@media (max-width: 760px) {
		.dl {
			grid-template-columns: minmax(0, 1fr);
			gap: 0 var(--s-3);
		}
		.dl > dd {
			margin-bottom: var(--s-2);
		}
	}
</style>
