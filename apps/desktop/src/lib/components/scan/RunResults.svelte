<!--
	What the scan found, once every site has answered (or the scan stopped):
	three tabs. Found and Not there are grouped by the kind of site; No answer
	is grouped by the reason, because those are the sites where an account can
	still exist, and offers to ask them again.

	The filter looks for a site by name in the open tab. Rows open through the
	caller (openExternal), never an href, and only for an http(s) address. Site
	names and addresses are data: text only.
-->
<script lang="ts">
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Tabs from '#lib/components/ui/Tabs.svelte';
	import type { SiteInfo } from '#lib/api/types.ts';
	import type { Finding } from '#lib/run/reducer.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { resultGroups, retryable, shortUrl, tabRows, type ResultTab } from './live';

	type Props = {
		findings: readonly Finding[];
		sites: readonly SiteInfo[] | null;
		onOpen: (url: string, name: string) => void;
		/** Ask these sites again. Null while that is not possible. */
		onRetry: ((sites: string[]) => void) | null;
	};

	let { findings, sites, onOpen, onRetry }: Props = $props();

	const prefix = uniquePrefix('results');
	const TABS: readonly ResultTab[] = ['found', 'silent', 'absent'];
	const LABEL: Record<ResultTab, string> = { found: 'Found', silent: 'No answer', absent: 'Not there' };

	let tab = $state<ResultTab>('found');
	let query = $state('');

	const rows = $derived({
		found: tabRows(findings, 'found'),
		silent: tabRows(findings, 'silent'),
		absent: tabRows(findings, 'absent')
	});
	const again = $derived(retryable(findings));
	const wanted = $derived(query.trim().toLowerCase());
	const shown = $derived(wanted === '' ? rows[tab] : rows[tab].filter((f) => f.site_name.toLowerCase().includes(wanted)));
	const groups = $derived(resultGroups(shown, tab, sites));
	// With few accounts there is room for the address under each name.
	const roomy = $derived(tab === 'found' && rows.found.length <= 24);
	const count = (n: number, one: string, more: string) => `${n} ${n === 1 ? one : more}`;
</script>

<div class="bar">
	<Tabs
		tabs={TABS.map((id) => ({ id, label: LABEL[id], count: rows[id].length }))}
		selected={tab}
		onSelect={(id) => (tab = TABS.find((t) => t === id) ?? 'found')}
		label="Results"
		idPrefix={prefix}
	/>
	<label class="filter"
		><Icon name="search" /><span class="visually-hidden">Find a site in this list</span><input
			type="search"
			placeholder="Find a site"
			spellcheck="false"
			bind:value={query}
		/></label
	>
</div>
<div class="panel" role="tabpanel" aria-labelledby={domId(prefix, TABS.indexOf(tab))}>
	{#if tab === 'silent' && again.length > 0}
		<div class="why">
			<p>An account can still exist on these: they timed out, blocked the check, or showed a page that says neither yes nor no.</p>
			{#if onRetry}
				<button type="button" onclick={() => onRetry(again)}
					><Icon name="refresh-cw" />{again.length === 1 ? 'Check it again' : `Check these ${again.length} again`}</button
				>
			{/if}
		</div>
	{/if}
	{#if wanted !== '' && shown.length === 0}
		<p class="none">No site here matches “{query.trim()}”.</p>
	{:else if tab === 'found' && rows.found.length === 0}
		<div class="why">
			<p>
				No site showed this name.
				{#if rows.absent.length > 0}{count(rows.absent.length, 'site said it is', 'sites said it is')} not there.{/if}
				{#if again.length > 0}{count(again.length, 'site', 'sites')} gave no answer, so this is not a firm no.{/if}
			</p>
			{#if again.length > 0}
				<button type="button" onclick={() => (tab = 'silent')}>{again.length === 1 ? 'See the one' : `See the ${again.length}`} without an answer</button>
			{/if}
		</div>
	{:else if rows[tab].length === 0}
		<p class="none">{tab === 'silent' ? 'Every site answered.' : 'No site said the name is not there.'}</p>
	{/if}
	<div class="index" class:roomy>
		{#each groups as group (group.name)}
			<section>
				<h2><span>{group.name}</span><span class="n">{group.rows.length}</span></h2>
				<ul>
					{#each group.rows as { finding: f, note } (f.id)}
						<li>
							{#if f.url && looksLikeUrl(f.url)}
								{@const url = f.url}
								<button type="button" class="acct" onclick={() => onOpen(url, f.site_name)}>{@render account(f, note)}<span class="go"><Icon name="arrow-up-right" /></span>{#if !roomy}<span class="peek">{shortUrl(url)}</span>{/if}</button>
							{:else}
								<span class="acct">{@render account(f, note)}</span>
							{/if}
						</li>
					{/each}
				</ul>
			</section>
		{/each}
	</div>
</div>

{#snippet account(f: Finding, note: string | null)}
	<span class="name">{f.site_name}</span>
	{#if note}<em>{note}</em>{/if}
	{#if roomy && f.url}<small>{shortUrl(f.url)}</small>{/if}
{/snippet}

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0 var(--s-4);
		margin: 0 calc(-1 * var(--s-4));
		padding: 0 var(--s-4) 0 var(--s-2);
		border-block: 1px solid var(--line);
	}
	/* One rule under the whole bar: the tabs' own would be a second one. */
	.bar :global(.tabs) {
		border-bottom: 0;
	}
	.filter {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 5px 0;
		padding: 0 var(--s-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
		background: var(--bg);
		color: var(--ink-2);
	}
	.filter:focus-within {
		outline: 2px solid var(--focus);
	}
	.filter input {
		width: 8.5rem;
		min-height: 1.75rem;
		padding: 0;
		border: 0;
		outline: 0;
		background: none;
	}
	.panel {
		padding: var(--s-4) 0 var(--s-1);
	}
	.why {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 10px 20px;
		margin-bottom: var(--s-4);
	}
	.why p {
		max-width: 62ch;
		margin: 0;
	}
	.none {
		margin: 0 0 var(--s-3);
		color: var(--ink-2);
	}
	.index {
		columns: 4 214px;
		column-gap: 26px;
	}
	section {
		break-inside: avoid;
		padding-bottom: 14px;
	}
	h2 {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--s-2);
		margin: 0;
		padding: 0 var(--s-2) 6px;
		border-bottom: 1px solid var(--line);
		font: 600 var(--t-body) / 1.3 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-1);
	}
	.n {
		font-weight: 500;
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
	}
	ul {
		list-style: none;
		margin: var(--s-1) 0 0;
		padding: 0;
	}
	.acct {
		position: relative;
		display: flex;
		align-items: center;
		justify-content: flex-start;
		gap: 9px;
		width: 100%;
		min-height: 0;
		height: 1.75rem;
		padding: 0 var(--s-2);
		border: 0;
		border-radius: var(--r-1);
		background: none;
		font: 400 var(--t-body) / 1.25 var(--font-sans);
		color: var(--ink-1);
		text-align: left;
	}
	button.acct {
		--row: var(--surface);
	}
	button.acct:hover {
		--row: color-mix(in srgb, var(--primary) 13%, var(--surface));
		background: var(--row);
	}
	.name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	em {
		margin-left: auto;
		font-style: normal;
		font-size: var(--t-dense);
		color: var(--ink-2);
		white-space: nowrap;
	}
	.go {
		position: absolute;
		right: var(--s-2);
		display: inline-flex;
		opacity: 0;
		background: var(--row);
		box-shadow: -8px 0 6px var(--row);
	}
	.acct:hover .go,
	.acct:focus-visible .go {
		opacity: 1;
		color: var(--primary);
	}
	/* A very long group (hundreds of sites that said no) may flow on. */
	section:has(li:nth-child(24)) {
		break-inside: auto;
	}
	.roomy {
		columns: 3 280px;
	}
	.roomy .acct {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 2px var(--s-2);
		height: auto;
		padding: 7px var(--s-2);
	}
	.roomy .name {
		font-weight: 500;
	}
	small {
		grid-column: 1 / -1;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: 400 var(--t-dense) / 1.35 var(--font-mono);
		color: var(--ink-2);
	}
</style>
