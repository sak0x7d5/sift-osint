<!--
	"A scan is running. Stop it and quit?" (TAURI_UI_PLAN.md 3.2, TAURI_UI_DESIGN.md
	7.10). Closing the window during a scan is held back by the engine, which
	asks here instead (`watch_quit`). "Keep scanning" has the focus, so Enter
	or Esc keeps the scan; "Stop and quit" stops it the way Stop does (the
	results saved so far stay) and the app exits once the scan has ended.
	Registered once, from the layout. In a plain browser nothing registers:
	a tab simply closes.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import Dialog from '../Dialog.svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import { dataSource, quitApp, toAppError, watchQuit } from '#lib/api/client.ts';
	import type { QuitRequest } from '#lib/api/types.ts';
	import { toasts } from '../toasts.svelte.ts';

	let asked = $state<QuitRequest | null>(null);
	let quitting = $state(false);

	onMount(() => {
		if (dataSource('watch_quit') !== 'engine') return;
		watchQuit((request) => {
			if (!quitting) asked = request;
		}).catch(() => undefined);
	});

	async function stopAndQuit() {
		quitting = true;
		try {
			await quitApp();
		} catch (error) {
			quitting = false;
			const e = toAppError(error);
			toasts.show('warning', e.message, e.detail);
		}
	}
</script>

<Dialog open={asked !== null} title="A scan is running" onClose={() => !quitting && (asked = null)} initialFocus=".keep">
	<p class="ink2">
		{#if asked?.username}
			The scan for <span class="wrap-anywhere">{asked.username}</span> is still running.
		{:else}
			A scan is still running.
		{/if}
		Stop it and quit? Results saved so far are kept, and the next scan of this username can resume.
	</p>
	{#snippet actions()}
		<button type="button" class="keep" onclick={() => (asked = null)} disabled={quitting}>Keep scanning</button>
		<button type="button" class="danger solid" onclick={stopAndQuit} disabled={quitting} aria-busy={quitting}>
			<Icon name="square" />{quitting ? 'Stopping…' : 'Stop and quit'}
		</button>
	{/snippet}
</Dialog>

<style>
	.ink2 {
		margin: 0;
		color: var(--ink-2);
	}
</style>
