<!--
	"Profile so far" on the Scan screen: the profile this scan is building, as
	its pages are read. What a resumed scan had read before is there from the
	start, and anything wrong can be corrected while the scan goes on. A preview
	(a recorded scan) has nothing stored behind it, so nothing to correct.
-->
<script lang="ts">
	import { getExtractions, getRecord } from '#lib/api/client.ts';
	import type { RecordView, SiteExtraction } from '#lib/api/types.ts';
	import { NO_CORRECTIONS } from '#lib/corrections.ts';
	import { Corrector } from '#lib/corrector.svelte.ts';
	import type { RunState } from '#lib/run/reducer.ts';
	import LiveProfile from '../record/LiveProfile.svelte';

	let { s, preview, onOpen }: { s: RunState; preview: boolean; onOpen: () => void } = $props();

	const username = $derived(s.username ?? '');
	const found = $derived(s.findings.filter((row) => row.kind === 'found'));
	const addresses = $derived(new Map(found.map((row) => [row.site_name, row.url])));

	let view = $state.raw<RecordView | null>(null);
	let read = $state.raw<SiteExtraction[]>([]);
	// Rows of sites this scan is checking again would be the old ones.
	const kept = $derived(new Set(found.filter((row) => row.restored).map((row) => row.site_name)));
	const stored = $derived(read.filter((page) => kept.has(page.site_name)));

	async function loadRecord(name: string) {
		const next = await getRecord(name).catch(() => null);
		if (name === username) view = next;
	}

	const job = $derived(preview ? null : s.job_id);
	$effect(() => {
		view = null;
		read = [];
		if (job === null || username === '') return;
		const name = username;
		void loadRecord(name);
		getExtractions(name)
			.then((pages) => {
				if (name === username) read = pages;
			})
			.catch(() => {}); // The facts of this run still show.
	});

	const corrector = new Corrector(() => ({
		usernames: [username],
		corrections: view?.corrections ?? NO_CORRECTIONS,
		profile: null,
		reload: () => loadRecord(username)
	}));
</script>

<LiveProfile
	live={s.live}
	title={s.live.stage === 'ready' ? 'Profile' : 'Profile so far'}
	{stored}
	{username}
	{addresses}
	corrector={preview ? undefined : corrector}
	{onOpen}
/>
