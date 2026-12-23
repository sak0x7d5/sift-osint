<!--
	The strip: one square per site, in the order the scan starts on them. It is
	the scan's progress bar and its picture at once: blue glows while a site is
	being checked, then the square takes its answer's shape. Shapes differ as
	well as colours (found solid, not there a dot, unclear half, blocked a cut,
	waiting for another try hollow), and the key under it names each one.

	Pointing at a square names its site and lights its place on the board;
	clicking one that has answered opens the page. To a screen reader the strip
	is one progress bar: every site is a named button in the lists instead.
	Site names are data: text only.
-->
<script lang="ts">
	import type { Check } from '#lib/run/reducer.ts';
	import { cssHeight } from '#lib/dom.ts';
	import { looksLikeUrl } from '#lib/profile.ts';
	import { squareWord, stripSize, type Square } from './live';

	type Props = {
		squares: readonly Square[];
		checks: readonly Check[];
		done: number;
		found: number;
		/** Index into `checks` of the site being pointed at, here or on the board. */
		hot: number | null;
		onHot: (check: number | null) => void;
		onOpen: (url: string, name: string) => void;
	};

	let { squares, checks, done, found, hot, onHot, onOpen }: Props = $props();

	let width = $state(1006);
	let windowHeight = $state(820);
	/** The square under the pointer. */
	let here = $state<number | null>(null);

	const size = $derived(stripSize(squares.length, width, windowHeight));
	// The one that says its name: under the pointer, or whose name on the board is.
	const tip = $derived(here ?? (hot === null ? -1 : squares.findIndex((square) => square.check === hot)));
	const pointed = $derived(squares[tip] ?? null);
	// At either end of the strip the tooltip opens inwards, so a long name is
	// not cut off.
	const across = $derived(Math.floor(tip / size.rows) / size.cols);
	const side = $derived(across < 0.25 ? 'start' : across > 0.75 ? 'end' : 'middle');
	const again = $derived(pointed?.check == null ? null : (checks[pointed.check]?.again ?? null));

	const indexOf = (event: Event): number | null => {
		const cell = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-i]') : null;
		return cell ? Number(cell.dataset.i) : null;
	};

	function point(event: PointerEvent) {
		const i = indexOf(event);
		if (i === null) return leave();
		here = i;
		onHot(squares[i]?.check ?? null);
	}
	function leave() {
		here = null;
		onHot(null);
	}
	function open(event: MouseEvent) {
		const square = squares[indexOf(event) ?? -1];
		if (square?.name && square.url && looksLikeUrl(square.url)) onOpen(square.url, square.name);
	}
</script>

<svelte:window bind:innerHeight={windowHeight} />

<div
	class="strip"
	bind:clientWidth={width}
	role="progressbar"
	aria-label="Sites checked"
	aria-valuemin="0"
	aria-valuemax={squares.length}
	aria-valuenow={done}
	aria-valuetext="{done} of {squares.length} sites checked, {found} found"
	onpointermove={point}
	onpointerleave={leave}
>
	<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
	<div class="cells" data-rows={size.rows} use:cssHeight={size.rows * size.pitch} onclick={open}>
		{#each squares as square, i (i)}
			<span
				class="sq cell"
				data-k={square.kind}
				data-i={i}
				class:link={square.url !== null}
				class:hot={square.check !== null && square.check === hot}
				>{#if tip === i && pointed}<span class="tipx" data-side={side}
						><b>{pointed.name ?? 'A site'}</b> {squareWord(pointed.kind, again)}</span
					>{/if}</span
			>
		{/each}
	</div>
</div>

<style>
	.strip {
		position: relative;
	}
	.cells {
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: 1fr;
		gap: 3px;
	}
	/* The number of rows comes from the width and the number of sites
	   (stripSize). A rule each: the safety lint allows no style writes but a
	   height, so the number cannot be set from script. */
	.cells[data-rows='4'] {
		grid-template-rows: repeat(4, 1fr);
	}
	.cells[data-rows='5'] {
		grid-template-rows: repeat(5, 1fr);
	}
	.cells[data-rows='6'] {
		grid-template-rows: repeat(6, 1fr);
	}
	.cells[data-rows='7'] {
		grid-template-rows: repeat(7, 1fr);
	}
	.cells[data-rows='8'] {
		grid-template-rows: repeat(8, 1fr);
	}
	.cells[data-rows='9'] {
		grid-template-rows: repeat(9, 1fr);
	}
	.cells[data-rows='10'] {
		grid-template-rows: repeat(10, 1fr);
	}
	.cells[data-rows='11'] {
		grid-template-rows: repeat(11, 1fr);
	}
	.cells[data-rows='12'] {
		grid-template-rows: repeat(12, 1fr);
	}
	.cells[data-rows='13'] {
		grid-template-rows: repeat(13, 1fr);
	}
	.cells[data-rows='14'] {
		grid-template-rows: repeat(14, 1fr);
	}
	.cells[data-rows='15'] {
		grid-template-rows: repeat(15, 1fr);
	}
	.cells[data-rows='16'] {
		grid-template-rows: repeat(16, 1fr);
	}
	.cells[data-rows='17'] {
		grid-template-rows: repeat(17, 1fr);
	}
	.cells[data-rows='18'] {
		grid-template-rows: repeat(18, 1fr);
	}
	.cells[data-rows='19'] {
		grid-template-rows: repeat(19, 1fr);
	}
	.cells[data-rows='20'] {
		grid-template-rows: repeat(20, 1fr);
	}
	.cells[data-rows='21'] {
		grid-template-rows: repeat(21, 1fr);
	}
	.cells[data-rows='22'] {
		grid-template-rows: repeat(22, 1fr);
	}
	.cells[data-rows='23'] {
		grid-template-rows: repeat(23, 1fr);
	}
	.cells[data-rows='24'] {
		grid-template-rows: repeat(24, 1fr);
	}
	/* The shapes are .sq in app.css: the key, the board and the lists use them too. */
	.cell {
		width: auto;
		height: auto;
		cursor: default;
	}
	.cell.link {
		cursor: pointer;
	}
	.cell[data-k='found'] {
		animation: hit 700ms var(--ease);
	}
	@keyframes hit {
		from {
			transform: scale(2.6);
			box-shadow: 0 0 26px 6px var(--st-found);
			filter: brightness(1.8);
		}
	}
	.cell.hot {
		outline: 2px solid var(--ink-1);
		outline-offset: 1px;
		z-index: 2;
	}
	.tipx {
		position: absolute;
		z-index: 5;
		bottom: calc(100% + 8px);
		max-width: 22rem;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		pointer-events: none;
		padding: 5px 9px;
		border: 1px solid var(--line-strong);
		border-radius: var(--r-2);
		background: var(--panel);
		color: var(--ink-2);
		font: 400 var(--t-dense) / 1.3 var(--font-sans);
		box-shadow: var(--shadow);
	}
	.tipx[data-side='start'] {
		left: 0;
	}
	.tipx[data-side='middle'] {
		left: 50%;
		transform: translateX(-50%);
	}
	.tipx[data-side='end'] {
		right: 0;
	}
	.tipx b {
		color: var(--ink-1);
		font-weight: 500;
	}
</style>
