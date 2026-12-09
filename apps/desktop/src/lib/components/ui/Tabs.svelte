<!--
	Underline tabs with bracket counts: ACCOUNTS [9] (TAURI_UI_DESIGN.md 11.3).
	role=tablist, roving tabindex: arrows (and Home/End) move focus, Enter or
	Space selects (manual activation, so arrowing past a heavy tab does not load
	it). The caller renders the panel; to link it, pass `idPrefix` (from
	uniquePrefix) and give the panel
	  role="tabpanel" aria-labelledby={domId(idPrefix, selectedIndex)}
	Screen-level shortcuts (Ctrl+Left/Right on the record) stay the screen's.
-->
<script lang="ts" module>
	import type { IconName } from '#lib/icons/paths.ts';

	export type TabItem = { id: string; label: string; count?: number; icon?: IconName; disabled?: boolean };
</script>

<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		tabs: readonly TabItem[];
		selected: string;
		onSelect: (id: string) => void;
		label: string;
		idPrefix?: string;
	};

	let { tabs, selected, onSelect, label, idPrefix }: Props = $props();

	const ownPrefix = uniquePrefix('tabs');
	const prefix = $derived(idPrefix ?? ownPrefix);
	let list: HTMLDivElement | undefined = $state();
	let focused = $state(-1);

	const selectedIndex = $derived(tabs.findIndex((t) => t.id === selected));
	// The one tab in the Tab order: the focused one while arrowing, else the selected one.
	const rover = $derived(focused >= 0 && focused < tabs.length ? focused : Math.max(0, selectedIndex));

	function focusTab(index: number) {
		focused = index;
		list?.querySelectorAll<HTMLElement>('[role="tab"]')[index]?.focus();
	}

	function step(from: number, by: number): number {
		const n = tabs.length;
		for (let k = 1; k <= n; k++) {
			const i = (((from + by * k) % n) + n) % n;
			if (!tabs[i]?.disabled) return i;
		}
		return from;
	}

	function onKeydown(event: KeyboardEvent, index: number) {
		if (event.ctrlKey || event.metaKey || event.altKey) return;
		let to = -1;
		if (event.key === 'ArrowRight') to = step(index, 1);
		else if (event.key === 'ArrowLeft') to = step(index, -1);
		else if (event.key === 'Home') to = step(-1, 1);
		else if (event.key === 'End') to = step(tabs.length, -1);
		if (to >= 0) {
			event.preventDefault();
			focusTab(to);
		}
	}
</script>

<div class="tabs" role="tablist" aria-label={label} bind:this={list}>
	{#each tabs as tab, i (tab.id)}
		<button
			type="button"
			class="tab"
			role="tab"
			id={domId(prefix, i)}
			aria-selected={tab.id === selected}
			tabindex={i === rover ? 0 : -1}
			disabled={tab.disabled}
			onclick={() => onSelect(tab.id)}
			onkeydown={(event) => onKeydown(event, i)}
			onfocus={() => (focused = i)}
			onblur={() => (focused = -1)}
		>
			{#if tab.icon}<Icon name={tab.icon} />{/if}
			<span>{tab.label}</span>
			{#if tab.count !== undefined}<span class="count num">{tab.count}</span>{/if}
		</button>
	{/each}
</div>

<style>
	.tabs {
		display: flex;
		gap: var(--s-1);
		border-bottom: 1px solid var(--line);
		overflow-x: auto;
		/* Still scrolls when the tabs do not fit; the bar itself stays out of sight. */
		scrollbar-width: none;
	}
	.tabs::-webkit-scrollbar {
		display: none;
	}
	.tab {
		min-height: 0;
		gap: var(--s-2);
		background: none;
		border: 0;
		border-bottom: 2px solid transparent;
		border-radius: 0;
		margin-bottom: -1px;
		padding: var(--s-3) var(--s-3) 0.7rem;
		color: var(--ink-2);
		font: 500 var(--t-meta) / 1 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
	}
	.tab:hover:not(:disabled) {
		color: var(--ink-1);
		border-color: transparent;
		border-bottom-color: var(--line-strong);
	}
	.tab[aria-selected='true'],
	.tab[aria-selected='true']:hover {
		color: var(--ink-1);
		border-bottom-color: var(--primary);
	}
	.tab[aria-selected='true'] :global(.icon) {
		color: var(--primary);
	}
	.tab:disabled {
		background: none;
	}
	.count {
		font-size: var(--t-label);
		color: var(--ink-2);
	}
	.count::before {
		content: '[';
	}
	.count::after {
		content: ']';
	}
</style>
