<!--
  Usernames that may be one person, because their stored pages point at each
  other. Every one says why, in words the user can check on that page, and
  nothing is linked until the user says so. Two usernames that are already in
  two different people are shown as a note without a button: which of the two
  people is right is not something to answer with one click.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import { plural } from '#lib/format.ts';
	import type { Suggestion } from '#lib/people.ts';

	type Props = {
		suggestions: readonly Suggestion[];
		/** The one being added right now. */
		busy: string | null;
		onCreate: (usernames: string[]) => void;
		onAdd: (suggestion: Suggestion & { kind: 'add' }) => void;
		onHide: (key: string) => void;
	};
	let { suggestions, busy, onCreate, onAdd, onHide }: Props = $props();

	const LIMIT = 3;
	let all = $state(false);
	const shown = $derived(all ? suggestions : suggestions.slice(0, LIMIT));
</script>

{#snippet name(username: string)}
	<span class="u"><Identicon {username} size="sm" /><span class="mono wrap-anywhere">{username}</span></span>
{/snippet}

<section class="panel" aria-label="Suggested links">
	<header class="panel-h">
		<h2 class="label">May be the same person</h2>
		<span class="meta">Found in the pages you already scanned. Nothing is linked until you say so.</span>
	</header>
	<ul>
		{#each shown as item (item.key)}
			<li data-testid="suggestion">
				<div class="what">
					<div class="pair">
						{#if item.kind === 'add'}
							{@render name(item.username)}
							<span class="meta">and</span>
							<strong class="wrap-anywhere">{item.person}</strong>
						{:else}
							{@render name(item.usernames[0])}
							<span class="meta">and</span>
							{@render name(item.usernames[1])}
						{/if}
					</div>
					<ul class="why">
						{#each item.reasons as reason, i (i)}<li class="wrap-anywhere">{reason.text}</li>{/each}
					</ul>
					{#if item.kind === 'conflict'}
						<p class="note wrap-anywhere">
							{item.usernames[0]} is in {item.people[0]} and {item.usernames[1]} is in {item.people[1]}. If they are one person, remove one of
							them there first.
						</p>
					{/if}
				</div>
				<div class="act">
					{#if item.kind === 'create'}
						<button type="button" onclick={() => onCreate([...item.usernames])}><Icon name="users" />Create a person</button>
					{:else if item.kind === 'add'}
						<button type="button" disabled={busy === item.key} onclick={() => onAdd(item)}
							><Icon name="link" /><span class="to">Add to {item.person}</span></button
						>
					{/if}
					<button type="button" class="ghost" onclick={() => onHide(item.key)}>Hide</button>
				</div>
			</li>
		{/each}
	</ul>
	{#if suggestions.length > LIMIT}
		<button type="button" class="ghost sm more" aria-expanded={all} onclick={() => (all = !all)}>
			<Icon name={all ? 'chevron-up' : 'chevron-down'} />{all ? 'Show fewer' : `Show ${plural(suggestions.length - LIMIT, 'more', 'more')}`}
		</button>
	{/if}
</section>

<style>
	.panel {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-left: 3px solid var(--primary);
		border-radius: var(--r-2);
	}
	.panel-h {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--s-1) var(--s-3);
		padding: var(--s-3) var(--s-4);
	}
	.panel-h h2 {
		margin: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.panel > ul > li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: var(--s-2) var(--s-4);
		align-items: center;
		padding: var(--s-3) var(--s-4);
		border-top: 1px solid var(--line);
	}
	.what {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
	}
	.pair {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2) var(--s-3);
	}
	.u {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		min-width: 0;
	}
	.mono {
		font-family: var(--font-mono);
		font-weight: 500;
	}
	.why {
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
		color: var(--ink-2);
	}
	.meta,
	.note {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.act {
		display: flex;
		gap: var(--s-1);
	}
	.to {
		overflow: hidden;
		text-overflow: ellipsis;
		max-width: 14rem;
		line-height: 1.3;
	}
	.more {
		margin: 0 var(--s-2) var(--s-2);
	}
	@media (max-width: 760px) {
		.panel > ul > li {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
