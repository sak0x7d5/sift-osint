<!--
	ToggleButton (TAURI_UI_DESIGN.md 11.3): a view mode flipped while reading
	("All sources" S, "Found only" F, notes V). aria-pressed; pressed = accent
	ground + underline (`button.toggle` in app.css). Shows its key. A saved
	setting is a Switch instead, never this.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import type { IconName } from '#lib/icons/paths.ts';

	type Props = {
		pressed: boolean;
		onToggle: () => void;
		label: string;
		icon?: IconName;
		/** The single key that toggles it, e.g. "S". Shown, and set as aria-keyshortcuts. */
		shortcut?: string;
		disabled?: boolean;
		size?: 'sm' | 'md';
	};

	let { pressed, onToggle, label, icon, shortcut, disabled = false, size = 'md' }: Props = $props();
</script>

<button
	type="button"
	class="toggle"
	class:sm={size === 'sm'}
	aria-pressed={pressed}
	aria-keyshortcuts={shortcut}
	{disabled}
	onclick={onToggle}
>
	{#if icon}<Icon name={icon} />{/if}
	<span>{label}</span>
	{#if shortcut}<kbd aria-hidden="true">{shortcut}</kbd>{/if}
</button>
