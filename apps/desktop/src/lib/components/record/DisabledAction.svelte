<!--
  A real control that this build cannot run yet (it needs the new engine, or
  calibration, or write access). It stays in the Tab order (`aria-disabled`,
  not `disabled`), so keyboard users reach it and hear its reason: the reason
  is a Tooltip on hover and focus, wired by `aria-describedby`. Clicking does
  nothing. Never a native `title`.
-->
<script lang="ts">
	import { domId } from '#lib/dom.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';
	import Tooltip from '../ui/Tooltip.svelte';

	type Props = {
		label: string;
		reason: string;
		icon?: IconName;
		/** A key shown in the button, e.g. "B". */
		shortcut?: string;
		primary?: boolean;
		danger?: boolean;
		small?: boolean;
		side?: 'top' | 'bottom' | 'left' | 'right';
	};

	let { label, reason, icon, shortcut, primary = false, danger = false, small = false, side = 'top' }: Props =
		$props();
</script>

<Tooltip text={reason} {side}>
	{#snippet children(tip)}
		<button
			type="button"
			aria-disabled="true"
			aria-describedby={domId(tip, 0)}
			class:primary
			class:danger
			class:sm={small}
			onclick={(event) => event.preventDefault()}
		>
			{#if icon}<Icon name={icon} />{/if}
			<span>{label}</span>
			{#if shortcut}<kbd aria-hidden="true">{shortcut}</kbd>{/if}
		</button>
	{/snippet}
</Tooltip>
