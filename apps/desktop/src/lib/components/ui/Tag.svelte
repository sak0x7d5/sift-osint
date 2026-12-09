<!--
	Tag (TAURI_UI_DESIGN.md 5.6, 11.3): square, mono caps; the `.tag` classes in
	app.css. Default is the ink-2 outline (probable, ambiguous, stored, from
	settings, env); caution for honesty tags (fast check, sample data). Tags sit
	BEFORE the URL, never after a button. Text only.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';

	type Props = {
		variant?: 'default' | 'caution' | 'danger' | 'ok' | 'solid';
		text?: string;
		children?: Snippet;
	};

	let { variant = 'default', text, children }: Props = $props();
</script>

<span
	class="tag"
	class:caution={variant === 'caution'}
	class:danger={variant === 'danger'}
	class:ok={variant === 'ok'}
	class:solid={variant === 'solid'}
	>{#if children}{@render children()}{:else}{text}{/if}</span
>
