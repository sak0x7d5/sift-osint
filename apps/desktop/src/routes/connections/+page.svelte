<!--
  Connections (TAURI_UI_DESIGN.md 6, D8): values shared between usernames.
  A top-level route, not /library/connections, so it can never shadow the
  record of a username literally called "connections". Read-only. With the
  feature switched off (CONNECTIONS_ENABLED) it sends you to the Library.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { to, recordHref } from '#lib/route.ts';
	import ConnectionsView from '#lib/components/connections/ConnectionsView.svelte';
	import { CONNECTIONS_ENABLED } from '#lib/components/connections/connections.ts';
	import { SharedFactsLoad } from '#lib/components/connections/shared.svelte.ts';
	import Icon from '#lib/icons/Icon.svelte';

	const shared = new SharedFactsLoad();

	$effect(() => {
		if (!CONNECTIONS_ENABLED) {
			void goto(to('/library'), { replace: true });
			return;
		}
		void shared.load();
	});

	function onKeydown(event: KeyboardEvent) {
		if (event.ctrlKey && !event.altKey && !event.metaKey && event.key.toLowerCase() === 'r') {
			event.preventDefault();
			void shared.load();
		}
	}
</script>

<svelte:window onkeydown={onKeydown} />

<section class="page">
	<header class="page-h">
		<a class="back" href={resolve('/library')}><Icon name="chevron-left" />Library</a>
		<h1 class="screen-title">Connections</h1>
	</header>
	<ConnectionsView
		facts={shared.error ? null : shared.facts}
		error={shared.error}
		onRetry={() => void shared.load()}
		onOpen={(username) => void goto(recordHref(username))}
		onScan={() => void goto(to('/scan'))}
	/>
</section>

<style>
	.page {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-width: 0;
	}
	.page-h {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
	}
	.page-h h1 {
		margin: 0;
	}
	.back {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
		width: fit-content;
		font: 500 var(--t-label) / 1.2 var(--font-mono);
		letter-spacing: 0.14em;
		text-transform: uppercase;
		color: var(--ink-2);
		text-decoration: none;
	}
	.back:hover {
		color: var(--primary);
	}
</style>
