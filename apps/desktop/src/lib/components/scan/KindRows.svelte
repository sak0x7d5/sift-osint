<!--
	The scan by kind of site: a row each for social, gaming, coding and so on,
	with one square per site and the accounts found there by name. It shows
	where in someone's life a name turns up, and where nothing is known yet.

	Two colours carry meaning: green is an account, blue is a site being asked
	or due to be asked again. Everything else is grey, told apart by shape.
	While the scan runs each row also names the site it has waited for longest.

	Accounts are links to open while the scan goes on, so rows must not move
	under the pointer: new names wait while it moves over them.
	Site names and addresses are data: text only, opened through the caller
	(openExternal), never an href, and only for an http(s) address.
-->
<script lang="ts">
	import type { Finding } from '#lib/run/reducer.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { noneLine, shortUrl, squareWord, type KindRow, type Square } from './live';

	type Props = {
		rows: readonly KindRow[];
		/** The run clock in ms while sites are being checked, else null. */
		now: number | null;
		/** Room for the address under each name. */
		roomy?: boolean;
		/** Only accounts on sites whose name holds this (lower case). */
		wanted?: string;
		onOpen: (url: string, name: string) => void;
	};

	let { rows, now, roomy = false, wanted = '', onOpen }: Props = $props();

	/** A site that has been out this long shows for how long. */
	const SLOW = 5_000;
	/** The pointer has to rest this long before new names may move a row. */
	const REST = 1_200;

	let held = $state<ReadonlySet<string> | null>(null);
	let timer: ReturnType<typeof setTimeout> | undefined;
	function hold() {
		if (now === null) return;
		held ??= new Set(rows.flatMap((row) => row.accounts.map((f) => f.id)));
		clearTimeout(timer);
		timer = setTimeout(() => release(), REST);
	}
	function release() {
		clearTimeout(timer);
		held = null;
	}
	$effect(() => () => clearTimeout(timer));

	const listed = (accounts: readonly Finding[]) =>
		accounts.filter((f) => (held === null || held.has(f.id)) && (wanted === '' || f.site_name.toLowerCase().includes(wanted)));

	/** Near the right edge of the window an address opens to the left. */
	let flip = $state(false);
	function aim(event: Event) {
		const name = event.target instanceof Element ? event.target.closest('.acct') : null;
		if (name) flip = name.getBoundingClientRect().left + 400 > innerWidth;
	}

	/** The square under the pointer, as "row:place". */
	let here = $state<string | null>(null);
	const at = (event: Event) =>
		(event.target instanceof Element ? event.target.closest<HTMLElement>('[data-i]')?.dataset.i : undefined) ?? null;
	function open(event: MouseEvent) {
		const [r, i] = (at(event) ?? '').split(':');
		const square: Square | undefined = rows[Number(r)]?.squares[Number(i)];
		if (square?.name && square.url && looksLikeUrl(square.url)) onOpen(square.url, square.name);
	}
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<ul class="rows" class:live={now !== null} class:roomy>
	{#each rows as row, r (row.name)}
		{@const accounts = listed(row.accounts)}
		{#if wanted === '' || accounts.length > 0}
			<li class="row" class:some={row.accounts.length > 0}>
				<span class="kind">{row.name}</span>
				<!-- Every answered site is a named button in the lists. -->
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<div class="squares" aria-hidden="true" onpointerover={(e) => (here = at(e))} onpointerleave={() => (here = null)} onclick={open}>
					{#each row.squares as square, i (i)}
						<span class="sq" data-k={square.kind} data-i="{r}:{i}" class:link={square.url !== null}
							>{#if here === `${r}:${i}`}<span class="tipx"><b>{square.name ?? 'A site'}</b> {squareWord(square.kind, square.again)}</span>{/if}</span
						>
					{/each}
				</div>
				<!-- svelte-ignore a11y_no_static_element_interactions -->
				<div class="found" class:flip onpointermove={hold} onpointerleave={release} onpointerover={aim} onfocusin={aim}>
					{#if accounts.length > 0}
						<ul class="accounts" aria-label="{row.name}: accounts found">
							{#each accounts as f (f.id)}
								<li>
									{#if f.url && looksLikeUrl(f.url)}
										{@const url = f.url}
										<button type="button" class="acct" onclick={() => onOpen(url, f.site_name)}
											><span class="name">{f.site_name}</span>{#if roomy}<small>{shortUrl(url)}</small>{:else}<span class="peek">{shortUrl(url)}</span>{/if}</button
										>
									{:else}
										<span class="acct"><span class="name">{f.site_name}</span></span>
									{/if}
								</li>
							{/each}
						</ul>
					{:else if now === null}
						<span class="none">{noneLine(row)}</span>
					{/if}
				</div>
				{#if now !== null}
					<!-- Names that change every second are noise to a screen reader. -->
					<span class="asking" aria-hidden="true">
						{#if row.asking}
							{@const out = now - row.asking.since_at}
							<span class="sq" data-k="running"></span><span class="name">{row.asking.site_name}</span>
							{#if out > SLOW}<em>{Math.floor(out / 1000)}s</em>{/if}
						{/if}
					</span>
				{/if}
			</li>
		{/if}
	{/each}
</ul>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.row {
		display: grid;
		grid-template-columns: 5.5rem 19.5rem minmax(0, 1fr);
		gap: 0 var(--s-5);
		align-items: start;
		padding: 3px 0;
		font: 400 var(--t-body) / 1.25rem var(--font-sans);
	}
	.live .row {
		grid-template-columns: 5.5rem 19.5rem minmax(0, 1fr) 10rem;
	}
	.kind {
		color: var(--ink-2);
	}
	.some .kind {
		color: var(--ink-1);
		font-weight: 500;
	}
	.squares {
		display: flex;
		flex-wrap: wrap;
		gap: 2px;
		padding: 6px 0;
	}
	.squares .sq {
		width: 8px;
		height: 8px;
	}
	.link {
		cursor: pointer;
	}
	.squares .sq:hover {
		outline: 1px solid var(--ink-1);
		outline-offset: 1px;
	}
	.accounts {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--s-4);
	}
	.accounts li {
		min-width: 0;
		max-width: 100%;
	}
	.acct {
		position: relative;
		display: block;
		width: auto;
		max-width: 100%;
		min-height: 0;
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		font-weight: 500;
		color: var(--ink-1);
		text-align: left;
	}
	.name {
		display: block;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	button.acct:hover .name {
		color: var(--primary);
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	/* A new account arrives green and settles to the colour of the others. */
	.live .acct {
		animation: arrive 4s var(--ease);
	}
	@keyframes arrive {
		0%,
		40% {
			color: var(--st-found);
		}
	}
	.flip .peek {
		left: auto;
		right: 0;
	}
	.roomy .accounts {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(15rem, 100%), 1fr));
		gap: 6px var(--s-5);
	}
	small {
		display: block;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: 400 var(--t-dense) / 1.35 var(--font-mono);
		color: var(--ink-2);
	}
	.none {
		color: var(--ink-2);
	}
	.asking {
		display: flex;
		align-items: center;
		gap: 7px;
		min-width: 0;
		height: 1.25rem;
		font-size: var(--t-dense);
		color: var(--ink-2);
	}
	.asking .sq {
		width: 8px;
		height: 8px;
	}
	em {
		margin-left: auto;
		font-style: normal;
		font-variant-numeric: tabular-nums;
	}
	.tipx {
		position: absolute;
		z-index: 5;
		left: 0;
		bottom: calc(100% + 6px);
		width: max-content;
		max-width: 22rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		pointer-events: none;
		padding: 5px 9px;
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		background: var(--panel);
		color: var(--ink-2);
		font: 400 var(--t-dense) / 1.3 var(--font-sans);
		box-shadow: var(--shadow);
	}
	.tipx b {
		color: var(--ink-1);
		font-weight: 500;
	}
	/* The card is the container. First the waiting names go, then the squares
	   move above the accounts. */
	@container (max-width: 820px) {
		.live .row,
		.row {
			grid-template-columns: 5.5rem 13.4rem minmax(0, 1fr);
		}
		.asking {
			display: none;
		}
	}
	@container (max-width: 560px) {
		.live .row,
		.row {
			grid-template-columns: 5.5rem minmax(0, 1fr);
		}
		.found {
			grid-column: 2;
		}
	}
</style>
