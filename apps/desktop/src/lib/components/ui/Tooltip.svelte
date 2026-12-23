<!--
	App tooltip (TAURI_UI_DESIGN.md 5.6). Native `title=` is never used for
	information. Opens on hover AND keyboard focus, positioned by CSS relative to
	its anchor (no script-set position, CSP-safe); Esc hides it while it is open.

	Two ways to use it:
	  - Around a control (button, link): the control must point at the tip, so
	    the anchor snippet receives the tip's id prefix and the control sets
	    `aria-describedby={domId(tip, 0)}` (the safety lint only accepts domId).
	  - Around something that is not focusable (a time, an icon): pass
	    `focusable` and the anchor itself takes the focus and the describedby.

	`side` picks the direction; `left` takes `vertical` ("down" / "up") for rows
	in a scroll box, picked by the caller from the row's index. No ancestor may
	clip it (`overflow: hidden`), so wrap only what has room.

	A closed tip is `display: none`, not merely invisible: an absolutely placed
	box still counts toward its scroll container's overflow, so a hidden 17rem
	tip near a header's right edge used to widen the whole page sideways. The
	fade-in uses `@starting-style`; closing is instant.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		/** Plain text content. */
		text?: string;
		/** Structured content instead of `text`. */
		tip?: Snippet;
		side?: 'top' | 'bottom' | 'left' | 'right';
		vertical?: 'down' | 'up';
		focusable?: boolean;
		children: Snippet<[string]>;
	};

	let { text, tip, side = 'top', vertical, focusable = false, children }: Props = $props();

	const prefix = uniquePrefix('tip');
	let anchor: HTMLSpanElement | undefined = $state();
	let dismissed = $state(false);

	// Leaving the anchor (pointer or focus) re-arms a tip hidden with Esc.
	$effect(() => {
		if (!anchor) return;
		const node = anchor;
		// Later, not at once: taking a focused anchor out of the page fires its
		// focusout in the middle of an update, where state may not be written.
		const rearm = () => queueMicrotask(() => (dismissed = false));
		node.addEventListener('mouseleave', rearm);
		node.addEventListener('focusout', rearm);
		return () => {
			node.removeEventListener('mouseleave', rearm);
			node.removeEventListener('focusout', rearm);
		};
	});

	function onWindowKeydown(event: KeyboardEvent) {
		if (event.key !== 'Escape' || dismissed || !anchor) return;
		if (anchor.matches(':hover') || anchor.matches(':focus-within')) dismissed = true;
	}
</script>

<svelte:window onkeydown={onWindowKeydown} />

<!-- The WAI-ARIA tooltip pattern: a non-interactive anchor (a time, an icon)
	must take keyboard focus so its tip can be read; only with `focusable`. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<span
	class="tt-anchor"
	class:focusable
	bind:this={anchor}
	tabindex={focusable ? 0 : undefined}
	aria-describedby={focusable ? domId(prefix, 0) : undefined}
>
	{@render children(prefix)}
	<span
		class="tt"
		role="tooltip"
		id={domId(prefix, 0)}
		class:dismissed
		class:bottom={side === 'bottom'}
		class:left={side === 'left'}
		class:right={side === 'right'}
		class:down={side === 'left' && vertical === 'down'}
		class:up={side === 'left' && vertical === 'up'}
	>
		{#if tip}{@render tip()}{:else}{text}{/if}
	</span>
</span>

<style>
	.tt-anchor {
		position: relative;
		display: inline-flex;
		align-items: center;
		min-width: 0;
	}
	.tt-anchor.focusable {
		border-radius: var(--r-1);
		cursor: help;
	}
	.tt {
		position: absolute;
		z-index: 40;
		bottom: calc(100% + 8px);
		left: 50%;
		width: max-content;
		max-width: 17rem;
		flex-direction: column;
		gap: var(--s-1);
		padding: var(--s-2) var(--s-3);
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		box-shadow: var(--shadow);
		color: var(--ink-1);
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		letter-spacing: 0;
		text-transform: none;
		white-space: normal;
		text-align: left;
		overflow-wrap: anywhere;
		pointer-events: none;
		display: none;
		opacity: 1;
		transform: translate(-50%, 0);
		transition:
			opacity var(--m-fast) var(--ease),
			transform var(--m-fast) var(--ease);
	}
	.tt.bottom {
		bottom: auto;
		top: calc(100% + 8px);
	}
	.tt.right {
		bottom: auto;
		left: calc(100% + 10px);
		top: 50%;
		transform: translate(0, -50%);
	}
	.tt.left {
		bottom: auto;
		left: auto;
		right: calc(100% + 10px);
		top: 50%;
		transform: translate(0, -50%);
	}
	/* Rows in the upper half of a scroll box open downward, lower half upward. */
	.tt.left.down {
		top: -6px;
		transform: none;
	}
	.tt.left.up {
		top: auto;
		bottom: -6px;
		transform: none;
	}
	.tt-anchor:hover > .tt:not(.dismissed),
	.tt-anchor:focus-within > .tt:not(.dismissed) {
		display: flex;
	}
	/* The fade-in: where the open tip starts from on the frame it appears. */
	@starting-style {
		.tt-anchor:hover > .tt:not(.dismissed),
		.tt-anchor:focus-within > .tt:not(.dismissed) {
			opacity: 0;
			transform: translate(-50%, 4px);
		}
		.tt-anchor:hover > .tt.bottom:not(.dismissed),
		.tt-anchor:focus-within > .tt.bottom:not(.dismissed) {
			transform: translate(-50%, -4px);
		}
		.tt-anchor:hover > .tt.right:not(.dismissed),
		.tt-anchor:focus-within > .tt.right:not(.dismissed) {
			transform: translate(-4px, -50%);
		}
		.tt-anchor:hover > .tt.left:not(.dismissed),
		.tt-anchor:focus-within > .tt.left:not(.dismissed) {
			transform: translate(4px, -50%);
		}
		.tt-anchor:hover > .tt.left.down:not(.dismissed),
		.tt-anchor:focus-within > .tt.left.down:not(.dismissed),
		.tt-anchor:hover > .tt.left.up:not(.dismissed),
		.tt-anchor:focus-within > .tt.left.up:not(.dismissed) {
			transform: translate(4px, 0);
		}
	}
</style>
