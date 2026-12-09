<!--
	The Library strip's "Connections N" cell (TAURI_UI_DESIGN.md 6, D8). It
	looks like a KpiCell but navigates (a link, not an aria-pressed filter),
	so it is its own element. Drawn only when the feature is on and at least
	one value is shared (`showEntry`); a failed read draws nothing here, the
	Connections screen says why. N = shared values; the qualifier counts the
	usernames involved. Each number once.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import Icon from '#lib/icons/Icon.svelte';
	import { plural } from '#lib/format.ts';
	import { holderCount, showEntry } from './connections.ts';
	import { SharedFactsLoad } from './shared.svelte.ts';

	const shared = new SharedFactsLoad();

	$effect(() => {
		void shared.load();
	});

	const facts = $derived(shared.facts);
</script>

{#if facts && showEntry(facts)}
	<a class="kpi link" href={resolve('/connections')}>
		<span class="k"><span class="ic"><Icon name="link" /></span><span>Connections</span></span>
		<span class="v num">{facts.length}</span>
		<span class="q">shared by {plural(holderCount(facts), 'username')} · view</span>
	</a>
{/if}

<style>
	.kpi {
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
		padding: var(--s-3) var(--s-4);
		border-left: 1px solid var(--line);
		min-width: 0;
		color: inherit;
		text-decoration: none;
	}
	.kpi:hover {
		background: var(--raise-2);
	}
	.kpi:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.k {
		display: flex;
		align-items: center;
		gap: 0.45rem;
		font: 500 var(--t-label) / 1 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
		color: var(--ink-2);
	}
	.k :global(.icon) {
		width: 12px;
		height: 12px;
	}
	.ic {
		display: inline-flex;
		color: var(--primary);
	}
	.v {
		font: 600 1.75rem / 1 var(--font-cond);
		color: var(--ink-1);
	}
	.q {
		font: 500 var(--t-meta) / 1.3 var(--font-mono);
		letter-spacing: 0.02em;
		color: var(--primary);
	}
</style>
