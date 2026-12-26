<!--
  The record's case header (record-profile.html): identicon, "Subject ·
  username", the username, a mono KEY value line, the actions, then the KPI
  strip (Accounts found · Unresolved · Facts · Without browser). Disabled
  actions say why in a tooltip or in the menu, never in a paragraph.
  Presentational: callbacks out.
-->
<script lang="ts">
	import Identicon from '../ui/Identicon.svelte';
	import KvLine, { type KvItem } from '../ui/KvLine.svelte';
	import KpiStrip from '../ui/KpiStrip.svelte';
	import KpiCell from '../ui/KpiCell.svelte';
	import DisabledAction from './DisabledAction.svelte';
	import MoreMenu, { type MenuItem } from './MoreMenu.svelte';
	import { EXPORT_FORMATS, REASONS, exportReason } from './actions.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { ExportFormat, LevelFact, SiteExtraction } from '#lib/api/types.ts';
	import {
		factsKpi,
		hitRate,
		kindCounts,
		unresolvedBreakdown,
		withoutBrowserCount,
		type KnownRecord
	} from '#lib/library.ts';

	type Props = {
		record: KnownRecord;
		countsKnown: boolean;
		/** The profile's facts; null without a profile. */
		facts: readonly LevelFact[] | null;
		extractions: readonly SiteExtraction[] | null;
		links: number;
		/** The person this username is linked to, if any. */
		person: string | null;
		onPerson: (name: string) => void;
		/** "Add to a person…": the route opens the dialog. */
		onLink: () => void;
		onUnlink: (name: string) => void;
		onScan: () => void;
		onCopy: () => void;
		onExport: (format: ExportFormat) => void;
		/** Asks first: the route opens the delete dialog. */
		onDelete: () => void;
		onBack: () => void;
	};

	let {
		record,
		countsKnown,
		facts: profileFacts,
		extractions,
		links,
		person,
		onPerson,
		onLink,
		onUnlink,
		onScan,
		onCopy,
		onExport,
		onDelete,
		onBack
	}: Props = $props();

	const counts = $derived(kindCounts(record));
	const unresolved = $derived(record.unresolved.length);
	const noBrowser = $derived(withoutBrowserCount(record));
	const facts = $derived(factsKpi(profileFacts, extractions));
	const kv: KvItem[] = $derived([
		{ key: 'Scanned', time: record.last_scanned_at },
		{ key: 'Sites', value: record.sites_checked }
	]);
	const menu: MenuItem[] = $derived([
		person === null
			? { id: 'person', label: 'Add to a person…', icon: 'users', note: 'Group usernames that one person uses.', onSelect: onLink }
			: { id: 'person', label: `Take out of ${person}`, icon: 'users', note: 'Its scans are kept.', onSelect: () => onUnlink(person) },
		{ id: 'anchors', label: 'Anchors…', icon: 'shield', reason: REASONS.anchors },
		{ id: 'delete', label: 'Delete this username…', icon: 'trash', danger: true, onSelect: onDelete }
	]);
	/** One item per format the CLI exports, each with its availability. */
	const exportMenu: MenuItem[] = $derived(
		EXPORT_FORMATS.map(({ format, label, note }) => ({
			id: format,
			label,
			icon: 'download',
			note: format === 'json' ? `${note} Ctrl+E.` : note,
			reason: exportReason(format, countsKnown),
			onSelect: () => onExport(format)
		}))
	);
</script>

<button type="button" class="ghost sm back" onclick={onBack}><Icon name="chevron-left" />Library</button>

<header class="case-h">
	<Identicon username={record.username} size="lg" />
	<div class="who">
		<div class="kind">
			<span class="label">Subject · username</span>
			{#if person !== null}
				<button type="button" class="ghost sm of" onclick={() => onPerson(person)} data-testid="record-person"
					><Icon name="users" /><span class="wrap-anywhere">{person}</span></button
				>
			{/if}
		</div>
		<h1 class="case-title" data-testid="record-username">{record.username}</h1>
		<KvLine items={kv} label="About this record" />
	</div>
	<div class="acts">
		<button type="button" class="primary" onclick={onScan}><Icon name="refresh-cw" />Scan again</button>
		{#if links > 0}
			<button type="button" onclick={onCopy}><Icon name="copy" />Copy {links} {links === 1 ? 'link' : 'links'}</button>
		{:else}
			<DisabledAction label="Copy 0 links" icon="copy" reason="No account was found, so there is no link to copy." />
		{/if}
		<MoreMenu items={exportMenu} label="Export" triggerLabel="Export" triggerIcon="download" />
		<MoreMenu items={menu} />
	</div>
</header>

<KpiStrip label="Results for this username">
	<KpiCell
		label="Accounts found"
		status="found"
		hit={record.accounts_found > 0}
		value={record.accounts_found}
		qualifier="of {record.sites_checked} sites · {hitRate(record.accounts_found, record.sites_checked)} hit rate"
	/>
	<KpiCell label="Unresolved" status="inconclusive" value={unresolved} qualifier={unresolvedBreakdown(counts)} />
	<KpiCell label="Facts" icon="file-text" value={facts.value} qualifier={facts.qualifier} />
	<KpiCell
		label="Without browser"
		icon="wifi-off"
		value={noBrowser}
		qualifier={noBrowser === 0
			? 'every page through the browser'
			: noBrowser === 1
				? 'its page may be incomplete'
				: 'their pages may be incomplete'}
	/>
</KpiStrip>

<style>
	.back {
		align-self: flex-start;
		color: var(--ink-2);
		padding-left: 0;
	}
	.case-h {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		gap: var(--s-4);
		align-items: center;
	}
	.who {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		min-width: 0;
	}
	.kind {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-2);
	}
	.of {
		color: var(--primary);
		white-space: normal;
	}
	.case-title {
		margin: 0;
		font: 500 var(--t-case) / 1 var(--font-mono);
		letter-spacing: -0.01em;
		overflow-wrap: anywhere;
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
		justify-content: flex-end;
		align-items: center;
	}
	@media (max-width: 760px) {
		.case-h {
			grid-template-columns: auto minmax(0, 1fr);
		}
		.acts {
			grid-column: 1 / -1;
			justify-content: flex-start;
		}
	}
</style>
