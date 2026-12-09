<!--
	The site matrix (TAURI_UI_DESIGN.md 7.3, 11; scan.html): one cell per
	site, grouped by category, shape-coded by status (found solid, absent a
	quiet dot, inconclusive half, blocked cut square, rejected cross, waiting
	an outline). The panel carrying the screen's one corner-tick motif.

	Keyboard: ONE focusable role=grid (Tab reaches it once); the current cell
	is announced through aria-activedescendant. Arrows move, Home/End go to the
	group's ends (Ctrl for the grid's), PageUp/PageDown jump a group, Enter
	opens the site. A FOCUSED read-out line under the grid says which site is
	current (owner edit; it replaces a per-cell tooltip), and a screen-reader
	summary lists the found sites by category. Site names are data: text only.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import {
		GRID_ON_BY_DEFAULT,
		WAITING_GROUP,
		cellLabel,
		cellName,
		gridLabel,
		gridSummary,
		kindWord,
		nextIndex,
		startIndex,
		type GridCell,
		type GridModel
	} from './grid';

	type Props = {
		model: GridModel;
		onOpen: (cell: GridCell) => void;
		/** Under the header: the finished run's transport summary. */
		summary?: Snippet;
	};

	let { model, onOpen, summary }: Props = $props();

	const prefix = uniquePrefix('grid');

	let gridEl: HTMLDivElement | undefined = $state();
	let picked: number | null = $state(null);
	let hover: number | null = $state(null);
	let focused = $state(false);
	let open = $state(false);

	const cur = $derived(
		picked !== null && picked < model.cells.length ? picked : model.cells.length > 0 ? startIndex(model) : -1
	);
	const shown = $derived(model.cells[hover ?? cur] ?? null);
	const label = $derived(gridLabel(model));
	const srSummary = $derived(gridSummary(model));

	/** Cells per visual line in the first group, from the layout (none in jsdom). */
	function columns(): number {
		const cells = gridEl?.querySelector<HTMLElement>('.cells');
		const first = cells?.querySelector<HTMLElement>('.cell');
		if (!cells || !first || first.offsetWidth === 0) return Number.POSITIVE_INFINITY;
		const pitch = first.offsetWidth + 2; // the 2px gap in the stylesheet
		return Math.max(1, Math.floor((cells.clientWidth + 2) / pitch));
	}

	function move(to: number) {
		picked = to;
		hover = null;
		const el = gridEl?.querySelector<HTMLElement>(`[data-i="${to}"]`);
		if (el && typeof el.scrollIntoView === 'function') el.scrollIntoView({ block: 'nearest' });
	}

	function onKeydown(event: KeyboardEvent) {
		if (event.altKey || event.metaKey) return;
		if (event.key === 'Enter' || event.key === ' ') {
			const cell = model.cells[cur];
			if (cell) {
				event.preventDefault();
				onOpen(cell);
			}
			return;
		}
		const to = nextIndex(model, cur, event.key, columns(), event.ctrlKey);
		if (to === null) return;
		event.preventDefault();
		move(to);
	}

	function indexFrom(event: Event): number | null {
		const target = event.target instanceof Element ? event.target.closest('[data-i]') : null;
		const raw = target?.getAttribute('data-i');
		const n = raw === null || raw === undefined ? NaN : Number(raw);
		return Number.isInteger(n) ? n : null;
	}
</script>

<section class="gridp tick" class:open class:always-toggle={!GRID_ON_BY_DEFAULT} aria-labelledby={domId(prefix, 2)}>
	<div class="panel-h">
		<Icon name="filter" />
		<h2 id={domId(prefix, 2)} class="label">Site matrix</h2>
		<span class="spacer"></span>
		<button
			type="button"
			class="sm gridtoggle"
			aria-expanded={open}
			aria-controls={domId(prefix, 0)}
			onclick={() => (open = !open)}>{open ? 'Hide grid' : 'Show grid'}</button
		>
	</div>
	{#if summary}<div class="summary">{@render summary()}</div>{/if}
	<div class="gridbody" id={domId(prefix, 0)}>
		<div class="legend" aria-hidden="true">
			<span><span class="cell" data-st="found"></span>found</span>
			<span><span class="cell" data-st="absent"></span>absent</span>
			<span><span class="cell" data-st="inconclusive"></span>inconclusive</span>
			<span><span class="cell" data-st="blocked"></span>blocked</span>
			<span><span class="cell" data-st="rejected"></span>rejected</span>
			<span><span class="cell" data-st="waiting"></span>waiting</span>
		</div>
		{#if model.cells.length === 0}
			<p class="empty">The grid fills in as sites answer.</p>
		{:else}
			<div
				class="sitegrid"
				bind:this={gridEl}
				role="grid"
				tabindex="0"
				aria-label={label}
				aria-activedescendant={cur >= 0 ? domId(prefix, 1, cur) : undefined}
				onkeydown={onKeydown}
				onfocus={() => (focused = true)}
				onblur={() => (focused = false)}
				onclick={(event) => {
					const i = indexFrom(event);
					if (i !== null) {
						picked = i;
						gridEl?.focus();
					}
				}}
				onmousemove={(event) => (hover = indexFrom(event))}
				onmouseleave={() => (hover = null)}
			>
				{#each model.groups as group (group.category)}
					<div class="cgrp" role="row">
						<div class="cname" role="rowheader">
							<!-- Spaces as expressions: Svelte drops whitespace at a tag's edges,
							     which rendered "ART 1 ·0 HIT". Sites still to check have no hits
							     to count, and their label stays on one line. -->
							{#if group.category === WAITING_GROUP}
								<span class="label nowrap">{group.category}{' '}{group.cells.length}</span>
							{:else}
								<span class="label wrap-anywhere">{group.category}{' '}{group.cells.length}{' · '}</span><span
									class="label"
									class:hit={group.found > 0}>{group.found} hit</span
								>
							{/if}
						</div>
						<div class="cells" role="none">
							{#each group.cells as cell (cell.i)}
								<span
									class="cell"
									class:cur={cell.i === cur}
									class:focused
									role="gridcell"
									id={domId(prefix, 1, cell.i)}
									data-i={cell.i}
									data-st={cell.kind}
									aria-label={cellLabel(cell)}
								></span>
							{/each}
						</div>
					</div>
				{/each}
			</div>
		{/if}
		{#if shown}
			<p class="gridread" aria-hidden="true">
				<span>{hover !== null ? 'POINTER' : 'FOCUSED'}</span>
				<span class="em wrap-anywhere">{cellName(shown)}</span>
				<span>· {shown.category} ·</span>
				<span class="st" data-st={shown.kind}>
					{#if shown.kind !== 'waiting' && shown.kind !== 'unchecked'}<Icon name={shown.kind} />{/if}{kindWord(shown.kind)}
				</span>
			</p>
		{/if}
		<p class="visually-hidden">{srSummary}</p>
	</div>
</section>

<style>
	.gridp {
		position: relative;
		background: var(--surface);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		min-width: 0;
	}
	.panel-h {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
		color: var(--ink-2);
	}
	.panel-h h2 {
		margin: 0;
	}
	.spacer {
		flex: 1;
	}
	.summary {
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
	}
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-1) var(--s-4);
		font: 400 var(--t-label) / 1.4 var(--font-mono);
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--ink-2);
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
	}
	.legend > span {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
	}
	.empty {
		margin: 0;
		padding: var(--s-4) var(--s-3);
		color: var(--ink-2);
	}
	.sitegrid {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		padding: var(--s-3);
		margin: var(--s-1);
		border-radius: var(--r-1);
		min-width: 0;
		cursor: default;
	}
	.sitegrid:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 0;
	}
	.cgrp {
		display: grid;
		grid-template-columns: 11rem minmax(0, 1fr);
		gap: var(--s-1) var(--s-3);
		align-items: start;
	}
	.cname {
		line-height: 10px;
		min-width: 0;
	}
	.cname .label {
		color: var(--ink-2);
	}
	.cname .nowrap {
		white-space: nowrap;
	}
	.cname .hit {
		color: var(--st-found);
	}
	.cells {
		display: flex;
		flex-wrap: wrap;
		gap: 2px;
		min-width: 0;
	}
	.cell {
		position: relative;
		display: block;
		width: 10px;
		height: 10px;
		flex: none;
		border-radius: 2px;
	}
	.cell[data-st='absent']::before {
		content: '';
		position: absolute;
		left: 50%;
		top: 50%;
		width: 2px;
		height: 2px;
		margin: -1px 0 0 -1px;
		border-radius: 50%;
		background: color-mix(in srgb, var(--st-absent) 70%, transparent);
	}
	.cell[data-st='waiting'],
	.cell[data-st='unchecked'] {
		border: 1px solid color-mix(in srgb, var(--line-strong) 70%, transparent);
	}
	.cell[data-st='unchecked'] {
		border-style: dashed;
	}
	.cell[data-st='found'] {
		background: var(--st-found);
		box-shadow: 0 0 6px color-mix(in srgb, var(--st-found) 65%, transparent);
	}
	.cell[data-st='inconclusive'] {
		border: 1px solid var(--st-inconclusive);
		background: linear-gradient(90deg, var(--st-inconclusive) 50%, transparent 50%);
	}
	.cell[data-st='blocked'] {
		background:
			linear-gradient(to top right, transparent 38%, var(--bg) 38% 58%, transparent 58%),
			var(--st-blocked);
	}
	.cell[data-st='rejected']::before,
	.cell[data-st='rejected']::after {
		content: '';
		position: absolute;
		left: 50%;
		top: 50%;
		width: 8px;
		height: 1.5px;
		background: var(--st-rejected);
		transform: translate(-50%, -50%) rotate(45deg);
	}
	.cell[data-st='rejected']::after {
		transform: translate(-50%, -50%) rotate(-45deg);
	}
	.cell.cur {
		outline: 1px solid var(--ink-2);
		outline-offset: 1px;
	}
	.cell.cur.focused {
		outline: 2px solid var(--focus);
	}
	.gridread {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-2);
		margin: 0;
		padding: var(--s-2) var(--s-3);
		border-top: 1px solid var(--line);
		font: 400 var(--t-meta) / 1.4 var(--font-mono);
		letter-spacing: 0.04em;
		color: var(--ink-2);
		min-width: 0;
	}
	.gridread .em {
		color: var(--ink-1);
		font-weight: 500;
		min-width: 0;
	}
	.st {
		display: inline-flex;
		align-items: center;
		gap: 0.3rem;
	}
	.st :global(.icon) {
		width: 12px;
		height: 12px;
	}
	.st[data-st='found'] {
		color: var(--st-found);
	}
	.st[data-st='inconclusive'] {
		color: var(--st-inconclusive);
	}
	.st[data-st='blocked'] {
		color: var(--st-blocked);
	}
	.st[data-st='rejected'] {
		color: var(--st-rejected);
	}
	.gridtoggle {
		display: none;
	}
	.always-toggle .gridtoggle {
		display: inline-flex;
	}
	.always-toggle:not(.open) .gridbody {
		display: none;
	}
	@media (max-width: 760px) {
		.gridtoggle {
			display: inline-flex;
		}
		.gridp:not(.open) .gridbody {
			display: none;
		}
		.cgrp {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
