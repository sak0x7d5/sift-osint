<!--
	Identicon (TAURI_UI_DESIGN.md 11.2-3, 11.4): a symmetric 5x5 pattern from a
	pure hash of the username, in one hue (--identicon). 25 cells with an `on`
	class; no inline style. Decorative: the username is always written beside
	it, so the pattern is aria-hidden and never carries the name itself.
-->
<script lang="ts">
	import { identiconCells } from './identicon';

	let { username, size = 'md' }: { username: string; size?: 'sm' | 'md' | 'lg' } = $props();

	const cells = $derived(identiconCells(username));
</script>

<span class="idc" class:sm={size === 'sm'} class:lg={size === 'lg'} aria-hidden="true">
	{#each cells as on, i (i)}<span class="cell" class:on></span>{/each}
</span>

<style>
	.idc {
		display: inline-grid;
		grid-template-columns: repeat(5, 1fr);
		grid-template-rows: repeat(5, 1fr);
		gap: 1px;
		width: 2rem;
		height: 2rem;
		padding: 3px;
		flex: none;
		background: var(--bg);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
	}
	.idc.lg {
		width: 4rem;
		height: 4rem;
		padding: 5px;
		gap: 2px;
	}
	.idc.sm {
		width: 1.5rem;
		height: 1.5rem;
		padding: 2px;
	}
	.on {
		background: var(--identicon);
	}
</style>
