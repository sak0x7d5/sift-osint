// The site matrix (TAURI_UI_DESIGN.md 7.3, 11.2): one cell per site, grouped
// by category, filling in as results arrive. Pure: the cells, the summary
// sentences, and the keyboard rule of the one focusable grid.
//
// Which sites get a cell: the bundled site list (`list_sites`) when the run
// covers it, which a real full scan does (its total is the list, less NSFW
// sites when NSFW is off). A run that covers fewer sites (a recorded preview,
// a narrowed run) gets one cell per site it reports instead: the sites that
// answered, by name, plus one unnamed waiting cell per site still to come.
// Categories come from the site list whenever a name is in it. Without the
// site list at all, the grid builds from results (doc 7.3's fallback).

import type { SiteInfo } from '../../api/types';
import { STATUS_META, type StatusKind } from '../../api/status';
import type { Finding } from '../../run/reducer';

export type CellKind = StatusKind | 'waiting' | 'unchecked';

export type GridCell = {
	/** Index in the flat order (row by row). */
	i: number;
	name: string | null;
	category: string;
	kind: CellKind;
	/** The profile URL for a result, else the site's own address. */
	url: string | null;
};

export type GridGroup = { category: string; cells: GridCell[]; found: number };

export type GridModel = {
	groups: GridGroup[];
	cells: GridCell[];
	usesSiteList: boolean;
	counts: Record<CellKind, number>;
};

/** Owner choice 9.5: the live grid is on by default (it hides behind
 * "Show grid" under 760px either way). Set false to hide it behind the
 * button at every width. */
export const GRID_ON_BY_DEFAULT = true;

/** Category for a site not in the site list, and for sites still to come. */
export const OTHER = 'other';
export const WAITING_GROUP = 'still to check';

export function kindWord(kind: CellKind): string {
	if (kind === 'waiting') return 'waiting';
	if (kind === 'unchecked') return 'not checked';
	return STATUS_META[kind].word;
}

type Options = { total: number; nsfw: boolean; finished: boolean };

export function buildGrid(sites: readonly SiteInfo[] | null, findings: readonly Finding[], opts: Options): GridModel {
	// The latest answer per site (restored rows come first, live rows replace them).
	const latest = new Map<string, Finding>();
	for (const f of findings) latest.set(f.site_name, f);

	const inScope = sites ? sites.filter((s) => opts.nsfw || !s.nsfw) : null;
	const usesSiteList = inScope !== null && inScope.length > 0 && opts.total >= inScope.length;
	const categoryOf = new Map<string, SiteInfo>();
	for (const s of sites ?? []) categoryOf.set(s.name, s);
	const pending: CellKind = opts.finished ? 'unchecked' : 'waiting';

	const order: string[] = [];
	const byCategory = new Map<string, Omit<GridCell, 'i'>[]>();
	const add = (cell: Omit<GridCell, 'i'>) => {
		let list = byCategory.get(cell.category);
		if (!list) {
			list = [];
			byCategory.set(cell.category, list);
			order.push(cell.category);
		}
		list.push(cell);
	};

	if (usesSiteList && inScope) {
		const listed = new Set<string>();
		for (const site of inScope) {
			listed.add(site.name);
			const f = latest.get(site.name);
			add({
				name: site.name,
				category: site.category ?? OTHER,
				kind: f ? f.kind : pending,
				url: f?.url ?? site.url_main
			});
		}
		for (const f of latest.values()) {
			if (listed.has(f.site_name)) continue;
			add({ name: f.site_name, category: OTHER, kind: f.kind, url: f.url });
		}
	} else {
		const known: Omit<GridCell, 'i'>[] = [];
		for (const f of latest.values()) {
			const info = categoryOf.get(f.site_name);
			known.push({ name: f.site_name, category: info?.category ?? OTHER, kind: f.kind, url: f.url ?? info?.url_main ?? null });
		}
		// Grouped by category in the site list's order (alphabetical), names within.
		known.sort((a, b) => a.category.localeCompare(b.category) || (a.name ?? '').localeCompare(b.name ?? ''));
		for (const cell of known) add(cell);
		const missing = Math.max(0, opts.total - latest.size);
		for (let n = 0; n < missing; n++) add({ name: null, category: WAITING_GROUP, kind: pending, url: null });
	}

	// The "other" bucket always sits after the named categories, waiting last.
	const rank = (c: string) => (c === WAITING_GROUP ? 2 : c === OTHER ? 1 : 0);
	const sorted = usesSiteList ? [...order].sort((a, b) => rank(a) - rank(b)) : order;

	let counts: Record<CellKind, number> = { found: 0, absent: 0, inconclusive: 0, blocked: 0, rejected: 0, waiting: 0, unchecked: 0 };
	const groups: GridGroup[] = [];
	const cells: GridCell[] = [];
	for (const category of sorted) {
		const list = byCategory.get(category) ?? [];
		const groupCells: GridCell[] = [];
		let found = 0;
		for (const cell of list) {
			const indexed = { ...cell, i: cells.length };
			cells.push(indexed);
			groupCells.push(indexed);
			if (cell.kind === 'found') found += 1;
		}
		groups.push({ category, cells: groupCells, found });
	}
	// A fresh object per step, not `counts[kind] += 1`: the safety lint refuses computed-key writes.
	for (const cell of cells) counts = { ...counts, [cell.kind]: counts[cell.kind] + 1 };
	return { groups, cells, usesSiteList, counts };
}

/** The grid's accessible name: size, progress, counts, and how to use it. */
export function gridLabel(model: GridModel): string {
	const c = model.counts;
	const total = model.cells.length;
	const checked = total - c.waiting - c.unchecked;
	const parts = [`${c.found} found`, `${c.absent} absent`, `${c.inconclusive} inconclusive`, `${c.blocked} blocked`, `${c.rejected} rejected`];
	const head = checked === total ? 'All checked' : `${checked} checked`;
	const tail = c.waiting > 0 ? ` ${c.waiting} waiting.` : c.unchecked > 0 ? ` ${c.unchecked} not checked.` : '';
	return `Site grid, ${total} sites. ${head}: ${parts.join(', ')}.${tail} Arrow keys move between sites, Enter opens the site.`;
}

/** A plain-text summary for screen readers: each category's found sites. */
export function gridSummary(model: GridModel): string {
	const lines = model.groups
		.filter((g) => g.found > 0)
		.map((g) => {
			const names = g.cells.filter((c) => c.kind === 'found').map((c) => c.name ?? 'a site');
			return `${g.category}: ${names.join(', ')}`;
		});
	return lines.length === 0 ? 'No site has an account so far.' : `Found by category. ${lines.join('. ')}.`;
}

/** What one cell is called: the site's name, or "a site still to check". */
export function cellName(cell: GridCell): string {
	return cell.name ?? (cell.kind === 'unchecked' ? 'a site not checked' : 'a site still to check');
}

export function cellLabel(cell: GridCell): string {
	return `${cellName(cell)}, ${kindWord(cell.kind)}`;
}

/** The first found cell, else the first cell: where focus starts. */
export function startIndex(model: GridModel): number {
	const hit = model.cells.find((c) => c.kind === 'found');
	return hit ? hit.i : 0;
}

/**
 * The roving-focus rule. Left/Right step through every cell in reading order;
 * Up/Down move one visual line within a group (`columns` cells per line,
 * measured from the layout), crossing into the neighbouring group at the same
 * column; Home/End go to the first/last cell of the group, Ctrl+Home/End to
 * the first/last cell of the grid; PageUp/PageDown jump a whole group.
 * Returns the new index, or null for a key the grid does not handle.
 */
export function nextIndex(
	model: GridModel,
	current: number,
	key: string,
	columns: number,
	ctrl = false
): number | null {
	const total = model.cells.length;
	if (total === 0) return null;
	const cur = Math.min(Math.max(0, current), total - 1);
	const cols = Number.isFinite(columns) && columns >= 1 ? Math.floor(columns) : Number.POSITIVE_INFINITY;
	const gi = model.groups.findIndex((g) => g.cells.some((c) => c.i === cur));
	const group = model.groups[gi];
	if (!group) return null;
	const first = group.cells[0]?.i ?? 0;
	const pos = cur - first;
	const len = group.cells.length;

	const atColumn = (g: (typeof model.groups)[number], line: 'first' | 'last') => {
		const col = cols === Number.POSITIVE_INFINITY ? 0 : pos % cols;
		const gFirst = g.cells[0]?.i ?? 0;
		const gLen = g.cells.length;
		if (cols === Number.POSITIVE_INFINITY) return gFirst + Math.min(pos, gLen - 1);
		const lineStart = line === 'first' ? 0 : Math.floor((gLen - 1) / cols) * cols;
		return gFirst + Math.min(lineStart + col, gLen - 1);
	};

	switch (key) {
		case 'ArrowRight':
			return Math.min(total - 1, cur + 1);
		case 'ArrowLeft':
			return Math.max(0, cur - 1);
		case 'ArrowDown': {
			if (cols !== Number.POSITIVE_INFINITY && pos + cols < len) return cur + cols;
			if (cols !== Number.POSITIVE_INFINITY && Math.floor(pos / cols) < Math.floor((len - 1) / cols)) return first + len - 1;
			const below = model.groups[gi + 1];
			return below && below.cells.length > 0 ? atColumn(below, 'first') : cur;
		}
		case 'ArrowUp': {
			if (cols !== Number.POSITIVE_INFINITY && pos - cols >= 0) return cur - cols;
			const above = model.groups[gi - 1];
			return above && above.cells.length > 0 ? atColumn(above, 'last') : cur;
		}
		case 'Home':
			return ctrl ? 0 : first;
		case 'End':
			return ctrl ? total - 1 : first + len - 1;
		case 'PageDown': {
			const below = model.groups[gi + 1];
			return below?.cells[0]?.i ?? first + len - 1;
		}
		case 'PageUp': {
			const above = model.groups[gi - 1];
			return above?.cells[0]?.i ?? first;
		}
		default:
			return null;
	}
}
