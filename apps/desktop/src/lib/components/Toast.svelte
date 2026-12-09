<!--
  Toast stack, bottom-right, at most three. Polite live region; an error is
  also announced by its "error:" prefix. The end-of-scan count is NOT
  announced here: the Scan screen has its own live region for that, so each
  fact is announced once. Icon + one line (+ detail) + an optional action.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import { toasts, type ToastLevel } from './toasts.svelte.ts';

	const ICON: Record<ToastLevel, IconName> = {
		info: 'info',
		success: 'check',
		warning: 'alert-triangle',
		error: 'octagon-alert'
	};
</script>

<div class="stack" role="status" aria-live="polite">
	{#each toasts.items as item (item.id)}
		<div class="toast" data-level={item.level}>
			<span class="i"><Icon name={ICON[item.level]} /></span>
			<div class="text wrap-anywhere">
				<span class="visually-hidden">{item.level}:</span>
				{item.text}
				{#if item.detail}<div class="detail clamp">{item.detail}</div>{/if}
			</div>
			{#if item.button}
				<button type="button" class="sm" onclick={() => toasts.act(item.id)}>{item.button.label}</button>
			{/if}
			<button type="button" class="ghost sm close" aria-label="Dismiss" onclick={() => toasts.dismiss(item.id)}>
				<Icon name="x" />
			</button>
		</div>
	{/each}
</div>

<style>
	.stack {
		position: fixed;
		right: var(--s-4);
		bottom: var(--s-4);
		z-index: 60;
		display: grid;
		gap: var(--s-2);
		width: min(26rem, calc(100vw - 2rem));
	}
	.toast {
		display: flex;
		align-items: flex-start;
		gap: var(--s-3);
		background: var(--raise-2);
		border: 1px solid var(--line-strong);
		border-left: 3px solid var(--primary);
		border-radius: var(--r-3);
		box-shadow: var(--shadow);
		padding: var(--s-3) var(--s-2) var(--s-3) var(--s-4);
	}
	.i {
		display: inline-flex;
		margin-top: 0.1rem;
		color: var(--primary);
	}
	.toast[data-level='success'] {
		border-left-color: var(--st-found);
	}
	.toast[data-level='success'] .i {
		color: var(--st-found);
	}
	.toast[data-level='warning'] {
		border-left-color: var(--caution);
	}
	.toast[data-level='warning'] .i {
		color: var(--caution);
	}
	.toast[data-level='error'] {
		border-left-color: var(--danger);
	}
	.toast[data-level='error'] .i {
		color: var(--danger);
	}
	.text {
		flex: 1;
		min-width: 0;
	}
	.detail {
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
	.close {
		padding: 0 var(--s-1);
	}
</style>
