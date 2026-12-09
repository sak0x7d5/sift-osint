<!--
	Drawer (TAURI_UI_DESIGN.md 5.6): a right-side detail panel. NON-modal: the
	rest of the screen stays usable, so there is no focus trap. On open, focus
	moves to the drawer's heading; on close it goes back to whatever had it.
	Esc closes (unless something inside already handled it, e.g. an open Dialog,
	which stops the event). The caller places it, normally as the last column of
	a grid; under 760px it becomes a full-width sheet over the screen.
	It carries the corner ticks: the drawer is the panel that matters while open.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';

	type Props = {
		open: boolean;
		title: string;
		onClose: () => void;
		children: Snippet;
		actions?: Snippet;
	};

	let { open, title, onClose, children, actions }: Props = $props();

	const prefix = uniquePrefix('drawer');
	let heading: HTMLHeadingElement | undefined = $state();

	$effect(() => {
		if (!open || !heading) return;
		const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		heading.focus();
		return () => {
			if (previous && previous.isConnected) previous.focus();
		};
	});

	function onWindowKeydown(event: KeyboardEvent) {
		if (!open || event.key !== 'Escape' || event.defaultPrevented) return;
		event.preventDefault();
		onClose();
	}
</script>

<svelte:window onkeydown={onWindowKeydown} />

{#if open}
	<aside class="drawer tick" aria-labelledby={domId(prefix, 0)}>
		<header class="head">
			<h2 id={domId(prefix, 0)} tabindex="-1" bind:this={heading}>{title}</h2>
			<button type="button" class="ghost sm close" aria-label="Close details" onclick={onClose}>
				<Icon name="x" />
				<kbd aria-hidden="true">Esc</kbd>
			</button>
		</header>
		<div class="body">{@render children()}</div>
		{#if actions}<footer class="actions">{@render actions()}</footer>{/if}
	</aside>
{/if}

<style>
	.drawer {
		display: flex;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
		min-height: 2.25rem;
	}
	/* The title is often data (a site name): its case is kept, so not the
	 * global h2's mono caps. */
	h2 {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
		font: 600 var(--t-title) / 1.3 var(--font-sans);
		letter-spacing: normal;
		text-transform: none;
		color: var(--ink-1);
	}
	h2:focus {
		outline: none;
	}
	h2:focus-visible {
		outline: 2px solid var(--focus);
	}
	.close {
		margin-left: auto;
	}
	.body {
		flex: 1;
		min-height: 0;
		overflow: auto;
		padding: var(--s-4);
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.actions {
		display: flex;
		gap: var(--s-2);
		flex-wrap: wrap;
		padding: var(--s-3) var(--s-4);
		border-top: 1px solid var(--line);
	}
	@media (max-width: 760px) {
		.drawer {
			position: fixed;
			inset: 0;
			z-index: 45;
			border-radius: 0;
			border: 0;
			box-shadow: var(--shadow);
		}
	}
</style>
