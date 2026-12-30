<!--
	Command palette (TAURI_UI_DESIGN.md 7.8, 6): Ctrl+K (Cmd+K on macOS), or
	the rail's search button. One input over a listbox in the shared Dialog:
	Usernames (open the record), People (open the person), Actions, Go to, Developer (dev builds only).
	The input keeps focus; arrows, Home/End and Page keys move the active
	option (aria-activedescendant), Enter runs it, Esc closes (Dialog).
	Disabled commands stay listed with their reason.

	What it knows: the cases (`listCases`, read each time it opens) and, over
	a record, that record (`getRecord`) for Copy links and Export. Ranking and
	the command list are pure, in src/lib/palette.ts.

	"Toggle found only" has no shared seam into the record screen: it goes to
	the record's Accounts section and presses F there, exactly the key the row
	shows, so the record's own handler does the work.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { goto } from '$app/navigation';
	import { to, personHref, recordHref, routeUrl } from '#lib/route.ts';
	import { page } from '$app/state';
	import { dataSource, getRecord, listCases, listPeople } from '#lib/api/client.ts';
	import type { CaseSummary, PersonSummary } from '#lib/api/types.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { foundLinks } from '#lib/library.ts';
	import {
		commandItems,
		firstActive,
		moreUsernamesText,
		moveActive,
		personItems,
		rankPalette,
		recordUsernameFromPath,
		usernameItems,
		type MoveKey,
		type PaletteItem,
		type RecordContext
	} from '#lib/palette.ts';
	import { run } from '#lib/run/run.svelte.ts';
	import { GROUPS } from '#lib/settings.ts';
	import Dialog from '../Dialog.svelte';
	import KeyHint from '../ui/KeyHint.svelte';
	import { REASONS, copyText, exportAs } from '../record/actions.ts';
	import { diagnosticsDrawer } from '../scan/drawer.svelte.ts';
	import { openRecordedScan } from '../scan/replay.svelte.ts';
	import { CONNECTIONS_ENABLED } from '../connections/connections.ts';
	import PaletteResults from './PaletteResults.svelte';
	import { overlays } from './overlays.svelte.ts';

	const prefix = uniquePrefix('palette');
	const MOVE_KEYS: ReadonlySet<string> = new Set(['ArrowDown', 'ArrowUp', 'Home', 'End', 'PageDown', 'PageUp']);

	const open = $derived(overlays.open === 'palette');
	const recordName = $derived(recordUsernameFromPath(routeUrl(page.url).pathname));

	let query = $state('');
	let active = $state(-1);
	let cases: CaseSummary[] | null = $state.raw(null);
	let casesError = $state(false);
	let people: PersonSummary[] = $state.raw([]);
	/** null = not on a record; undefined = loading. */
	let record: RecordContext | null | undefined = $state.raw(null);
	let links: string[] = $state.raw([]);

	// Each opening starts clean and reads the cases again (the CLI may have
	// added one), and the record under it, if any.
	$effect(() => {
		if (!open) return;
		query = '';
		cases = null;
		casesError = false;
		let live = true;
		listCases()
			.then((list) => {
				if (live) cases = list;
			})
			.catch(() => {
				if (live) casesError = true;
			});
		// People are extra: when they cannot be read, the palette just lacks them.
		people = [];
		listPeople()
			.then((list) => {
				if (live) people = list;
			})
			.catch(() => {});
		const name = recordName;
		record = name === null ? null : undefined;
		links = [];
		if (name !== null) {
			getRecord(name)
				.then((view) => {
					if (!live) return;
					if (!view.record.known) {
						record = null;
						return;
					}
					links = foundLinks(view.record);
					record = { username: name, links: links.length, countsKnown: view.analysis_counts_known };
				})
				.catch(() => {
					if (live) record = null;
				});
		}
		return () => {
			live = false;
		};
	});

	const items = $derived([
		...usernameItems(cases ?? []),
		...personItems(people),
		...commandItems({
			record,
			dev: import.meta.env.DEV,
			scanRunning: run.running,
			connections: CONNECTIONS_ENABLED,
			settingsGroups: GROUPS,
			reasons: { build: dataSource('build_profile') === 'engine' ? undefined : REASONS.build, export: REASONS.export }
		})
	]);
	const ranked = $derived(rankPalette(items, query));
	const usernamesStatus = $derived(
		casesError ? 'Usernames could not be read.' : cases === null ? 'Reading usernames…' : undefined
	);
	const resultCount = $derived(ranked.flat.length);

	// A new result list starts on its first enabled row.
	$effect(() => {
		active = firstActive(ranked.flat);
	});

	function onInputKeydown(event: KeyboardEvent) {
		if (MOVE_KEYS.has(event.key)) {
			event.preventDefault();
			active = moveActive(active, event.key as MoveKey, ranked.flat.length);
		} else if (event.key === 'Enter') {
			event.preventDefault();
			const item = ranked.flat[active];
			if (item) void choose(item);
		}
	}

	function recordPath(username: string, section?: string): string {
		const base = `/library/${encodeURIComponent(username)}`;
		return section ? `${base}?section=${section}` : base;
	}

	async function choose(item: PaletteItem) {
		if (item.disabled) return;
		const command = item.command;
		overlays.close();
		await tick();
		if (command.kind === 'open-record') {
			await goto(recordHref(command.username));
			return;
		}
		if (command.kind === 'open-person') {
			await goto(personHref(command.name));
			return;
		}
		if (command.kind === 'goto') {
			await goto(to(command.path));
			return;
		}
		const on = record ?? null;
		switch (command.action) {
			case 'new-scan':
				await goto(to('/scan'));
				return;
			case 'how-it-works':
				overlays.show('how');
				return;
			case 'scan-again':
				if (on) await goto(to(`/scan?username=${encodeURIComponent(on.username)}`));
				return;
			case 'export':
				if (on) await exportAs(on.username, 'json');
				return;
			case 'export-txt':
				if (on) await exportAs(on.username, 'txt');
				return;
			case 'delete':
				// The record screen owns the confirm dialog; its Delete key opens it.
				if (on) window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete' }));
				return;
			case 'copy-links':
				await copyText(links.join('\n'), `Copied ${links.length} ${links.length === 1 ? 'link' : 'links'}.`);
				return;
			case 'found-only':
				if (!on) return;
				if (routeUrl(page.url).searchParams.get('section') !== 'accounts') {
					await goto(recordHref(on.username, 'accounts'), { replace: true, reset: false });
					await tick();
				}
				window.dispatchEvent(new KeyboardEvent('keydown', { key: 'f' }));
				return;
			case 'diagnostics':
				diagnosticsDrawer.show();
				if (!routeUrl(page.url).pathname.startsWith('/scan')) await goto(to('/scan'));
				return;
			case 'play-recording':
				openRecordedScan();
				return;
			case 'rebuild':
				// The record screen owns the build and its confirm; its B key starts it.
				if (on) window.dispatchEvent(new KeyboardEvent('keydown', { key: 'b' }));
				return;
		}
	}

</script>

<Dialog open={open} title="Search or run" onClose={() => overlays.close()} initialFocus="input" wide>
	<div class="palette">
		<label class="search">
			<Icon name="search" />
			<span class="visually-hidden">Search usernames, actions and screens</span>
			<input
				type="text"
				role="combobox"
				aria-expanded="true"
				aria-controls={domId(prefix, 0)}
				aria-autocomplete="list"
				aria-activedescendant={active >= 0 ? domId(prefix, 2, active) : undefined}
				placeholder="Type a username, an action, or a screen"
				autocomplete="off"
				spellcheck="false"
				bind:value={query}
				onkeydown={onInputKeydown}
			/>
		</label>
		{#if resultCount === 0 && usernamesStatus === undefined}
			<p class="none">Nothing matches “{query.trim()}”.</p>
		{/if}
		<PaletteResults
			sections={ranked.sections}
			{active}
			{prefix}
			{usernamesStatus}
			usernamesNote={ranked.moreUsernames > 0 ? moreUsernamesText(ranked.moreUsernames, query) : undefined}
			onPick={(item) => void choose(item)}
			onActive={(index) => (active = index)}
		/>
		<p class="visually-hidden" aria-live="polite">{resultCount === 1 ? '1 result' : `${resultCount} results`}</p>
		<p class="foot">
			<span><KeyHint keys={['↑', '↓']} /> move</span>
			<span><KeyHint keys={['Enter']} /> open</span>
			<span><KeyHint keys={['Esc']} /> close</span>
		</p>
	</div>
</Dialog>

<style>
	.palette {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		min-width: 0;
	}
	.search {
		position: relative;
		display: flex;
		align-items: center;
		color: var(--ink-3);
	}
	.search :global(svg) {
		position: absolute;
		left: var(--s-3);
		pointer-events: none;
	}
	.search input {
		width: 100%;
		min-height: 2.5rem;
		padding-left: 2.25rem;
		font-size: var(--t-title);
	}
	.none {
		margin: 0;
		padding: var(--s-2);
		color: var(--ink-2);
		overflow-wrap: anywhere;
	}
	.foot {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-3);
		align-items: center;
		margin: 0;
		padding-top: var(--s-2);
		border-top: 1px solid var(--line);
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
</style>
