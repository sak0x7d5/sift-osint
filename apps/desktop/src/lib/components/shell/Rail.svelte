<!--
	The rail (TAURI_UI_DESIGN.md 7.0): app mark + "sift", the search / command
	button (opens the palette; shows Ctrl+K, or ⌘K on macOS), then Scan /
	Library / People / Settings with icons and their Ctrl+1 to 4 in tooltips, a live dot
	on Scan while a run is active, and the status dock at the bottom.
	192px wide; 56px icons-only when `collapsed` (under 960px, or the user's
	own session-only toggle), "How it works" above the toggle. Under 760px the layout turns it into a top bar.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { routeUrl } from '#lib/route.ts';
	import { domId } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import { isMac } from '#lib/platform.ts';
	import { run } from '#lib/run/run.svelte.ts';
	import KeyHint from '../ui/KeyHint.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import StatusDock from './StatusDock.svelte';
	import BrandMark from './BrandMark.svelte';
	import { overlays, palette } from './overlays.svelte.ts';

	type Props = {
		collapsed: boolean;
		/** False under 960px, where the rail is icons-only whatever the user chose. */
		canToggle: boolean;
		onToggle: () => void;
	};

	let { collapsed, canToggle, onToggle }: Props = $props();

	const mac = isMac();
	// Connections lives at /connections but belongs to the Library.
	const here = (path: string) =>
		routeUrl(page.url).pathname.startsWith(path) ||
		(path === '/library' && routeUrl(page.url).pathname.startsWith('/connections'));
	// Tooltips open to the right of the rail, into the screen, so they never clip.
	const tipSide = 'right';

	type Nav = { path: '/scan' | '/library' | '/people' | '/settings'; label: string; key: string; icon: IconName };
	const NAV: readonly Nav[] = [
		{ path: '/scan', label: 'Scan', key: '1', icon: 'radar' },
		{ path: '/library', label: 'Library', key: '2', icon: 'folder' },
		{ path: '/people', label: 'People', key: '3', icon: 'users' },
		{ path: '/settings', label: 'Settings', key: '4', icon: 'settings' }
	];
</script>

<nav class="rail" class:collapsed aria-label="Main">
	<div class="brand">
		<BrandMark />
		<span class="name">sift</span>
	</div>

	<Tooltip text={mac ? 'Search or run (⌘K)' : 'Search or run (Ctrl+K)'} side={tipSide}>
		{#snippet children(tip)}
			<button
				type="button"
				class="cmd"
				aria-label={collapsed ? 'Search or run' : undefined}
				aria-describedby={domId(tip, 0)}
				aria-keyshortcuts={mac ? 'Meta+K' : 'Control+K'}
				onclick={() => palette.show()}
			>
				<Icon name="search" />
				{#if !collapsed}<span class="cmd-text">Search…</span><KeyHint keys={['Mod', 'K']} />{/if}
			</button>
		{/snippet}
	</Tooltip>

	<!-- Static hrefs only: the safety lint rejects any dynamic href. -->
	<ul class="nav">
		{#each NAV as item (item.path)}
			<li>
				<Tooltip text="{item.label} (Ctrl+{item.key})" side={tipSide}>
					{#snippet children(tip)}
						{#if item.path === '/scan'}
							<a
								href={resolve('/scan')}
								aria-current={here('/scan') ? 'page' : undefined}
								aria-describedby={domId(tip, 0)}
								aria-keyshortcuts="Control+1"
							>
								<Icon name={item.icon} size={20} />
								<span class="label-text" class:visually-hidden={collapsed}>Scan</span>
								{#if run.running}<span class="live" aria-hidden="true"></span><span class="visually-hidden"
										>(scan running)</span
									>{/if}
							</a>
						{:else if item.path === '/library'}
							<a
								href={resolve('/library')}
								aria-current={here('/library') ? 'page' : undefined}
								aria-describedby={domId(tip, 0)}
								aria-keyshortcuts="Control+2"
							>
								<Icon name={item.icon} size={20} />
								<span class="label-text" class:visually-hidden={collapsed}>Library</span>
							</a>
						{:else if item.path === '/people'}
							<a
								href={resolve('/people')}
								aria-current={here('/people') ? 'page' : undefined}
								aria-describedby={domId(tip, 0)}
								aria-keyshortcuts="Control+3"
							>
								<Icon name={item.icon} size={20} />
								<span class="label-text" class:visually-hidden={collapsed}>People</span>
							</a>
						{:else}
							<a
								href={resolve('/settings')}
								aria-current={here('/settings') ? 'page' : undefined}
								aria-describedby={domId(tip, 0)}
								aria-keyshortcuts="Control+4"
							>
								<Icon name={item.icon} size={20} />
								<span class="label-text" class:visually-hidden={collapsed}>Settings</span>
							</a>
						{/if}
					{/snippet}
				</Tooltip>
			</li>
		{/each}
	</ul>

	<StatusDock {collapsed} />

	<Tooltip text="How sift works, in three steps" side={tipSide}>
		{#snippet children(tip)}
			<button
				type="button"
				class="ghost sm help"
				aria-label={collapsed ? 'How sift works' : undefined}
				aria-describedby={domId(tip, 0)}
				onclick={() => overlays.show('how')}
			>
				<Icon name="info" />
				{#if !collapsed}<span>How it works</span>{/if}
			</button>
		{/snippet}
	</Tooltip>

	{#if canToggle}
		<button
			type="button"
			class="ghost sm collapse"
			aria-label={collapsed ? 'Expand the rail' : 'Collapse the rail'}
			aria-expanded={!collapsed}
			onclick={onToggle}
		>
			<Icon name={collapsed ? 'chevron-right' : 'chevron-left'} />
			{#if !collapsed}<span>Collapse</span>{/if}
		</button>
	{/if}
</nav>

<style>
	.rail {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		min-width: 0;
		min-height: 0;
		padding: var(--s-3) var(--s-2);
		background: color-mix(in srgb, var(--surface) 70%, var(--bg));
		border-right: 1px solid var(--line);
	}
	.brand {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-1) var(--s-2) var(--s-2);
		font: 600 1rem / 1 var(--font-mono);
		letter-spacing: 0.18em;
		text-transform: uppercase;
	}
	.rail > :global(.tt-anchor),
	.nav :global(.tt-anchor) {
		display: flex;
	}
	.cmd {
		flex: 1;
		justify-content: flex-start;
		gap: var(--s-2);
		min-height: 2rem;
		padding: 0 var(--s-2);
		background: var(--bg);
		border: 1px solid var(--line);
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1 var(--font-sans);
	}
	.cmd-text {
		flex: 1;
		text-align: left;
	}
	.nav {
		list-style: none;
		margin: var(--s-2) 0 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.nav a {
		flex: 1;
		display: flex;
		align-items: center;
		gap: var(--s-3);
		min-height: 2.25rem;
		padding: 0 var(--s-2);
		border-radius: var(--r-1);
		color: var(--ink-2);
		text-decoration: none;
		font: 500 0.8125rem / 1 var(--font-mono);
		letter-spacing: 0.06em;
		text-transform: uppercase;
	}
	.nav a:hover {
		background: var(--raise-2);
		color: var(--ink-1);
	}
	.nav a[aria-current='page'] {
		background: var(--tint-accent);
		box-shadow: inset 2px 0 0 var(--primary);
		color: var(--ink-1);
	}
	.nav a[aria-current='page'] :global(.icon) {
		color: var(--primary);
	}
	.live {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--st-found);
		margin-left: auto;
		flex: none;
	}
	.help {
		flex: 1;
	}
	.help,
	.collapse {
		justify-content: flex-start;
	}

	/* Icons only. */
	.collapsed {
		align-items: stretch;
	}
	.collapsed .brand {
		justify-content: center;
		padding-inline: 0;
	}
	.collapsed .name {
		display: none;
	}
	.collapsed .cmd,
	.collapsed .nav a,
	.collapsed .help,
	.collapsed .collapse {
		justify-content: center;
		padding: 0;
	}
	.collapsed .live {
		position: absolute;
		margin: 0;
		transform: translate(10px, -8px);
	}
	.collapsed .nav a {
		position: relative;
	}

	/* Under 760px the rail is a top bar (the layout stacks the shell). */
	@media (max-width: 760px) {
		.rail {
			flex-direction: row;
			align-items: center;
			padding: var(--s-2);
			border-right: 0;
			border-bottom: 1px solid var(--line);
		}
		.brand {
			padding: 0 var(--s-1);
		}
		.nav {
			flex-direction: row;
			margin: 0;
		}
		.nav a {
			padding: 0 var(--s-2);
		}
		.help,
		.collapse {
			display: none;
		}
	}
</style>
