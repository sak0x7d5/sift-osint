<!--
  A value's sources: `3 sites: A, B +1` (the CLI's format). A button: it
  opens the source list under the value, every site with its full address
  and an explicit Open per row (an address is never a link by itself; it is
  shown, and opening it is a click). Esc closes the list and puts focus back
  on the chip. With "All sources" (S) on, the list is always open.

  The list is in the card's flow, not floating, so no ancestor can clip it.
  Site names and addresses are scanned text: interpolated only.

  With a `corrector`, each site in the list can be marked Theirs, Unsure or
  Not them, which moves every fact it gave.
-->
<script lang="ts">
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { formatSources, looksLikeUrl } from '#lib/profile.ts';
	import type { AccountRef } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import AccountVerdict from './AccountVerdict.svelte';
	import { openLink } from './actions.ts';

	type Props = {
		sources: readonly string[];
		urls: ReadonlyMap<string, string | null>;
		/** "All sources": the list is shown without asking. */
		expanded?: boolean;
		corrector?: Corrector;
		/** Each source, as a correction names it. */
		accounts?: ReadonlyMap<string, AccountRef>;
	};

	let { sources, urls, expanded = false, corrector, accounts }: Props = $props();

	const prefix = uniquePrefix('src');
	let open = $state(false);
	let chip: HTMLButtonElement | undefined = $state();
	const shown = $derived(expanded || open);

	function onListKeydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || expanded) return;
		event.preventDefault();
		event.stopPropagation();
		open = false;
		chip?.focus();
	}
</script>

{#if sources.length === 0}
	<span class="none">no source recorded</span>
{:else}
	{#if !expanded}
		<button
			type="button"
			class="src"
			bind:this={chip}
			aria-expanded={open}
			aria-controls={domId(prefix, 0)}
			onclick={() => (open = !open)}
			data-testid="profile-sources"
		>
			<Icon name="link" />
			<span class="names">{formatSources(sources)}</span>
		</button>
	{/if}
	{#if shown}
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<ul class="list" id={domId(prefix, 0)} onkeydown={onListKeydown} data-testid={expanded ? 'profile-sources' : undefined}>
			{#each sources as name (name)}
				{@const url = urls.get(name) ?? null}
				{@const account = accounts?.get(name)}
				<li>
					<span class="site wrap-anywhere">{name}</span>
					{#if url}
						<span class="url wrap-anywhere">{url}</span>
						{#if looksLikeUrl(url)}
							<button type="button" class="sm open" onclick={() => void openLink(url)} aria-label="Open {url} in your browser"
								><Icon name="arrow-up-right" />Open</button
							>
						{/if}
					{:else}
						<span class="url none">no address stored</span>
					{/if}
					{#if corrector && account && open}
						<span class="who"
							><AccountVerdict site={name} verdict={corrector.verdictOf(account)} onMark={(state) => void corrector.mark(account, state)} /></span
						>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
{/if}

<style>
	.src {
		justify-self: start;
		display: inline-flex;
		max-width: 100%;
		align-items: center;
		gap: 0.3rem;
		min-height: 0;
		padding: 0.1rem 0.2rem;
		margin-left: -0.2rem;
		background: none;
		border: 0;
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1.3 var(--font-mono);
		text-align: left;
	}
	/* One line: the count leads, and opening the chip lists every site. */
	.names {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.src:hover:not(:disabled) {
		color: var(--primary);
		border-color: transparent;
	}
	.src[aria-expanded='true'] {
		color: var(--ink-1);
	}
	.list {
		list-style: none;
		margin: var(--s-1) 0 0;
		padding: var(--s-2);
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		border: 1px solid var(--line);
		border-radius: var(--r-1);
		background: var(--raise-2);
	}
	.list li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 0.15rem var(--s-2);
		align-items: center;
	}
	.site {
		grid-column: 1;
		font-size: var(--t-meta);
		color: var(--ink-1);
		font-weight: 500;
	}
	.url {
		grid-column: 1;
		font: 400 var(--t-meta) / 1.35 var(--font-mono);
		color: var(--ink-2);
	}
	.who {
		grid-column: 1 / -1;
		padding-top: var(--s-1);
	}
	.open {
		grid-column: 2;
		grid-row: 1 / span 2;
	}
	.none {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
</style>
