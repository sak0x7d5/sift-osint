<!--
  Virtual table: real <table> semantics, but only the rows in view (plus a
  small overscan) are in the DOM. Two spacer rows stand in for everything
  above and below; their heights are set through the CSSOM (`cssHeight`),
  never with a style="" attribute, so it works under `style-src 'self'`.

  Keyboard: the table is one Tab stop. Up/Down/PageUp/PageDown/
  Home/End move the selected row (announced via aria-activedescendant);
  Enter activates it. Buttons inside cells are mouse shortcuts (tabindex -1),
  so Tab never walks through hundreds of rows.
-->
<script lang="ts" module>
	import type { ClassName } from '#lib/dom.ts';

	export type Column = {
		key: string;
		label: string;
		/** CSS class on the <col> and cells, for widths and alignment; one of
		 * the fixed names in dom.ts. */
		className?: ClassName;
	};
</script>

<script lang="ts" generics="T">
	import type { Snippet } from 'svelte';
	import { cls, cssHeight, domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		rows: readonly T[];
		columns: readonly Column[];
		rowKey: (row: T) => string;
		cell: Snippet<[T, Column]>;
		label: string;
		/** Shown when there are no rows. */
		empty?: Snippet;
		onActivate?: (row: T) => void;
		onSelect?: (row: T) => void;
		/** Keep the newest row in view while rows arrive (unless focused). */
		follow?: boolean;
		/** Select the first row as soon as there is one (a list with a preview
		 * beside it shows something from the start). */
		selectFirst?: boolean;
		overscan?: number;
	};

	let {
		rows,
		columns,
		rowKey,
		cell,
		label,
		empty,
		onActivate,
		onSelect,
		follow = false,
		selectFirst = false,
		overscan = 8
	}: Props = $props();

	const prefix = uniquePrefix('table');
	const FALLBACK_ROW = 30;
	const FALLBACK_VIEWPORT = 600; // jsdom and the first frame have no layout

	let viewport: HTMLDivElement | undefined = $state();
	let scrollTop = $state(0);
	let viewportHeight = $state(FALLBACK_VIEWPORT);
	let rowHeight = $state(FALLBACK_ROW);
	let selected = $state(-1);
	let focused = $state(false);

	const start = $derived(Math.max(0, Math.floor(scrollTop / rowHeight) - overscan));
	const end = $derived(
		Math.min(rows.length, Math.ceil((scrollTop + viewportHeight) / rowHeight) + overscan)
	);
	const visible = $derived(rows.slice(start, end));
	const topPad = $derived(start * rowHeight);
	const bottomPad = $derived((rows.length - end) * rowHeight);

	function measure() {
		if (!viewport) return;
		if (viewport.clientHeight > 0) viewportHeight = viewport.clientHeight;
		const probe = viewport.querySelector<HTMLTableRowElement>('tbody tr.data');
		if (probe && probe.offsetHeight > 0) rowHeight = probe.offsetHeight;
	}

	$effect(() => {
		if (!viewport) return;
		measure();
		const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
		observer?.observe(viewport);
		return () => observer?.disconnect();
	});

	// Follow the newest row while not being read.
	$effect(() => {
		const count = rows.length;
		if (!follow || focused || !viewport || count === 0) return;
		viewport.scrollTop = viewport.scrollHeight;
	});

	// Report the selected row to the parent (Delete in the Library acts on it).
	$effect(() => {
		const row = selected >= 0 ? rows[selected] : undefined;
		if (row !== undefined) onSelect?.(row);
	});

	$effect(() => {
		if (selectFirst && selected < 0 && rows.length > 0) selected = 0;
	});

	// Keep the selection inside the rows when they shrink (filter changed).
	$effect(() => {
		if (selected >= rows.length) selected = rows.length - 1;
	});

	function onScroll() {
		if (viewport) scrollTop = viewport.scrollTop;
	}

	function scrollToRow(index: number) {
		if (!viewport) return;
		const top = index * rowHeight;
		const headerOffset = rowHeight; // the sticky header covers one row
		if (top < viewport.scrollTop) viewport.scrollTop = top;
		else if (top + rowHeight + headerOffset > viewport.scrollTop + viewportHeight) {
			viewport.scrollTop = top + rowHeight + headerOffset - viewportHeight;
		}
	}

	function move(to: number) {
		if (rows.length === 0) return;
		selected = Math.max(0, Math.min(rows.length - 1, to));
		scrollToRow(selected);
	}

	function onKeydown(event: KeyboardEvent) {
		const page = Math.max(1, Math.floor(viewportHeight / rowHeight) - 1);
		switch (event.key) {
			case 'ArrowDown':
				move(selected + 1);
				break;
			case 'ArrowUp':
				move(selected <= 0 ? 0 : selected - 1);
				break;
			case 'PageDown':
				move(selected + page);
				break;
			case 'PageUp':
				move(selected - page);
				break;
			case 'Home':
				move(0);
				break;
			case 'End':
				move(rows.length - 1);
				break;
			case 'Enter': {
				const row = rows[selected];
				if (row !== undefined && onActivate) onActivate(row);
				break;
			}
			default:
				return;
		}
		event.preventDefault();
	}
</script>

<div class="viewport" bind:this={viewport} onscroll={onScroll}>
	<table
		role="grid"
		tabindex="0"
		aria-label={label}
		aria-rowcount={rows.length + 1}
		aria-activedescendant={selected >= 0 && selected < rows.length ? domId(prefix, selected) : undefined}
		onkeydown={onKeydown}
		onfocus={() => {
			focused = true;
			if (selected < 0 && rows.length > 0) selected = Math.min(start, rows.length - 1);
		}}
		onblur={() => (focused = false)}
	>
		<colgroup>
			{#each columns as column (column.key)}
				<col class={cls(column.className)} />
			{/each}
		</colgroup>
		<thead>
			<tr aria-rowindex={1}>
				{#each columns as column (column.key)}
					<th scope="col" class={cls(column.className)}>{column.label}</th>
				{/each}
			</tr>
		</thead>
		<tbody>
			{#if rows.length === 0}
				<tr class="empty">
					<td colspan={columns.length}>
						{#if empty}{@render empty()}{:else}<span class="muted">Nothing here.</span>{/if}
					</td>
				</tr>
			{:else}
				<!-- One cell each: a colspan would bring back a column that a narrow table hides. -->
				<tr class="spacer" aria-hidden="true" use:cssHeight={topPad}>
					<td></td>
				</tr>
				{#each visible as row, i (rowKey(row))}
					<tr
						class="data"
						class:selected={start + i === selected}
						id={domId(prefix, start + i)}
						aria-rowindex={start + i + 2}
						aria-selected={start + i === selected}
						onclick={() => (selected = start + i)}
						ondblclick={() => onActivate?.(row)}
					>
						{#each columns as column (column.key)}
							<td class={cls(column.className)}>{@render cell(row, column)}</td>
						{/each}
					</tr>
				{/each}
				<tr class="spacer" aria-hidden="true" use:cssHeight={bottomPad}>
					<td></td>
				</tr>
			{/if}
		</tbody>
	</table>
</div>

<style>
	/* Field Desk table (TAURI_UI_DESIGN.md 5.6): sticky mono-caps header,
	 * zebra off, hover --raise-2, selection --tint-accent + a 2px primary inset
	 * on the left. Row height comes from the density token --row-h; the
	 * virtual list measures the real row, so density needs no code here. */
	.viewport {
		overflow: auto;
		height: 100%;
		min-height: 8rem;
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: color-mix(in srgb, var(--surface) 92%, transparent);
	}
	table {
		width: 100%;
		border-collapse: separate;
		border-spacing: 0;
		table-layout: fixed;
		font-size: var(--t-cell);
	}
	thead th {
		position: sticky;
		top: 0;
		z-index: 1;
		height: 2rem;
		background: var(--raise-2);
		color: var(--ink-2);
		font: 500 var(--t-label) / 1 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
		text-align: left;
		padding: 0 var(--s-3);
		border-bottom: 1px solid var(--line);
		white-space: nowrap;
	}
	tr.data td {
		height: var(--row-h);
		padding: 0 var(--s-3);
		border-bottom: 1px solid color-mix(in srgb, var(--line) 60%, transparent);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	tr.data:hover td {
		background: var(--raise-2);
	}
	tr.data.selected td {
		background: var(--tint-accent);
	}
	tr.data.selected td:first-child {
		box-shadow: inset 2px 0 0 var(--primary);
	}
	tr.spacer td {
		padding: 0;
		border: 0;
	}
	tr.empty td {
		padding: var(--s-4);
	}
</style>
