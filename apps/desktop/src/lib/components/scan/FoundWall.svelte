<!--
	The accounts found so far, while the scan runs: one card each, in the order
	they were found, the newest marked. A card flies in from its site's place on
	the live board. Opens through the caller (openExternal), never an href, and
	only for an http(s) address. Site names are data: text only.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { Check, Finding } from '#lib/run/reducer.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { shortUrl } from './live';

	type Props = { rows: readonly Finding[]; checks: readonly Check[]; onOpen: (url: string, name: string) => void };
	let { rows, checks, onOpen }: Props = $props();

	function fly(node: HTMLElement, name: string) {
		if (typeof node.animate !== 'function' || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		const index = checks.findIndex((c) => c.site_name === name);
		const seat = index === -1 ? null : document.querySelector(`[data-n="${index}"]`);
		if (!seat) return;
		const from = seat.getBoundingClientRect();
		const to = node.getBoundingClientRect();
		node.animate(
			[
				{ transform: `translate(${from.left - to.left}px, ${from.top - to.top}px) scale(.8)`, opacity: 0.2 },
				{ transform: 'none', opacity: 1 }
			],
			{ duration: 620, easing: 'cubic-bezier(.2,.8,.2,1)' }
		);
	}
</script>

<ul class="wall" aria-label="Accounts found so far">
	{#each rows as row (row.id)}
		<li use:fly={row.site_name}>
			{#if row.url && looksLikeUrl(row.url)}
				{@const url = row.url}
				<button type="button" class="acct" onclick={() => onOpen(url, row.site_name)}
					><span class="sq" data-k="found"></span><span class="name">{row.site_name}</span><span class="go"><Icon name="arrow-up-right" /></span><span class="peek">{shortUrl(url)}</span></button
				>
			{:else}
				<span class="acct"><span class="sq" data-k="found"></span><span class="name">{row.site_name}</span></span>
			{/if}
		</li>
	{:else}
		<li class="none">Accounts appear here as soon as they are found.</li>
	{/each}
</ul>

<style>
	.wall {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(188px, 1fr));
		gap: 6px;
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		min-width: 0;
	}
	.none {
		grid-column: 1 / -1;
		padding: var(--s-2) 0;
		color: var(--ink-2);
	}
	.acct {
		position: relative;
		display: flex;
		align-items: center;
		justify-content: flex-start;
		gap: 7px;
		width: 100%;
		height: 2.125rem;
		min-height: 0;
		padding: 0 var(--s-2);
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-1);
		font: 500 var(--t-body) / 1.25 var(--font-sans);
		color: var(--ink-1);
		text-align: left;
	}
	.acct .sq {
		width: 8px;
		height: 8px;
		box-shadow: none;
	}
	.name {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.go {
		position: absolute;
		right: var(--s-2);
		display: inline-flex;
		opacity: 0;
		background: var(--surface);
		box-shadow: -8px 0 6px var(--surface);
	}
	.acct:hover .go,
	.acct:focus-visible .go {
		opacity: 1;
		color: var(--primary);
	}
	li:last-child .acct {
		border-color: color-mix(in srgb, var(--st-found) 60%, var(--line));
		background: color-mix(in srgb, var(--st-found) 9%, var(--surface));
	}
	li button.acct:hover {
		border-color: var(--primary);
	}
</style>
