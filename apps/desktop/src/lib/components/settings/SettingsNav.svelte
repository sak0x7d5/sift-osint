<!--
	The settings group list (TAURI_UI_DESIGN.md 7.4). On /settings it is a
	real vertical tab list (role="tablist", aria-orientation="vertical"; Up /
	Down / Home / End move and select, one Tab stop), each tab owning the panel
	`panelId` names; a tab with unsaved changes shows a dot. On the sub-pages
	(Stealth browser, Model setup, Calibration) the same list is plain
	navigation links, the sub-page's group marked current. Hrefs are written
	out: the safety lint refuses a dynamic href.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import Icon from '#lib/icons/Icon.svelte';
	import { domId } from '#lib/dom.ts';
	import { GROUPS, type GroupId } from '#lib/settings.ts';

	type Props = {
		mode: 'tabs' | 'links';
		current: GroupId;
		/** tabs: select a group. */
		onSelect?: (id: GroupId) => void;
		dirty?: ReadonlySet<GroupId>;
		/** tabs: id prefixes from the page. Tab i is domId(tabPrefix, i); the
		 * one panel is domId(panelPrefix, 0) and is labelled by the selected tab. */
		tabPrefix?: string;
		panelPrefix?: string;
	};

	let { mode, current, onSelect, dirty = new Set(), tabPrefix = 'settings-tab', panelPrefix = 'settings-panel' }: Props = $props();

	let list = $state<HTMLDivElement | undefined>();

	function onKeydown(event: KeyboardEvent) {
		const index = GROUPS.findIndex((g) => g.id === current);
		let next = -1;
		if (event.key === 'ArrowDown' || event.key === 'ArrowRight') next = (index + 1) % GROUPS.length;
		else if (event.key === 'ArrowUp' || event.key === 'ArrowLeft') next = (index - 1 + GROUPS.length) % GROUPS.length;
		else if (event.key === 'Home') next = 0;
		else if (event.key === 'End') next = GROUPS.length - 1;
		if (next < 0) return;
		event.preventDefault();
		const group = GROUPS[next];
		if (!group) return;
		onSelect?.(group.id);
		list?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
	}
</script>

{#if mode === 'tabs'}
	<!-- svelte-ignore a11y_interactive_supports_focus -->
	<div
		class="subnav"
		role="tablist"
		aria-orientation="vertical"
		aria-label="Settings groups"
		bind:this={list}
		onkeydown={onKeydown}
	>
		{#each GROUPS as group, i (group.id)}
			<button
				type="button"
				role="tab"
				id={domId(tabPrefix, i)}
				aria-selected={group.id === current}
				aria-controls={domId(panelPrefix, 0)}
				tabindex={group.id === current ? 0 : -1}
				class:current={group.id === current}
				onclick={() => onSelect?.(group.id)}
			>
				<span class="i"><Icon name={group.icon} /></span>
				<span class="name">{group.label}</span>
				{#if dirty.has(group.id)}<span class="dot" aria-hidden="true"></span><span class="visually-hidden">, unsaved changes</span>{/if}
			</button>
		{/each}
	</div>
{:else}
	<nav class="subnav" aria-label="Settings groups">
		<a href="{resolve('/settings')}?group=scanning" class:current={current === 'scanning'} aria-current={current === 'scanning' ? 'page' : undefined}
			><span class="i"><Icon name="radar" /></span><span class="name">Scanning</span></a
		>
		<a href="{resolve('/settings')}?group=ai" class:current={current === 'ai'} aria-current={current === 'ai' ? 'page' : undefined}
			><span class="i"><Icon name="cpu" /></span><span class="name">AI model</span></a
		>
		<a href="{resolve('/settings')}?group=appearance" class:current={current === 'appearance'} aria-current={current === 'appearance' ? 'page' : undefined}
			><span class="i"><Icon name="palette" /></span><span class="name">Appearance</span></a
		>
		<a href={resolve('/settings/browser')} class:current={current === 'browser'} aria-current={current === 'browser' ? 'page' : undefined}
			><span class="i"><Icon name="globe" /></span><span class="name">Stealth browser</span></a
		>
		<a href={resolve('/settings/calibration')} class:current={current === 'calibration'} aria-current={current === 'calibration' ? 'page' : undefined}
			><span class="i"><Icon name="sliders" /></span><span class="name">Calibration</span></a
		>
		<a href="{resolve('/settings')}?group=data" class:current={current === 'data'} aria-current={current === 'data' ? 'page' : undefined}
			><span class="i"><Icon name="database" /></span><span class="name">Data &amp; updates</span></a
		>
	</nav>
{/if}

<style>
	.subnav {
		position: sticky;
		top: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	button,
	a {
		display: flex;
		align-items: center;
		justify-content: flex-start;
		gap: var(--s-3);
		min-height: 2.25rem;
		padding: 0 var(--s-2);
		border: 0;
		border-radius: var(--r-1);
		background: transparent;
		color: var(--ink-2);
		font: 500 var(--t-body) / 1.2 var(--font-sans);
		text-decoration: none;
		text-align: left;
		white-space: nowrap;
		cursor: pointer;
	}
	button:hover:not(:disabled),
	a:hover {
		background: var(--raise-2);
		color: var(--ink-1);
		border-color: transparent;
	}
	.current {
		background: var(--tint-accent);
		color: var(--ink-1);
	}
	.i {
		display: inline-flex;
		color: var(--ink-2);
	}
	.current .i {
		color: var(--primary);
	}
	.name {
		min-width: 0;
	}
	.dot {
		width: 0.4rem;
		height: 0.4rem;
		margin-left: auto;
		border-radius: 50%;
		background: var(--caution);
	}
	@media (max-width: 1100px) {
		.subnav {
			position: static;
			flex-direction: row;
			flex-wrap: wrap;
		}
	}
	@media (max-width: 760px) {
		.subnav {
			flex-wrap: nowrap;
			overflow-x: auto;
			padding-bottom: var(--s-1);
			border-bottom: 1px solid var(--line);
		}
		button,
		a {
			flex: none;
		}
	}
</style>
