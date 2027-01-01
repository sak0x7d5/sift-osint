<!--
	The calibration site table (TAURI_UI_DESIGN.md 7.7, 11.2-4) on the virtual
	Table: tick, site, tier, why unverified, calibrated. Staleness is on the
	date itself: quiet ink when fresh, the caution colour and a clock when
	stale (", stale" for screen readers), so it never depends on hover.

	Table cells clip, so the rule and the age scale are not a tooltip in the
	cell: the focused row is read out in a line under the table (the date's
	full form, its age, fresh / stale against the 14-day limit, the reason in
	plain words and the engine's detail). Enter or Space ticks the focused
	row; the checkboxes are mouse shortcuts (one Tab stop for the table).
	Site names and details are stored text: plain interpolation only.
-->
<script lang="ts">
	import Table, { type Column } from '#lib/components/Table.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { CalibrationRow } from '#lib/api/types.ts';
	import { dateTimeLabel, plainDate, plural } from '#lib/format.ts';
	import { CALIBRATION_TTL_DAYS, ageDays, reasonInfo, staleness } from '#lib/settings.ts';

	type Props = {
		rows: readonly CalibrationRow[];
		ticked: ReadonlySet<string>;
		onToggle: (site: string) => void;
		now?: Date;
		label?: string;
	};

	let { rows, ticked, onToggle, now = new Date(), label = 'Sites and their calibration' }: Props = $props();

	const columns: Column[] = [
		{ key: 'tick', label: 'Tick', className: 'c-mark' },
		{ key: 'site', label: 'Site', className: 'c-site' },
		{ key: 'tier', label: 'Tier', className: 'c-status' },
		{ key: 'why', label: 'Why unverified', className: 'c-detail' },
		{ key: 'when', label: 'Calibrated', className: 'c-time' }
	];

	let current = $state<CalibrationRow | null>(null);
	$effect(() => {
		if (current && !rows.some((r) => r.site_name === current?.site_name)) current = null;
	});

	function onKeydown(event: KeyboardEvent) {
		if (event.key !== ' ' || !(event.target instanceof HTMLElement) || event.target.getAttribute('role') !== 'grid') return;
		event.preventDefault();
		if (current) onToggle(current.site_name);
	}

	const info = $derived(current ? staleness(current, now) : null);
	const age = $derived(current ? ageDays(current.calibrated_at, now) : null);
	// The age scale: 0 .. max(28 days, the age), the 14-day limit marked.
	const span = $derived(Math.max(CALIBRATION_TTL_DAYS * 2, age ?? 0));
	const fill = $derived(age === null ? 0 : Math.round((age / span) * 100));
	const limit = $derived(Math.round((CALIBRATION_TTL_DAYS / span) * 100));
	/** Ages against a limit in days are said in days, never months (11.2-4). */
	function daysAgo(iso: string | null): string {
		const days = ageDays(iso, now);
		if (days === null) return 'unknown';
		return days === 0 ? 'today' : `${plural(days, 'day')} ago`;
	}
	const why = $derived(current ? reasonInfo(current.reason) : null);
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="cal" onkeydown={onKeydown}>
	<Table {rows} {columns} rowKey={(row) => row.site_name} {label} onActivate={(row) => onToggle(row.site_name)} onSelect={(row) => (current = row)}>
		{#snippet cell(row, column)}
			{#if column.key === 'tick'}
				<input
					type="checkbox"
					tabindex="-1"
					checked={ticked.has(row.site_name)}
					aria-label={`Select ${row.site_name}`}
					onchange={() => onToggle(row.site_name)}
				/>
			{:else if column.key === 'site'}
				<span class="site">{row.site_name}</span>
			{:else if column.key === 'tier'}
				<span class="tag" class:ok={row.tier === 'http'} class:tier-browser={row.tier === 'browser'} class:caution={row.tier === 'unverified'}
					>{row.tier}</span
				>
			{:else if column.key === 'why'}
				{@const r = row.tier === 'unverified' ? reasonInfo(row.reason) : null}
				{#if r}<span>{r.label}</span>{:else}<span class="none">—</span>{/if}
			{:else if column.key === 'when'}
				{#if row.calibrated_at === null}
					<span class="none">not calibrated</span>
				{:else}
					<span class="when" class:stale={row.stale}
						>{#if row.stale}<Icon name="clock" />{/if}<span>{plainDate(row.calibrated_at, now)}</span><span class="ago"
							>· {daysAgo(row.calibrated_at)}</span
						>{#if row.stale}<span class="visually-hidden">, stale</span>{/if}</span
					>
				{/if}
			{/if}
		{/snippet}
	</Table>
</div>

<div class="readout" aria-live="off">
	{#if current && info}
		<div class="head">
			<strong class="wrap-anywhere">{current.site_name}</strong>
			<span class="state" class:stale={info.stale}>{info.head}</span>
		</div>
		<div class="line">
			<span>Calibrated {dateTimeLabel(current.calibrated_at)}</span>
			{#if age !== null}<span>· Age {plural(age, 'day')}</span>{/if}
			{#if age !== null}
				<svg class="scale" viewBox="0 0 100 6" preserveAspectRatio="none" aria-hidden="true"
					><rect class="track" x="0" y="2" width="100" height="2" /><rect
						class:fill-ok={!info.stale}
						class:fill-over={info.stale}
						x="0"
						y="1"
						width={fill}
						height="4"
					/><rect class="limit" x={limit} y="0" width="0.8" height="6" /></svg
				>
				<span class="legend">0 · limit {CALIBRATION_TTL_DAYS}d · {age}d</span>
			{/if}
		</div>
		<p class="hint">{info.hint}</p>
		{#if why}<p class="hint"><span class="mono">{why.label}</span>{why.text ? `: ${why.text}` : ''}</p>{/if}
		{#if current.detail}<p class="hint wrap-anywhere">Engine note: {current.detail}</p>{/if}
	{:else}
		<p class="hint">Move to a row to see when it was calibrated and why. Enter or Space ticks it.</p>
	{/if}
</div>

<style>
	.cal {
		height: 26rem;
		min-height: 12rem;
		container-type: inline-size;
	}
	.cal :global(.c-mark) {
		width: 3rem;
	}
	.cal :global(.c-status) {
		width: 8.5rem;
	}
	.cal :global(.c-time) {
		width: 13rem;
	}
	.cal :global(.c-detail) {
		width: 30%;
	}
	/* Too narrow for all of it: the reason and the age are below the table, for
	 * the row in focus. */
	@container (max-width: 44rem) {
		.cal :global(.c-detail),
		.ago {
			display: none;
		}
		.cal :global(.c-time) {
			width: 9rem;
		}
	}
	input[type='checkbox'] {
		accent-color: var(--primary);
		width: 1rem;
		height: 1rem;
		margin: 0;
		vertical-align: middle;
	}
	.site {
		font-weight: 500;
	}
	.tag.tier-browser {
		color: var(--primary);
		border-color: color-mix(in srgb, var(--primary) 55%, var(--bg));
	}
	.none {
		color: var(--ink-2);
	}
	.when {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
		font: 400 var(--t-meta) / 1 var(--font-mono);
		color: var(--ink-2);
	}
	.when .ago {
		color: var(--ink-2);
	}
	.when.stale,
	.when.stale .ago {
		color: var(--caution);
	}
	.readout {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		padding: var(--s-3) var(--s-4);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		background: var(--raise-1);
		font: 400 var(--t-meta) / 1.45 var(--font-mono);
		color: var(--ink-2);
	}
	.head {
		display: flex;
		gap: var(--s-3);
		align-items: baseline;
		flex-wrap: wrap;
	}
	.head strong {
		color: var(--ink-1);
		font: 600 var(--t-body) / 1.3 var(--font-sans);
	}
	.state {
		color: var(--st-found);
	}
	.state.stale {
		color: var(--caution);
	}
	.line {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex-wrap: wrap;
	}
	.scale {
		width: 8rem;
		height: 6px;
	}
	.scale .track {
		fill: var(--raise-2);
	}
	.scale .fill-ok {
		fill: var(--st-found);
	}
	.scale .fill-over {
		fill: var(--caution);
	}
	.scale .limit {
		fill: var(--ink-1);
	}
	.legend {
		color: var(--ink-2);
	}
	.hint {
		margin: 0;
	}
</style>
