<!--
	The frame of a settings sub-page (Stealth browser, Model setup,
	Calibration): back link "Settings", the h1, an optional quiet line, the
	same group list as Settings (as links, this page's group current), then
	the page. Hrefs are static or `resolve('/literal')`: the safety lint refuses any other dynamic one.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import type { Snippet } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import SettingsNav from './SettingsNav.svelte';

	type Props = { group: 'browser' | 'ai' | 'calibration'; title: string; meta?: string; children: Snippet };
	let { group, title, meta, children }: Props = $props();
</script>

<section class="screen">
	{#if group === 'browser'}
		<a class="back" href="{resolve('/settings')}?group=browser"><Icon name="chevron-left" />Settings</a>
	{:else if group === 'ai'}
		<a class="back" href="{resolve('/settings')}?group=ai"><Icon name="chevron-left" />Settings</a>
	{:else}
		<a class="back" href="{resolve('/settings')}?group=calibration"><Icon name="chevron-left" />Settings</a>
	{/if}
	<header class="page-h">
		<h1 class="screen-title">{title}</h1>
		{#if meta}<p class="meta">{meta}</p>{/if}
	</header>
	<div class="set">
		<SettingsNav mode="links" current={group} />
		<div class="set-main">{@render children()}</div>
	</div>
</section>

<style>
	.screen {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		max-width: 72rem;
	}
	.back {
		align-self: flex-start;
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
		color: var(--ink-2);
		text-decoration: none;
		font: 500 var(--t-label) / 1.2 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
	}
	.back:hover {
		color: var(--ink-1);
	}
	.page-h {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	.meta {
		margin: 0;
		color: var(--ink-2);
	}
	.set {
		display: grid;
		grid-template-columns: 12.5rem minmax(0, 1fr);
		gap: var(--s-6);
		align-items: start;
	}
	.set-main {
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	@media (max-width: 1100px) {
		.set {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--s-4);
		}
	}
</style>
