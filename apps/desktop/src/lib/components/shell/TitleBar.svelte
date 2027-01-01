<!--
	The window's own title bar, in place of the Windows one: the app mark over
	the rail, the search / command button in the middle, then minimize, maximize
	and close in Windows' order and at Windows' size (46px wide, to the corner).
	Everything that is not a button moves the window (`app-region` in app.css).
	- The buttons stay above a dialog's scrim, and never take the focus from
	  it: the window can always be moved, minimized or closed.
	- They are not in the Tab order, as on any window (Alt+F4, Win+arrows).
	- The engine puts a native window over maximize, for the Windows 11 layout
	  menu. The page never sees the pointer there, so that button is drawn from
	  `maximize_button`; its own click is for when Windows refuses that window.
-->
<script lang="ts">
	import { placeMaximizeButton, windowAction } from '#lib/api/client.ts';
	import type { WindowAction, WindowState } from '#lib/api/types.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { isMac } from '#lib/platform.ts';
	import KeyHint from '../ui/KeyHint.svelte';
	import BrandMark from './BrandMark.svelte';
	import { palette } from './overlays.svelte.ts';

	type Props = {
		/** The rail is icons-only: the mark lines up with its icons. */
		collapsed: boolean;
		/** First run: the screen has its own brand, and nothing to search yet. */
		bare: boolean;
		win: WindowState;
	};

	let { collapsed, bare, win }: Props = $props();

	let maximize: HTMLButtonElement | undefined = $state();

	const act = (action: WindowAction) => () => void windowAction(action).catch(() => undefined);

	const keepFocus = (event: MouseEvent) => event.preventDefault();

	function place() {
		if (!maximize) return;
		const box = maximize.getBoundingClientRect();
		const scale = window.devicePixelRatio;
		void placeMaximizeButton({
			right: (window.innerWidth - box.right) * scale,
			top: box.top * scale,
			width: box.width * scale,
			height: box.height * scale
		}).catch(() => undefined);
	}
	$effect(place);
</script>

<!-- A new screen scale arrives as a resize. -->
<svelte:window onresize={place} />

<header class="titlebar" class:collapsed class:bare class:away={win.own_bar && !win.focused}>
	{#if !bare}
		<div class="brand">
			<BrandMark />
			<span class="name">sift</span>
		</div>
		<button
			type="button"
			class="search"
			aria-keyshortcuts={isMac() ? 'Meta+K' : 'Control+K'}
			onclick={() => palette.show()}
		>
			<Icon name="search" />
			<span>Search or run a command</span>
			<KeyHint keys={['Mod', 'K']} />
		</button>
	{/if}
	{#if win.own_bar}
		<div class="controls" role="group" aria-label="Window">
			<button type="button" tabindex="-1" aria-label="Minimize" onmousedown={keepFocus} onclick={act('minimize')}>
				<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" /></svg>
			</button>
			<button
				type="button"
				tabindex="-1"
				class:over={win.maximize_button === 'over'}
				class:pressed={win.maximize_button === 'pressed'}
				aria-label={win.maximized ? 'Restore' : 'Maximize'}
				bind:this={maximize}
				onmousedown={keepFocus}
				onclick={act('toggle_maximize')}
			>
				<svg viewBox="0 0 10 10" aria-hidden="true">
					<path d={win.maximized ? 'M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2' : 'M.5.5h9v9h-9z'} />
				</svg>
			</button>
			<button type="button" tabindex="-1" class="close" aria-label="Close" onmousedown={keepFocus} onclick={act('close')}>
				<svg viewBox="0 0 10 10" aria-hidden="true"><path class="x" d="M.5.5l9 9M9.5.5l-9 9" /></svg>
			</button>
		</div>
	{/if}
</header>

<style>
	.titlebar {
		flex: none;
		display: grid;
		grid-template-columns: 1fr minmax(0, 26rem) 1fr;
		align-items: center;
		height: var(--titlebar-h);
		background: color-mix(in srgb, var(--surface) 70%, var(--bg));
		border-bottom: 1px solid var(--line);
		user-select: none;
	}
	/* A half-screen window: the search takes what the logo and buttons leave. */
	@media (max-width: 760px) {
		.titlebar {
			grid-template-columns: auto minmax(0, 1fr) auto;
			gap: var(--s-4);
		}
	}
	.bare {
		background: transparent;
		border-bottom-color: transparent;
	}
	.brand {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding-left: var(--s-4);
		font: 600 0.9375rem / 1 var(--font-mono);
		letter-spacing: 0.18em;
		text-transform: uppercase;
	}
	/* The mark sits in the middle of the icons-only rail. */
	.collapsed .brand {
		padding-left: calc((var(--rail-width-collapsed) - 1.25rem) / 2);
	}
	.brand :global(.mark) {
		width: 1.25rem;
		height: 1.25rem;
	}
	.search {
		justify-content: flex-start;
		min-height: 1.625rem;
		padding: 0 var(--s-1) 0 var(--s-2);
		background: var(--bg);
		border-color: var(--line);
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1 var(--font-sans);
	}
	.search span {
		flex: 1;
		text-align: left;
	}
	.controls {
		position: relative;
		z-index: 60;
		grid-column: 3;
		justify-self: end;
		align-self: stretch;
		display: flex;
	}
	.controls button {
		width: 46px;
		min-height: 0;
		padding: 0;
		background: transparent;
		border: 0;
		border-radius: 0;
		color: var(--ink-2);
	}
	.controls button:hover,
	.controls .over {
		background: color-mix(in srgb, var(--fg) 12%, transparent);
		color: var(--ink-1);
	}
	.controls button:active,
	.controls .pressed {
		color: var(--ink-1);
		background: var(--line-strong);
	}
	.controls .close:hover {
		background: var(--danger);
		color: var(--bg);
	}
	.controls .close:active {
		background: color-mix(in srgb, var(--danger) 80%, var(--bg));
	}
	.controls svg {
		width: 10px;
		height: 10px;
		overflow: visible;
		fill: none;
		stroke: currentColor;
		stroke-width: 1;
	}
	.controls .x {
		stroke-width: 1.1;
	}
	/* Another program is in use: the bar steps back, as Windows' own does. */
	.away .brand,
	.away .controls button:not(:hover, .over, .pressed) {
		color: var(--ink-3);
	}
	.away .brand :global(.mark) {
		opacity: 0.55;
	}
</style>
