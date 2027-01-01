<!--
  The Library's preview panel (>= 1200 px): the selected case's first three
  CONFIDENT facts in profile order (the synthesis has no ranking, so nothing
  is "top"), how many more, its first found sites, Open record and Delete….
  Presentational: the route loads the record and passes it in.
-->
<script lang="ts">
	import Identicon from '../ui/Identicon.svelte';
	import KvLine, { type KvItem } from '../ui/KvLine.svelte';
	import Skeleton from '../ui/Skeleton.svelte';
	import StatusChip from '../ui/StatusChip.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { CaseSummary } from '#lib/api/types.ts';
	import { PROFILE_CHIP, previewFacts, type KnownRecord } from '#lib/library.ts';
	import { plural } from '#lib/format.ts';

	type Props = {
		summary: CaseSummary;
		/** null while loading; undefined when it could not be read. */
		record: KnownRecord | null | undefined;
		onOpen: () => void;
		/** The username's person. */
		onPerson: (name: string) => void;
		/** "Add to a person…". */
		onLink: () => void;
		/** Asks first: the route opens the delete dialog. */
		onDelete: () => void;
	};

	let { summary, record, onOpen, onPerson, onLink, onDelete }: Props = $props();

	const SITE_LIMIT = 4;
	const kv: KvItem[] = $derived([
		{ key: 'Found', value: summary.counts.found },
		// The table drops its Checked column while this panel is open.
		{ key: 'Checked', value: summary.sites_checked },
		{ key: 'Profile', value: PROFILE_CHIP[summary.profile], caps: true },
		{ key: 'Scanned', time: summary.last_scanned_at }
	]);
	const facts = $derived(record?.profile ? previewFacts(record.profile) : null);
	/** Consecutive values of one field under one label, as the record shows them. */
	const groups = $derived.by(() => {
		const out: { field: string; label: string; values: string[] }[] = [];
		for (const fact of facts?.facts ?? []) {
			const last = out.at(-1);
			if (last && last.field === fact.field) last.values.push(fact.value);
			else out.push({ field: fact.field, label: fact.label, values: [fact.value] });
		}
		return out;
	});
	const sites = $derived(record ? record.accounts.slice(0, SITE_LIMIT) : []);
	const moreSites = $derived(record ? Math.max(0, record.accounts.length - SITE_LIMIT) : 0);
</script>

<aside class="preview tick" aria-label="Preview of {summary.username}">
	<header class="pv-h">
		<Identicon username={summary.username} size="lg" />
		<div class="who">
			<strong class="name">{summary.username}</strong>
			<KvLine items={kv} />
		</div>
	</header>
	<div class="of">
		{#if summary.person !== null}
			<button type="button" class="ghost sm" onclick={() => summary.person !== null && onPerson(summary.person)}
				><Icon name="users" /><span class="wrap-anywhere">{summary.person}</span></button
			>
		{:else}
			<button type="button" class="ghost sm" onclick={onLink}><Icon name="users" />Add to a person…</button>
		{/if}
	</div>
	<div class="pv-b">
		{#if record === null}
			<Skeleton rows={5} label="Loading the preview" />
		{:else if record === undefined}
			<p class="quiet">The preview could not be read. Open the record to see why.</p>
		{:else}
			<section>
				<h2 class="label">Confident</h2>
				{#if summary.profile === 'unreadable'}
					<p class="quiet">The stored profile could not be read.</p>
				{:else if !facts}
					<p class="quiet">No profile built yet.</p>
				{:else if facts.facts.length === 0}
					<p class="quiet">No confident facts in the profile.</p>
				{:else}
					<dl class="facts">
						{#each groups as group, i (i)}
							<div>
								<dt>{group.label}</dt>
								{#each group.values as value, j (j)}
									<dd class="wrap-anywhere clamp" data-testid="preview-fact">{value}</dd>
								{/each}
							</div>
						{/each}
					</dl>
					{#if facts.more > 0}<p class="quiet">{plural(facts.more, 'more fact')}</p>{/if}
				{/if}
			</section>
			<section>
				<h2 class="label">Found on</h2>
				{#if sites.length === 0}
					<p class="quiet">No accounts found.</p>
				{:else}
					<ul class="sites">
						{#each sites as site, i (i)}
							<li><StatusChip kind="found" iconOnly /><span class="site wrap-anywhere">{site.site_name}</span></li>
						{/each}
						{#if moreSites > 0}<li class="quiet">+ {moreSites} more</li>{/if}
					</ul>
				{/if}
			</section>
		{/if}
	</div>
	<footer class="pv-act">
		<button type="button" class="primary" onclick={onOpen}><Icon name="arrow-up-right" />Open record</button>
		<button type="button" class="danger" onclick={onDelete}><Icon name="trash" />Delete…</button>
	</footer>
</aside>

<style>
	.preview {
		position: sticky;
		top: 0;
		display: flex;
		flex-direction: column;
		min-width: 0;
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.pv-h {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		padding: var(--s-3);
		border-bottom: 1px solid var(--line);
	}
	.of {
		padding: var(--s-1) var(--s-2);
		border-bottom: 1px solid var(--line);
	}
	.of button {
		white-space: normal;
	}
	.who {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		min-width: 0;
	}
	.name {
		font-family: var(--font-mono);
		font-weight: 500;
		overflow-wrap: anywhere;
	}
	.pv-b {
		padding: var(--s-3);
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	section {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	h2.label {
		margin: 0;
		font-size: var(--t-label);
	}
	.facts {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		margin: 0;
	}
	.facts div {
		display: flex;
		flex-direction: column;
		gap: 0.1rem;
	}
	.facts dt {
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
	.facts dd {
		margin: 0;
		color: var(--ink-1);
	}
	.sites {
		display: flex;
		flex-direction: column;
		gap: 0.3rem;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sites li {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
	}
	.quiet {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.pv-act {
		display: flex;
		gap: var(--s-2);
		flex-wrap: wrap;
		padding: var(--s-3);
		border-top: 1px solid var(--line);
	}
</style>
