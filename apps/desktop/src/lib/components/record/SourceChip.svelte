<!--
  A value's sources: `3 sites: A, B +1` (the CLI's format). A button: it
  opens the source list under the value, every site with its full address
  and an explicit Open per row (an address is never a link by itself; it is
  shown, and opening it is a click). Esc closes the list and puts focus back
  on the chip. With "All sources" (S) on, the list is always open.

  The list is in the card's flow, not floating, so no ancestor can clip it.
  Site names and addresses are scanned text: interpolated only.

  `text` says something else on the button than the sites, `words` quotes each
  page, and `top` comes first in what opens.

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
	import Quote from './Quote.svelte';
	import { openLink } from './actions.ts';
	import type { Words } from '#lib/api/types.ts';
	import type { Snippet } from 'svelte';

	type Props = {
		sources: readonly string[];
		urls: ReadonlyMap<string, string | null>;
		/** "All sources": the list is shown without asking. */
		expanded?: boolean;
		corrector?: Corrector;
		/** Each source, as a correction names it. */
		accounts?: ReadonlyMap<string, AccountRef>;
		text?: string;
		words?: ReadonlyMap<string, Words | null>;
		top?: Snippet;
	};

	let { sources, urls, expanded = false, corrector, accounts, text, words, top }: Props = $props();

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

{#if sources.length === 0 && !top}
	<span class="none">no source recorded</span>
{:else}
	{#if expanded}
		{#if text}<span class="why">{text}</span>{/if}
	{:else}
		<button
			type="button"
			class="src"
			class:plain={text !== undefined}
			bind:this={chip}
			aria-expanded={open}
			aria-controls={domId(prefix, 0)}
			onclick={() => (open = !open)}
			data-testid="profile-sources"
		>
			<Icon name={text === undefined ? 'link' : open ? 'chevron-down' : 'chevron-right'} />
			<span class="wrap-anywhere">{text ?? formatSources(sources)}</span>
		</button>
	{/if}
	{#if shown && (sources.length > 0 || !expanded)}
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<ul class="list" id={domId(prefix, 0)} onkeydown={onListKeydown} data-testid={expanded ? 'profile-sources' : undefined}>
			{#if top && !expanded}<li class="top">{@render top()}</li>{/if}
			{#each sources as name (name)}
				{@const url = urls.get(name) ?? null}
				{@const account = accounts?.get(name)}
				{@const said = words?.get(name)}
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
					{#if said}<div class="said"><Quote words={said} /></div>{/if}
					{#if corrector && account && open}
						<span class="who"
							><AccountVerdict caption={top && 'This account is'} site={name} verdict={corrector.verdictOf(account)} onMark={(state) => void corrector.mark(account, state)} /></span
						>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
{/if}

<style>
	.src {
		align-self: flex-start;
		display: inline-flex;
		align-items: center;
		gap: 0.3rem;
		min-height: 0;
		padding: 0.1rem 0.2rem;
		margin-left: -0.2rem;
		background: none;
		border: 0;
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1.3 var(--font-mono);
		white-space: normal;
		text-align: left;
	}
	.src.plain {
		font-family: var(--font-sans);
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
	.why {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.list li.top {
		display: block;
	}
	.top ~ li {
		border-top: 1px solid var(--line);
		padding-top: var(--s-2);
	}
	.said {
		grid-column: 1 / -1;
		padding-top: var(--s-1);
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
