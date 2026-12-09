<!--
  The record header's ⋯ menu. Items this build cannot run stay listed,
  disabled, with their reason written under them in the menu (not in a
  tooltip, not hidden). Keyboard: the button opens it and focuses the first
  item; Up/Down move, Esc or Tab closes and returns to the button. With
  `triggerLabel` the button is a labelled one ("Export") instead of the ⋯
  icon; an available item may carry a quiet `note` under its label.
-->
<script lang="ts" module>
	import type { IconName } from '#lib/icons/paths.ts';

	export type MenuItem = {
		id: string;
		label: string;
		icon?: IconName;
		/** Set: the item is disabled and says why. */
		reason?: string;
		/** A quiet line under an available item's label. */
		note?: string;
		danger?: boolean;
		onSelect?: () => void;
	};
</script>

<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		items: readonly MenuItem[];
		label?: string;
		/** A labelled trigger instead of the ⋯ icon button. */
		triggerLabel?: string;
		triggerIcon?: IconName;
	};

	let { items, label = 'More actions', triggerLabel, triggerIcon }: Props = $props();

	const prefix = uniquePrefix('menu');
	let open = $state(false);
	let root: HTMLDivElement | undefined = $state();
	let trigger: HTMLButtonElement | undefined = $state();

	function menuItems(): HTMLElement[] {
		return Array.from(root?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? []);
	}

	function show() {
		open = true;
		queueMicrotask(() => menuItems()[0]?.focus());
	}

	function close(refocus = true) {
		open = false;
		if (refocus) trigger?.focus();
	}

	function onMenuKeydown(event: KeyboardEvent) {
		const all = menuItems();
		const at = all.indexOf(document.activeElement as HTMLElement);
		if (event.key === 'Escape') {
			event.preventDefault();
			event.stopPropagation();
			close();
		} else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			event.preventDefault();
			const step = event.key === 'ArrowDown' ? 1 : -1;
			all[(at + step + all.length) % all.length]?.focus();
		} else if (event.key === 'Home' || event.key === 'End') {
			event.preventDefault();
			(event.key === 'Home' ? all[0] : all[all.length - 1])?.focus();
		} else if (event.key === 'Tab') {
			close(false);
		}
	}

	function pick(item: MenuItem) {
		if (item.reason) return;
		close();
		item.onSelect?.();
	}

	function onWindowPointer(event: PointerEvent) {
		if (open && root && event.target instanceof Node && !root.contains(event.target)) close(false);
	}
</script>

<svelte:window onpointerdown={onWindowPointer} />

<div class="menu-root" bind:this={root}>
	{#if triggerLabel}
		<button
			type="button"
			bind:this={trigger}
			aria-haspopup="menu"
			aria-expanded={open}
			aria-controls={open ? domId(prefix, 0) : undefined}
			onclick={() => (open ? close() : show())}
		>
			{#if triggerIcon}<Icon name={triggerIcon} />{/if}{triggerLabel}<Icon name="chevron-down" />
		</button>
	{:else}
		<button
			type="button"
			class="icon"
			bind:this={trigger}
			aria-label={label}
			aria-haspopup="menu"
			aria-expanded={open}
			aria-controls={open ? domId(prefix, 0) : undefined}
			onclick={() => (open ? close() : show())}
		>
			<Icon name="more-horizontal" />
		</button>
	{/if}
	{#if open}
		<!-- svelte-ignore a11y_interactive_supports_focus -->
		<div class="menu" role="menu" id={domId(prefix, 0)} aria-label={label} onkeydown={onMenuKeydown}>
			{#each items as item, i (item.id)}
				<button
					type="button"
					role="menuitem"
					tabindex="-1"
					class:danger={item.danger}
					aria-disabled={item.reason ? 'true' : undefined}
					aria-describedby={item.reason || item.note ? domId(prefix, 1, i) : undefined}
					onclick={() => pick(item)}
				>
					<span class="row">
						{#if item.icon}<Icon name={item.icon} />{/if}
						<span>{item.label}</span>
					</span>
					{#if item.reason}<span class="reason" id={domId(prefix, 1, i)}>{item.reason}</span>
					{:else if item.note}<span class="reason" id={domId(prefix, 1, i)}>{item.note}</span>{/if}
				</button>
			{/each}
		</div>
	{/if}
</div>

<style>
	.menu-root {
		position: relative;
		display: inline-flex;
	}
	.icon {
		width: 2rem;
		padding: 0;
	}
	.menu {
		position: absolute;
		top: calc(100% + 4px);
		right: 0;
		z-index: 30;
		width: 17rem;
		display: flex;
		flex-direction: column;
		padding: var(--s-1);
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-3);
		box-shadow: var(--shadow);
	}
	.menu button {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 0.2rem;
		width: 100%;
		min-height: 2rem;
		padding: var(--s-2);
		background: none;
		border: 0;
		border-radius: var(--r-1);
		white-space: normal;
		text-align: left;
	}
	.menu button:hover:not([aria-disabled='true']),
	.menu button:focus-visible {
		background: var(--tint-accent);
	}
	.menu button[aria-disabled='true'] {
		background: none;
	}
	.menu button[aria-disabled='true']:focus-visible {
		background: var(--raise-1);
	}
	.row {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
	}
	.reason {
		font: 400 var(--t-meta) / 1.35 var(--font-sans);
		color: var(--ink-2);
		padding-left: 1.5rem;
	}
</style>
