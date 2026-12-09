<!--
  Modal dialog: traps Tab inside, closes on Esc, restores focus to whatever
  had it before opening. `initialFocus` is a CSS selector inside the dialog
  for the element to focus first (destructive dialogs pass the safe button).
  Uses a plain element rather than <dialog>.showModal() so behaviour does not
  depend on the WebView2 version installed on the user's machine (an older
  runtime must behave the same).
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		open: boolean;
		title: string;
		onClose: () => void;
		initialFocus?: string;
		children: Snippet;
		actions?: Snippet;
		/** 40rem instead of 30rem (the key help sheet, long lists). */
		wide?: boolean;
	};

	let { open, title, onClose, initialFocus, children, actions, wide = false }: Props = $props();

	const prefix = uniquePrefix('dialog');
	let panel: HTMLDivElement | undefined = $state();

	const FOCUSABLE =
		'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

	$effect(() => {
		if (!open || !panel) return;
		const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		const first =
			(initialFocus ? panel.querySelector<HTMLElement>(initialFocus) : null) ??
			panel.querySelector<HTMLElement>(FOCUSABLE) ??
			panel;
		first.focus();
		return () => {
			// Restore focus where it was, if that element is still in the page.
			if (previous && previous.isConnected) previous.focus();
		};
	});

	function onKeydown(event: KeyboardEvent) {
		if (!panel) return;
		if (event.key === 'Escape') {
			event.preventDefault();
			event.stopPropagation();
			onClose();
			return;
		}
		if (event.key !== 'Tab') return;
		const items = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE));
		if (items.length === 0) {
			event.preventDefault();
			return;
		}
		const firstItem = items[0];
		const lastItem = items[items.length - 1];
		if (event.shiftKey && document.activeElement === firstItem) {
			event.preventDefault();
			lastItem?.focus();
		} else if (!event.shiftKey && document.activeElement === lastItem) {
			event.preventDefault();
			firstItem?.focus();
		}
	}
</script>

{#if open}
	<div class="backdrop">
		<div
			class="panel"
			class:wide
			bind:this={panel}
			role="dialog"
			aria-modal="true"
			aria-labelledby={domId(prefix, 0)}
			tabindex="-1"
			onkeydown={onKeydown}
		>
			<h3 id={domId(prefix, 0)}>{title}</h3>
			<div class="body">{@render children()}</div>
			{#if actions}
				<div class="actions">{@render actions()}</div>
			{/if}
		</div>
	</div>
{/if}

<style>
	/* Elevation 3: the only surfaces with a shadow are dialogs, the palette and
	 * toasts (TAURI_UI_DESIGN.md 11.3). */
	.backdrop {
		position: fixed;
		inset: 0;
		z-index: 50;
		display: grid;
		place-items: center;
		padding: var(--s-4);
		background: var(--scrim);
	}
	.panel {
		width: min(30rem, 100%);
		max-width: min(40rem, 100%);
		max-height: 85vh;
		overflow: auto;
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-3);
		box-shadow: var(--shadow);
		padding: var(--s-5);
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.panel.wide {
		width: min(40rem, 100%);
	}
	.panel:focus {
		outline: none;
	}
	h3 {
		font: 600 var(--t-title) / 1.3 var(--font-sans);
	}
	.actions {
		display: flex;
		gap: var(--s-2);
		justify-content: flex-end;
		flex-wrap: wrap;
	}
</style>
