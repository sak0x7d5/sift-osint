<!--
	"Profile so far" on the Scan screen: the profile this scan is building, as
	its pages are read. What a resumed scan had read before is there from the
	start, and anything wrong can be corrected while the scan goes on. A preview
	(a recorded scan) has nothing stored behind it, so nothing to correct.
-->
<script lang="ts">
	import { getExtractions } from '#lib/api/client.ts';
	import type { SiteExtraction } from '#lib/api/types.ts';
	import { Corrector } from '#lib/corrector.svelte.ts';
	import type { RunState } from '#lib/run/reducer.ts';
	import LiveProfile from '../record/LiveProfile.svelte';
	import type { Marks } from './marks.svelte.ts';

	let { s, preview, marks, onOpen }: { s: RunState; preview: boolean; marks: Marks; onOpen: () => void } = $props();

	const username = $derived(s.username ?? '');
	const found = $derived(s.findings.filter((row) => row.kind === 'found'));
	const addresses = $derived(new Map(found.map((row) => [row.site_name, row.url])));

	let read = $state.raw<SiteExtraction[]>([]);
	// Rows of sites this scan is checking again would be the old ones.
	const kept = $derived(new Set(found.filter((row) => row.restored).map((row) => row.site_name)));
	const stored = $derived(read.filter((page) => kept.has(page.site_name)));

	const job = $derived(preview ? null : s.job_id);
	$effect(() => {
		read = [];
		if (job === null || username === '') return;
		const name = username;
		getExtractions(name)
			.then((pages) => {
				if (name === username) read = pages;
			})
			.catch(() => {}); // The facts of this run still show.
	});

	const corrector = new Corrector(() => ({
		usernames: [username],
		corrections: marks.corrections,
		profile: null,
		reload: marks.reload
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
