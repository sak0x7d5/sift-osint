<!--
	The theme gallery (TAURI_UI_DESIGN.md 7.4): ten cards, each a live
	mini-app drawn in that theme (`data-theme` on the card, so the theme's
	tokens apply inside it), with its name and a Dark / Light tag. A radio
	group: arrow keys move and preview, one Tab stop. The saved theme has a
	ring and corner ticks ("Selected" for screen readers); a different
	previewed theme takes the ring instead ("Previewing").
-->
<script lang="ts">
	import Tag from '#lib/components/ui/Tag.svelte';
	import { THEMES, type ThemeName } from '#lib/themes/index.ts';
	import { themeTone } from '#lib/settings.ts';
	import { domId } from '#lib/dom.ts';

	type Props = {
		saved: ThemeName;
		preview: ThemeName;
		onChoose: (name: ThemeName) => void;
		disabled?: boolean;
		/** The SettingsRow prefix: its label is domId(labelPrefix, 1). */
		labelPrefix: string;
	};

	let { saved, preview, onChoose, disabled = false, labelPrefix }: Props = $props();
	let group = $state<HTMLDivElement | undefined>();

	function onKeydown(event: KeyboardEvent) {
		if (disabled) return;
		const index = THEMES.indexOf(preview);
		let next = -1;
		if (event.key === 'ArrowRight' || event.key === 'ArrowDown') next = (index + 1) % THEMES.length;
		else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') next = (index - 1 + THEMES.length) % THEMES.length;
		else if (event.key === 'Home') next = 0;
		else if (event.key === 'End') next = THEMES.length - 1;
		if (next < 0) return;
		event.preventDefault();
		const name = THEMES[next];
		if (!name) return;
		onChoose(name);
		group?.querySelectorAll<HTMLButtonElement>('[role="radio"]')[next]?.focus();
	}
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div class="gallery" role="radiogroup" aria-labelledby={domId(labelPrefix, 1)} bind:this={group} onkeydown={onKeydown}>
	{#each THEMES as name (name)}
		{@const isSaved = name === saved}
		{@const isPreview = name === preview}
		<button
			type="button"
			role="radio"
			class="tcard"
			class:tick={isPreview}
			class:ring={isPreview}
			data-theme={name}
			aria-checked={isPreview}
			tabindex={isPreview ? 0 : -1}
			{disabled}
			onclick={() => onChoose(name)}
		>
			<span class="mini" aria-hidden="true">
				<span class="m-rail"><i></i><i></i><i></i></span>
				<span class="m-main">
					<span class="m-title"></span>
					<span class="m-row"><span class="m-chip"></span><span class="m-btn"></span></span>
				</span>
			</span>
			<span class="tname">
				<span class="n">{name}</span>
				<Tag text={themeTone(name)} />
			</span>
			{#if isSaved && isPreview}<span class="visually-hidden">Selected</span>{/if}
			{#if isPreview && !isSaved}<span class="visually-hidden">Previewing</span>{/if}
			{#if isSaved && !isPreview}<span class="visually-hidden">Saved</span>{/if}
		</button>
	{/each}
</div>

<style>
	.gallery {
		width: 100%;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(9.5rem, 1fr));
		gap: var(--s-3);
	}
	.tcard {
		position: relative;
		display: flex;
		flex-direction: column;
		align-items: stretch;
		justify-content: flex-start;
		gap: var(--s-2);
		min-height: 0;
		padding: var(--s-2);
		background: var(--bg);
		color: var(--fg);
		border: 1px solid var(--line-strong);
		border-radius: var(--r-1);
		text-align: left;
		white-space: normal;
		min-width: 0;
	}
	.tcard:hover:not(:disabled) {
		border-color: var(--primary);
	}
	.tcard.ring {
		border-color: var(--primary);
		box-shadow: 0 0 0 1px var(--primary);
	}
	.tcard:disabled {
		background: var(--bg);
		color: var(--fg);
		opacity: 0.7;
	}
	.tname {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-1);
		flex-wrap: wrap;
		font: 600 var(--t-meta) / 1.2 var(--font-sans);
	}
	/* The card's own theme ink (data-theme scopes the tokens), so the name
	 * reads in that theme rather than inheriting a quieter button colour. */
	.n {
		overflow-wrap: anywhere;
		color: var(--ink-1);
	}
	.mini {
		display: grid;
		grid-template-columns: 1.1rem minmax(0, 1fr);
		height: 4.25rem;
		border: 1px solid var(--rule);
		border-radius: var(--r-1);
		overflow: hidden;
		background: var(--surface);
	}
	.m-rail {
		background: var(--panel);
		display: flex;
		flex-direction: column;
		gap: 3px;
		padding: 6px 4px;
		border-right: 1px solid var(--rule);
	}
	.m-rail i {
		display: block;
		height: 3px;
		border-radius: 1px;
		background: var(--ink-3);
	}
	.m-rail i:first-child {
		background: var(--primary);
	}
	.m-main {
		display: flex;
		flex-direction: column;
		gap: 7px;
		padding: 7px;
		min-width: 0;
	}
	.m-title {
		display: block;
		height: 5px;
		width: 58%;
		border-radius: 1px;
		background: var(--fg);
	}
	.m-row {
		display: flex;
		gap: 6px;
		align-items: center;
	}
	.m-chip {
		position: relative;
		display: block;
		width: 1.6rem;
		height: 0.65rem;
		border-radius: var(--r-1);
		background: var(--tint-found);
		border: 1px solid var(--st-found);
	}
	.m-chip::before {
		content: '';
		position: absolute;
		left: 3px;
		top: 50%;
		width: 4px;
		height: 4px;
		margin-top: -2px;
		border-radius: 50%;
		background: var(--st-found);
	}
	.m-btn {
		display: block;
		width: 1.7rem;
		height: 0.7rem;
		border-radius: 1px;
		background: var(--primary);
	}
</style>
