<!--
	Callout (TAURI_UI_DESIGN.md 5.6): icon, a bold first line, one sentence,
	an optional action. Caution is the honesty style (fast mode, no anchors,
	another model). The colours are the `.callout` classes in app.css.
	`role="alert"` only when the caller says so (an error that just happened).
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';

	type Tone = 'info' | 'caution' | 'danger' | 'success';
	type Props = {
		tone?: Tone;
		title: string;
		/** The one sentence under the title. */
		text?: string;
		children?: Snippet;
		action?: Snippet;
		alert?: boolean;
	};

	let { tone = 'info', title, text, children, action, alert = false }: Props = $props();

	const ICON: Record<Tone, IconName> = {
		info: 'info',
		caution: 'alert-triangle',
		danger: 'octagon-alert',
		success: 'check'
	};
</script>

<div
	class="callout cmp"
	class:caution={tone === 'caution'}
	class:danger={tone === 'danger'}
	class:success={tone === 'success'}
	role={alert ? 'alert' : undefined}
>
	<span class="i"><Icon name={ICON[tone]} /></span>
	<div class="body">
		<strong class="wrap-anywhere">{title}</strong>
		{#if text}<span class="wrap-anywhere">{text}</span>{/if}
		{#if children}{@render children()}{/if}
	</div>
	{#if action}<div class="act">{@render action()}</div>{/if}
</div>

<style>
	.cmp {
		display: flex;
		gap: var(--s-3);
		align-items: flex-start;
	}
	.i {
		display: inline-flex;
		margin-top: 0.1rem;
		color: var(--primary);
	}
	.caution .i {
		color: var(--caution);
	}
	.danger .i {
		color: var(--danger);
	}
	.success .i {
		color: var(--st-found);
	}
	.body {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
	}
	strong {
		font-weight: 600;
	}
	.act {
		display: flex;
		gap: var(--s-2);
		align-self: center;
		flex: none;
	}
</style>
