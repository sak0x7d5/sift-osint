<!--
	Switch (TAURI_UI_DESIGN.md 11.3): ONLY for a saved setting (NSFW sites,
	check for updates). Square, to match the geometry. A native checkbox with
	role="switch", so the keyboard and the screen reader get it for free.
	A view mode is a ToggleButton instead.
-->
<script lang="ts">
	type Props = {
		checked: boolean;
		label: string;
		onChange?: (checked: boolean) => void;
		disabled?: boolean;
		/** Visually hide the label (it stays the accessible name). */
		hideLabel?: boolean;
	};

	let { checked = $bindable(), label, onChange, disabled = false, hideLabel = false }: Props = $props();
</script>

<label class="switch" class:disabled>
	<input
		type="checkbox"
		role="switch"
		bind:checked
		{disabled}
		onchange={(event) => onChange?.(event.currentTarget.checked)}
	/>
	<span class:visually-hidden={hideLabel}>{label}</span>
</label>

<style>
	.switch {
		display: inline-flex;
		align-items: center;
		gap: var(--s-2);
		cursor: pointer;
		color: var(--ink-1);
	}
	.switch.disabled {
		color: var(--ink-3);
		cursor: not-allowed;
	}
	input {
		appearance: none;
		flex: none;
		position: relative;
		width: 2.25rem;
		height: 1.125rem;
		margin: 0;
		border-radius: var(--r-1);
		background: var(--line-strong);
		cursor: inherit;
		transition: background-color var(--m-fast) var(--ease);
	}
	input::after {
		content: '';
		position: absolute;
		top: 2px;
		left: 2px;
		width: 0.875rem;
		height: 0.875rem;
		border-radius: 1px;
		background: var(--fg);
		transition: transform var(--m-fast) var(--ease);
	}
	input:checked {
		background: var(--primary);
	}
	input:checked::after {
		transform: translateX(1.125rem);
		background: var(--on-primary);
	}
	input:disabled {
		opacity: 0.45;
	}
</style>
