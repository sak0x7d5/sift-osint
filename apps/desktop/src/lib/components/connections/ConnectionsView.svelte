<!--
	Connections (TAURI_UI_DESIGN.md 6, 8 row D8): every value two or more
	usernames' stored profiles hold exactly, grouped by field, each with its
	holders (identicon, username, CONFIDENT / UNSURE in that holder's profile).
	A holder opens its record. The caution line is permanent: an exact match is
	a lead, never proof of one person.

	Presentational: `facts` null = loading, `error` set = could not be read.
	Fields, values and usernames are scanned or model-made text: plain
	interpolation only. An http(s) value gets the explicit Open button.
-->
<script lang="ts">
	import type { AppError, SharedFact } from '#lib/api/types.ts';
	import { fieldLabel } from '#lib/library.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { plural } from '#lib/format.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import ExternalLink from '../ExternalLink.svelte';
	import Callout from '../ui/Callout.svelte';
	import ConfidenceMark from '../ui/ConfidenceMark.svelte';
	import EmptyState from '../ui/EmptyState.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import Skeleton from '../ui/Skeleton.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import { CAUTION, FACT_STEP, HOLDER_CAP, capGroups, filterFacts, holderCount } from './connections.ts';

	type Props = {
		facts: SharedFact[] | null;
		error?: AppError | null;
		onRetry?: () => void;
		onOpen: (username: string) => void;
		onScan?: () => void;
	};

	let { facts, error = null, onRetry, onOpen, onScan }: Props = $props();

	let filter = $state('');
	/** How many shared values are drawn; raised by "Show more", reset by a new filter. */
	let cap = $state(FACT_STEP);
	/** Values whose full holder list was asked for ("+N more"). */
	let expanded: ReadonlySet<string> = $state(new Set());
	const shown = $derived(facts ? filterFacts(facts, filter) : []);
	const capped = $derived(capGroups(shown, cap));

	$effect(() => {
		void filter;
		cap = FACT_STEP;
	});

	const factKey = (fact: SharedFact) => `${fact.field}\u0000${fact.value}`;
	function expand(fact: SharedFact) {
		expanded = new Set([...expanded, factKey(fact)]);
	}
</script>

<div class="connections">
	<p class="caution" role="note"><Icon name="alert-triangle" /><span>{CAUTION}</span></p>

	{#if error}
		<Callout
			tone="danger"
			alert
			title="Connections could not be read"
			text="The stored profiles could not be compared. Your data has not been changed."
		>
			{#if error.detail}<details><summary>Details</summary><p class="detail">{error.message} {error.detail}</p></details>{/if}
			{#snippet action()}
				{#if onRetry}<button type="button" onclick={onRetry}><Icon name="refresh-cw" />Retry</button>{/if}
			{/snippet}
		</Callout>
	{:else if facts === null}
		<Skeleton rows={6} label="Comparing stored profiles" />
	{:else if facts.length === 0}
		<div class="empty-card">
			<EmptyState
				icon="link"
				text="No value is shared between usernames"
				note="Connections appear when two or more built profiles hold exactly the same value, such as one email address."
			>
				{#snippet action()}
					{#if onScan}<button type="button" onclick={onScan}><Icon name="radar" />New scan</button>{/if}
				{/snippet}
			</EmptyState>
		</div>
	{:else}
		<div class="tools">
			<p class="count">
				{plural(facts.length, 'shared value')} · {plural(holderCount(facts), 'username')}
			</p>
			<label class="search">
				<Icon name="search" />
				<span class="visually-hidden">Filter connections</span>
				<input
					type="search"
					placeholder="Filter by value or username"
					bind:value={filter}
					data-filter
					autocomplete="off"
					spellcheck="false"
				/>
			</label>
		</div>

		{#if shown.length === 0}
			<div class="empty-card">
				<EmptyState icon="search" text="Nothing matches “{filter.trim()}”">
					{#snippet action()}
						<button type="button" onclick={() => (filter = '')}><Icon name="x" />Clear filter</button>
					{/snippet}
				</EmptyState>
			</div>
		{:else}
			{#each capped.groups as group (group.field)}
				<section class="field">
					{#if fieldLabel(group.field) !== group.field}
						<Tooltip text={group.field} focusable>
							{#snippet children()}<h2 class="label">{fieldLabel(group.field)}</h2>{/snippet}
						</Tooltip>
					{:else}
						<h2 class="label wrap-anywhere">{group.field}</h2>
					{/if}
					<ul class="cards">
						{#each group.facts as fact, i (i)}
							{@const all = expanded.has(factKey(fact))}
							{@const extra = all ? 0 : Math.max(0, fact.holders.length - HOLDER_CAP)}
							<li class="card">
								<div class="value wrap-anywhere">
									{#if looksLikeUrl(fact.value)}
										<ExternalLink url={fact.value} />
									{:else}
										<span class="clamp">{fact.value}</span>
									{/if}
								</div>
								<p class="held">{plural(fact.holders.length, 'username')} hold this value</p>
								<ul class="holders">
									{#each extra > 0 ? fact.holders.slice(0, HOLDER_CAP) : fact.holders as holder, h (h)}
										<li>
											<button type="button" class="holder ghost" onclick={() => onOpen(holder.username)}>
												<Identicon username={holder.username} size="sm" />
												<span class="name">{holder.username}</span>
												<span class="visually-hidden">, open the record</span>
											</button>
											<ConfidenceMark level={holder.confidence} />
										</li>
									{/each}
									{#if extra > 0}
										<li>
											<button type="button" class="ghost sm more" onclick={() => expand(fact)}
												>+{extra} more<span class="visually-hidden"> usernames holding this value</span></button
											>
										</li>
									{/if}
								</ul>
							</li>
						{/each}
					</ul>
				</section>
			{/each}
			{#if capped.hidden > 0}
				<div class="more-row">
					<button type="button" onclick={() => (cap += FACT_STEP)}>
						<Icon name="chevron-down" />Show {Math.min(FACT_STEP, capped.hidden)} more
					</button>
					<span class="meta">{plural(capped.hidden, 'more shared value')} not drawn yet</span>
				</div>
			{/if}
		{/if}
	{/if}
</div>

<style>
	.connections {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-width: 0;
	}
	.caution {
		display: flex;
		align-items: flex-start;
		gap: var(--s-2);
		margin: 0;
		padding: var(--s-2) var(--s-3);
		border: 1px solid color-mix(in srgb, var(--caution) 40%, var(--bg));
		border-radius: var(--r-1);
		background: var(--tint-caution);
		color: var(--ink-1);
		font-size: var(--t-meta);
	}
	.caution :global(.icon) {
		color: var(--caution);
		flex: none;
	}
	.detail {
		font-family: var(--font-mono);
		font-size: var(--t-meta);
		overflow-wrap: anywhere;
		margin: 0;
	}
	.empty-card {
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: var(--raise-1);
		padding: var(--s-6) var(--s-4);
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3);
	}
	.count {
		margin: 0;
		font: 500 var(--t-meta) / 1.3 var(--font-mono);
		color: var(--ink-2);
	}
	.search {
		position: relative;
		display: flex;
		align-items: center;
		width: 18rem;
		max-width: 100%;
		margin-left: auto;
		color: var(--ink-3);
	}
	.search :global(svg) {
		position: absolute;
		left: var(--s-2);
		pointer-events: none;
	}
	.search input {
		width: 100%;
		padding-left: 1.9rem;
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
	}
	.field h2 {
		margin: 0;
	}
	.cards {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(20rem, 100%), 1fr));
		gap: var(--s-3);
	}
	.card {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
		padding: var(--s-3) var(--s-4);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.value {
		font-size: 0.9375rem;
		color: var(--ink-1);
	}
	.held {
		margin: 0;
		font: 500 var(--t-meta) / 1.3 var(--font-mono);
		color: var(--ink-2);
	}
	.holders {
		list-style: none;
		margin: 0;
		padding: var(--s-2) 0 0;
		border-top: 1px solid var(--line);
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	.holders li {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
	}
	.holder {
		flex: 1;
		min-width: 0;
		justify-content: flex-start;
		gap: var(--s-2);
	}
	.name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-family: var(--font-mono);
	}
	.more {
		color: var(--ink-2);
	}
	.more-row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-3);
	}
	.meta {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	@media (max-width: 760px) {
		.search {
			width: 100%;
			margin-left: 0;
		}
	}
</style>
