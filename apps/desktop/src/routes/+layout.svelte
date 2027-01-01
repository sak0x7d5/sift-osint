<script lang="ts">
	import '#lib/design/fonts.css';
	import '#lib/design/tokens.css';
	import '../app.css';
	import '#lib/themes/index.ts';
	import { onMount, type Snippet } from 'svelte';
	import { goto } from '$app/navigation';
	import { to, routeUrl } from '#lib/route.ts';
	import { page } from '$app/state';
	import { app } from '#lib/app-state.svelte.ts';
	import { dataSource, watchAlert } from '#lib/api/client.ts';
	import { isTyping } from '#lib/library.ts';
	import { hasModKey } from '#lib/platform.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import Toast from '#lib/components/Toast.svelte';
	import TitleBar from '#lib/components/shell/TitleBar.svelte';
	import Rail from '#lib/components/shell/Rail.svelte';
	import OpsecStrip from '#lib/components/shell/OpsecStrip.svelte';
	import KeyHelp from '#lib/components/shell/KeyHelp.svelte';
	import HowDialog from '#lib/components/shell/HowDialog.svelte';
	import CommandPalette from '#lib/components/shell/CommandPalette.svelte';
	import { overlays } from '#lib/components/shell/overlays.svelte.ts';
	import UpdateDialog from '#lib/components/settings/UpdateDialog.svelte';
	import { appWindow } from '#lib/window-state.svelte.ts';
	import { updates } from '#lib/updates.svelte.ts';
	import QuitDialog from '#lib/components/shell/QuitDialog.svelte';
	import { run } from '#lib/run/run.svelte.ts';

	let { children }: { children: Snippet } = $props();

	const NAV = [
		{ path: '/scan', key: '1' },
		{ path: '/library', key: '2' },
		{ path: '/people', key: '3' },
		{ path: '/settings', key: '4' }
	] as const;

	// Session-only shell state: the layout lives as long as the window, so a
	// plain $state survives moving between screens and is gone on restart.
	let userCollapsed = $state(false);
	let narrow = $state(false);
	let sampleDismissed = $state(false);

	const collapsed = $derived(narrow || userCollapsed);
	// First run: the Welcome screen owns the whole window (no rail, no OPSEC strip).
	const fullWindow = $derived(routeUrl(page.url).pathname === '/welcome');
	const sample = dataSource('list_usernames') === 'sample';

	$effect(() => {
		// Under 960px the rail is icons-only (TAURI_UI_DESIGN.md 7.0). jsdom has no matchMedia.
		if (typeof window.matchMedia !== 'function') return;
		const query = window.matchMedia('(max-width: 959.98px)');
		const update = () => (narrow = query.matches);
		update();
		query.addEventListener('change', update);
		return () => query.removeEventListener('change', update);
	});

	function onKeydown(event: KeyboardEvent) {
		// Ctrl+K (Cmd+K on macOS): the palette, also from inside a text box.
		if (hasModKey(event) && event.key.toLowerCase() === 'k') {
			event.preventDefault();
			overlays.toggle('palette');
			return;
		}
		// ? : the key help sheet, only when no text box has focus.
		if (event.key === '?' && !event.ctrlKey && !event.metaKey && !event.altKey && !isTyping(event.target)) {
			if (overlays.open !== null) return;
			event.preventDefault();
			overlays.show('keys');
			return;
		}
		if (!event.ctrlKey || event.altKey || event.metaKey) return;
		const nav = NAV.find((item) => item.key === event.key);
		if (nav) {
			event.preventDefault();
			overlays.close();
			void goto(to(nav.path));
			return;
		}
		if (event.key.toLowerCase() === 'f') {
			// Focus the filter of the current list, if the screen has one.
			const filter = document.querySelector<HTMLElement>('[data-filter]');
			if (filter) {
				event.preventDefault();
				filter.focus();
			}
		}
	}

	$effect(() => {
		// A window that reloaded mid-scan re-attaches to it (TAURI_UI_PLAN.md
		// 4.6): the engine replays the run so far, then continues live.
		const job = app.status?.active_job;
		if (!job || job.kind !== 'scan' || dataSource('attach_job') !== 'engine') return;
		if (run.state.status !== 'idle' || run.source !== null) return;
		void run.attach(job.job_id);
	});

	onMount(() => {
		// The "Scan finished" notification was clicked: show that scan, from
		// whichever screen is open.
		if (dataSource('watch_alert') !== 'engine') return;
		watchAlert(() => {
			overlays.close();
			void goto(to('/scan'));
		}).catch(() => undefined);
	});

	onMount(() => appWindow.watch());
	onMount(() => void updates.checkOnStart());

	$effect(() => {
		// Refresh app_status on window focus: the CLI may have changed the
		// database or settings while the window was in the background.
		const onFocus = () => void app.refreshStatus();
		window.addEventListener('focus', onFocus);
		return () => window.removeEventListener('focus', onFocus);
	});
</script>

<svelte:window onkeydown={onKeydown} />

<div class="app">
	<TitleBar {collapsed} bare={fullWindow} win={appWindow.state} />
	{#if sample && !sampleDismissed}
		<div class="sample-strip" role="note">
			<Icon name="info" />
			<span>Sample data — the desktop app shows your own database</span>
			<button type="button" class="ghost sm" aria-label="Dismiss the sample data notice" onclick={() => (sampleDismissed = true)}>
				<Icon name="x" />
			</button>
		</div>
	{/if}

	{#if fullWindow}
		<main class="full">
			{@render children()}
		</main>
	{:else}
		<div class="shell" class:collapsed>
			<Rail {collapsed} canToggle={!narrow} onToggle={() => (userCollapsed = !userCollapsed)} />
			<div class="main">
				<OpsecStrip />
				<main class="content">
					{@render children()}
				</main>
			</div>
		</div>
	{/if}
</div>

<CommandPalette />
<KeyHelp />
<HowDialog />
<QuitDialog />
<UpdateDialog
	open={updates.open}
	check={updates.found}
	busy={run.running || !!app.status?.active_job}
	onDownload={() => void updates.download()}
	onClose={() => (updates.open = false)}
/>
<Toast />

<style>
	.app {
		display: flex;
		flex-direction: column;
		height: 100vh;
	}
	.sample-strip {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		min-height: 1.75rem;
		padding: 0 var(--s-2) 0 var(--s-4);
		background: var(--tint-caution);
		border-bottom: 1px solid color-mix(in srgb, var(--caution) 35%, var(--bg));
		color: var(--ink-1);
		font: 500 var(--t-meta) / 1.2 var(--font-mono);
		letter-spacing: 0.04em;
	}
	.sample-strip > :global(.icon) {
		color: var(--caution);
	}
	.sample-strip button {
		margin-left: auto;
	}
	.shell {
		flex: 1;
		min-height: 0;
		display: grid;
		grid-template-columns: var(--rail-width) minmax(0, 1fr);
	}
	.shell.collapsed {
		grid-template-columns: var(--rail-width-collapsed) minmax(0, 1fr);
	}
	.full {
		flex: 1;
		min-height: 0;
		overflow-x: hidden;
		overflow-y: auto;
	}
	.main {
		min-width: 0;
		min-height: 0;
		display: flex;
		flex-direction: column;
	}
	/* Never a sideways page scroll: a wide list scrolls inside its own box. */
	.content {
		flex: 1;
		min-height: 0;
		overflow-x: hidden;
		overflow-y: auto;
		padding: var(--s-5);
	}
	@media (max-width: 760px) {
		.shell,
		.shell.collapsed {
			grid-template-columns: minmax(0, 1fr);
			grid-template-rows: auto minmax(0, 1fr);
		}
		.content {
			padding: var(--s-4);
		}
	}
</style>
