<!--
	What the scan found, account first. Left the filters, then the accounts, and
	the chosen one in full on the right. Accounts whose page says something of
	their owner come first, with the words; the others are only a name. Each kind
	keeps the order it was found in, and new ones go to the end, so nothing moves
	under a click.

	Marking an account goes on to the next one without a mark. T, U and N mark
	the one that has the keyboard, and the arrows move. In a narrow window the
	account takes the list's place, with a way back.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { AccountState, SiteInfo } from '#lib/api/types.ts';
	import type { Finding } from '#lib/run/reducer.ts';
	import { ACCOUNT_STATES, stateLabel } from '#lib/corrections.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { isOtherPage, toAccounts, type Account } from './accounts';
	import { OTHER, resultRows, retryable, shortUrl, silentReason, siteKinds, type Result } from './live';

	type Props = {
		findings: readonly Finding[];
		sites: readonly SiteInfo[] | null;
		checking: boolean;
		/** What the user said of an account, by its names in the site list. */
		markOf: (sites: readonly string[]) => AccountState | null;
		onMark: (sites: readonly string[], state: AccountState | null) => void;
		onOpen: (url: string, name: string) => void;
		onCopy: (links: string[]) => void;
		onRetry: ((sites: string[]) => void) | null;
	};

	let { findings, sites, checking, markOf, onMark, onOpen, onCopy, onRetry }: Props = $props();

	type View = Result | 'other';
	const VIEWS: readonly { id: View; label: string }[] = [
		{ id: 'found', label: 'Accounts' },
		{ id: 'other', label: 'Other pages' },
		{ id: 'silent', label: 'No answer' },
		{ id: 'absent', label: 'Not there' }
	];

	let view = $state<View>('found');
	let kind = $state('');
	let query = $state('');
	let picked = $state<string | null>(null);
	/** Only matters in a narrow window, where the account takes the list's place. */
	let open = $state(false);
	/** The mark just made, so it can be taken back after the list has moved on. */
	let last = $state.raw<Account | null>(null);
	let list: HTMLElement | undefined = $state();
	let detail: HTMLElement | undefined = $state();

	const kinds = $derived(siteKinds(sites));
	const kindOf = (a: Account) => kinds.of.get(a.first.site_name) ?? OTHER;
	const found = $derived(resultRows(findings, 'found'));
	const views = $derived<Record<View, Account[]>>({
		found: toAccounts(found.filter((f) => !isOtherPage(f))),
		other: toAccounts(found.filter(isOtherPage)),
		silent: toAccounts(resultRows(findings, 'silent')),
		absent: toAccounts(resultRows(findings, 'absent'))
	});
	const all = $derived(views[view]);
	const markOn = (a: Account) => (view === 'found' ? markOf(a.sites) : null);

	const offered = $derived.by(() => {
		const count = new Map<string, number>();
		for (const a of all) count.set(kindOf(a), (count.get(kindOf(a)) ?? 0) + 1);
		return kinds.order.filter((name) => count.has(name) || name === kind).map((name) => ({ name, n: count.get(name) ?? 0 }));
	});
	const wanted = $derived(query.trim().toLowerCase());
	const words = (a: Account) => `${a.label} ${a.page?.name ?? ''} ${a.page?.about ?? ''}`.toLowerCase();
	const shown = $derived(all.filter((a) => (kind === '' || kindOf(a) === kind) && (wanted === '' || words(a).includes(wanted))));
	const telling = $derived(shown.filter((a) => a.page !== null));
	const plain = $derived(shown.filter((a) => a.page === null));
	const inOrder = $derived([...telling, ...plain]);
	const chosen = $derived(inOrder.find((a) => a.id === picked) ?? inOrder[0] ?? null);
	const marked = $derived(views.found.filter((a) => markOf(a.sites) !== null).length);

	const hasPages = $derived(view === 'found' || view === 'other');
	const links = $derived(hasPages ? shown.filter((a) => markOn(a) !== 'not_them').flatMap((a) => a.urls.filter(looksLikeUrl).slice(0, 1)) : []);
	const again = $derived(view === 'silent' ? retryable(shown.map((a) => a.first)) : []);

	function show(next: View) {
		view = next;
		kind = '';
		query = '';
		open = false;
		last = null;
		picked = next === 'found' ? (inOrder.find((a) => markOf(a.sites) === null)?.id ?? null) : null;
	}

	const current = () => list?.querySelector<HTMLElement>('[aria-current="true"]') ?? null;

	/** Where the list was, for the way back to it. */
	let scrolled = 0;
	const scroller = () => list?.closest('main') ?? null;

	async function pick(a: Account) {
		picked = a.id;
		open = true;
		last = null;
		// Beside the list it is in view already.
		if (!detail || getComputedStyle(detail).position === 'sticky') return;
		scrolled = scroller()?.scrollTop ?? 0;
		await tick();
		detail?.scrollIntoView();
	}

	async function back() {
		open = false;
		await tick();
		scroller()?.scrollTo(0, scrolled);
		current()?.focus({ preventScroll: true });
	}

	async function mark(a: Account, state: AccountState) {
		const before = markOf(a.sites);
		onMark(a.sites, before === state ? null : state);
		// A first answer goes on to the next account without one. Changing an answer stays.
		if (before !== null) {
			last = null;
			return;
		}
		last = a;
		const at = inOrder.indexOf(a);
		const next = [...inOrder.slice(at + 1), ...inOrder.slice(0, at)].find((b) => markOf(b.sites) === null);
		if (!next) return;
		const byKeyboard = list?.contains(document.activeElement);
		picked = next.id;
		await tick();
		current()?.scrollIntoView({ block: 'nearest' });
		if (byKeyboard) current()?.focus({ preventScroll: true });
	}

	async function undo(a: Account) {
		onMark(a.sites, null);
		picked = a.id;
		last = null;
		await tick();
		current()?.scrollIntoView({ block: 'nearest' });
	}

	const STEPS: ReadonlyMap<string, number> = new Map([
		['ArrowDown', 1],
		['ArrowRight', 1],
		['ArrowUp', -1],
		['ArrowLeft', -1]
	]);

	async function onKey(event: KeyboardEvent) {
		if (event.ctrlKey || event.metaKey || event.altKey || !chosen) return;
		const step = STEPS.get(event.key);
		if (step !== undefined) {
			event.preventDefault();
			const to = inOrder[inOrder.indexOf(chosen) + step];
			if (!to) return;
			picked = to.id;
			last = null;
			await tick();
			current()?.focus();
			return;
		}
		const state = ACCOUNT_STATES.find((s) => s.key.toLowerCase() === event.key.toLowerCase());
		if (!state || view !== 'found') return;
		event.preventDefault();
		await mark(chosen, state.id);
	}
</script>

{#snippet filter(label: string, n: number | null, on: boolean, press: () => void)}
	<button type="button" class="pick" aria-pressed={on} onclick={press}>{label} {#if n !== null}<span>{n}</span>{/if}</button>
{/snippet}

{#snippet said(a: Account)}
	{@const state = markOn(a)}
	{#if state}<span class="said" class:theirs={state === 'theirs'}>{stateLabel(state)}</span>{/if}
{/snippet}

<div class="body" class:open>
	<div class="side">
		<div class="views" role="group" aria-label="Result">
			{#each VIEWS as { id, label } (id)}{@render filter(label, views[id].length, view === id, () => show(id))}{/each}
		</div>
		{#if sites !== null && all.length > 0}
			<div class="kinds" role="group" aria-label="Kind of site">
				{@render filter('All kinds', null, kind === '', () => (kind = ''))}
				{#each offered as { name, n } (name)}{@render filter(name, n, kind === name, () => (kind = name))}{/each}
			</div>
		{/if}
	</div>

	<div class="list" bind:this={list}>
		{#if all.length > 0}
			<div class="tools">
				<input type="search" aria-label="Find" placeholder={hasPages ? 'Find a site, name or word' : 'Find a site'} spellcheck="false" bind:value={query} />
				{#if sites !== null}
					<select aria-label="Kind of site" bind:value={kind}>
						<option value="">All kinds</option>
						{#each offered as { name, n } (name)}<option value={name}>{name} ({n})</option>{/each}
					</select>
				{/if}
				{#if !checking && links.length > 0}
					<button type="button" onclick={() => onCopy(links)}><Icon name="copy" />Copy {links.length} {links.length === 1 ? 'link' : 'links'}</button>
				{:else if !checking && onRetry && again.length > 0}
					<button type="button" onclick={() => onRetry(again)}><Icon name="refresh-cw" />Check {again.length} again</button>
				{/if}
			</div>
		{/if}
		{#if view === 'silent' && shown.length > 0}<p>These sites gave no answer, so an account may still be there.</p>{/if}
		{#if shown.length === 0}
			<p>
				{#if all.length > 0}Nothing matches.
				{:else if view !== 'found'}{checking ? 'None yet.' : 'None.'}
				{:else if checking}No account yet.
				{:else}
					No account under this name.
					{#if views.silent.length > 0}
						<button type="button" class="link" onclick={() => show('silent')}>{views.silent.length} {views.silent.length === 1 ? 'site' : 'sites'} gave no answer</button>
					{/if}
				{/if}
			</p>
		{/if}
		{#if telling.length > 0}
			<ul class="cards" class:live={checking}>
				{#each telling as a (a.id)}
					<li>
						<button type="button" class="card" class:off={markOn(a) === 'not_them'} aria-current={chosen === a} onclick={() => pick(a)} onkeydown={onKey}>
							<span class="site"><span class="name">{a.label}</span>{@render said(a)}</span>
							{#if a.page?.name}<span class="who">{a.page.name}</span>{/if}
							{#if a.page?.about}<span class="about">{a.page.about}</span>{/if}
						</button>
					</li>
				{/each}
			</ul>
		{/if}
		{#if plain.length > 0}
			{#if telling.length > 0}<h2>No name or bio on the page</h2>{/if}
			<ul class="tiles" class:live={checking}>
				{#each plain as a (a.id)}
					<li>
						<button type="button" class="tile" class:off={markOn(a) === 'not_them'} aria-current={chosen === a} onclick={() => pick(a)} onkeydown={onKey}>
							<span class="name">{a.label}</span>{@render said(a)}
						</button>
					</li>
				{/each}
			</ul>
		{/if}
	</div>

	{#if chosen}
		{@const a = chosen}
		{@const urls = a.urls.filter(looksLikeUrl)}
		<aside bind:this={detail} aria-label={a.label}>
			<button type="button" class="back ghost" onclick={back}><Icon name="chevron-left" />Back</button>
			<h2>{a.label}</h2>
			{#if a.page}
				<div class="says">
					{#if a.page.name}<b>{a.page.name}</b>{/if}
					{#if a.page.about}<p>{a.page.about}</p>{/if}
				</div>
			{:else if view === 'silent'}<p class="soft">{silentReason(a.first)}</p>
			{/if}
			{#if urls.length > 0}
				<div class="address wrap-anywhere">{#each urls as url (url)}<p>{shortUrl(url)}</p>{/each}</div>
				<div class="do">
					<button type="button" onclick={() => onOpen(urls[0] ?? '', a.label)}><Icon name="arrow-up-right" />Open page</button>
					<button type="button" onclick={() => onCopy(urls)}><Icon name="copy" />{urls.length > 1 ? 'Copy links' : 'Copy link'}</button>
				</div>
			{/if}
			{#if view === 'found'}
				<div class="ask">
					<div class="question">
						<span id="whose-account">Whose account is it?</span>
						{#if marked > 0}<span class="soft">{marked} of {views.found.length}</span>{/if}
					</div>
					<div class="states" role="group" aria-labelledby="whose-account">
						{#each ACCOUNT_STATES as state (state.id)}
							<button
								type="button"
								class:theirs={state.id === 'theirs'}
								aria-pressed={markOf(a.sites) === state.id}
								aria-keyshortcuts={state.key}
								onclick={() => mark(a, state.id)}>{state.label}</button
							>
						{/each}
					</div>
					<p class="last" role="status">
						{#if last}
							{@const before = last}
							{@const state = markOf(before.sites)}
							{#if state}
								{before.label}: {stateLabel(state)}
								<button type="button" class="link" onclick={() => undo(before)}>Undo</button>
							{/if}
						{/if}
					</p>
				</div>
			{/if}
		</aside>
	{/if}
</div>

<style>
	p {
		margin: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.soft {
		color: var(--ink-2);
	}
	.body {
		display: grid;
		grid-template-columns: 9.5rem minmax(0, 1fr) 20rem;
		gap: var(--s-5);
		align-items: start;
		/* Names without a box of their own are not read over the grid. */
		background: var(--bg);
	}
	.side,
	aside {
		position: sticky;
		top: 0;
		max-height: calc(100vh - 5rem);
		overflow-y: auto;
	}

	/* ------------------------------------------------------------ filters */
	.pick {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-2);
		width: 100%;
		min-height: 2rem;
		padding: 0 10px;
		border: 0;
		background: none;
		font-weight: 400;
		text-align: left;
		color: var(--ink-1);
		outline-offset: -2px;
	}
	.pick span {
		color: var(--ink-2);
		font-variant-numeric: tabular-nums;
	}
	.pick:hover {
		background: var(--raise-2);
	}
	.pick[aria-pressed='true'] {
		background: var(--tint-accent);
		font-weight: 500;
	}
	.kinds {
		margin-top: var(--s-3);
		border-top: 1px solid var(--line);
		padding-top: var(--s-3);
	}

	/* ----------------------------------------------------------- accounts */
	.tools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2) var(--s-3);
		margin-bottom: var(--s-4);
	}
	.tools input {
		flex: 1 1 10rem;
		min-width: 0;
	}
	.tools select {
		display: none;
		flex: 1 1 8rem;
	}
	.list > p {
		margin-bottom: var(--s-4);
		color: var(--ink-2);
	}
	.list h2 {
		padding-left: 14px;
		margin: var(--s-5) 0 var(--s-3);
		font: 400 var(--t-dense) / 1.3 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-2);
	}
	.cards {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(17rem, 100%), 1fr));
		gap: var(--s-3);
	}
	.cards li {
		display: flex;
	}
	.card,
	.tile {
		width: 100%;
		border-radius: var(--r-2);
		font: 400 var(--t-cell) / 1.4 var(--font-sans);
		text-align: left;
		color: var(--ink-1);
	}
	.card {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-content: start;
		gap: 1px;
		height: auto;
		padding: 12px 14px;
		white-space: normal;
		background: var(--surface);
		border: 1px solid var(--line);
	}
	.site {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--s-2);
		font-size: 1rem;
		font-weight: 600;
	}
	.who {
		overflow-wrap: anywhere;
	}
	.about {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
		overflow-wrap: anywhere;
		color: var(--ink-2);
	}
	.tiles {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(10.5rem, 1fr));
		gap: var(--s-1) var(--s-2);
	}
	.tile {
		display: flex;
		align-items: center;
		justify-content: flex-start;
		gap: 10px;
		min-height: 2.25rem;
		padding: 0 14px;
		background: none;
		border: 1px solid transparent;
	}
	.name {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.card:hover,
	.tile:hover {
		background: var(--raise-2);
	}
	.card[aria-current='true'],
	.tile[aria-current='true'] {
		border-color: var(--primary);
		background: var(--tint-accent);
	}
	.off .name,
	.off .who,
	.off .about {
		opacity: 0.5;
	}
	.said {
		flex: none;
		font-size: var(--t-dense);
		font-weight: 400;
		color: var(--ink-2);
	}
	.said.theirs {
		color: var(--st-found);
	}
	/* A new account fades in where it stays. */
	.live li {
		animation: land 500ms var(--ease);
	}
	@keyframes land {
		from {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.live li {
			animation: none;
		}
	}

	/* ------------------------------------------------- the chosen account */
	aside {
		display: grid;
		gap: var(--s-4);
		padding: 20px;
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.back {
		display: none;
		justify-self: start;
	}
	aside h2 {
		margin: 0;
		font: 600 1.25rem / 1.25 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-1);
		overflow-wrap: anywhere;
	}
	.says {
		overflow-wrap: anywhere;
	}
	.says b {
		font-weight: 500;
	}
	.says p {
		margin-top: 2px;
		line-height: 1.5;
	}
	.address {
		font: 400 var(--t-dense) / 1.5 var(--font-mono);
		color: var(--ink-2);
	}
	.do {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
	}
	.do button {
		flex: 1 1 auto;
		justify-content: center;
	}
	.ask {
		display: grid;
		gap: var(--s-2);
		border-top: 1px solid var(--line);
		padding-top: var(--s-4);
	}
	.question {
		display: flex;
		justify-content: space-between;
		gap: var(--s-2);
		font-variant-numeric: tabular-nums;
	}
	/* The line keeps its place, so the buttons never move. */
	.last {
		min-height: 1.5rem;
		line-height: 1.5rem;
		color: var(--ink-2);
	}
	.states {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
	}
	.states button {
		justify-content: center;
		margin-left: -1px;
		padding: 0 var(--s-1);
		border-radius: 0;
	}
	.states button:first-child {
		margin-left: 0;
		border-radius: var(--r-1) 0 0 var(--r-1);
	}
	.states button:last-child {
		border-radius: 0 var(--r-1) var(--r-1) 0;
	}
	.states [aria-pressed='true'] {
		position: relative;
		border-color: var(--ink-2);
		background: var(--raise-2);
		font-weight: 600;
	}
	.states .theirs[aria-pressed='true'] {
		border-color: var(--st-found);
		color: var(--st-found);
	}

	/* ------------------------------------------------- half a screen wide */
	@container (max-width: 1000px) {
		.body {
			grid-template-columns: minmax(0, 1fr) 17rem;
			gap: var(--s-4);
		}
		.side {
			position: static;
			max-height: none;
			grid-column: 1 / -1;
		}
		.views {
			display: flex;
			flex-wrap: wrap;
			gap: 0 20px;
		}
		.pick {
			width: auto;
			padding: 0;
			border-bottom: 2px solid transparent;
			border-radius: 0;
		}
		.pick:hover,
		.pick[aria-pressed='true'] {
			background: none;
		}
		.pick[aria-pressed='true'] {
			border-color: var(--primary);
		}
		.kinds {
			display: none;
		}
		.tools select {
			display: block;
		}
	}
	@container (max-width: 640px) {
		.body {
			grid-template-columns: minmax(0, 1fr);
		}
		aside {
			display: none;
			position: static;
			max-height: none;
		}
		.back {
			display: flex;
		}
		.open aside {
			display: grid;
		}
		.open .list,
		.open .side {
			display: none;
		}
	}
</style>
