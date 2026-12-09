import { redirect } from '@sveltejs/kit';
import { app } from '#lib/app-state.svelte.ts';
import { to } from '#lib/route.ts';
import { startRoute } from '#lib/start.ts';

// The root only decides where to start: Welcome on a first run, else Scan.
// Other paths never pass through here, so a deliberate page is left alone.
// The target goes through `to()`: under the artifact build's hash router a bare
// '/scan' is a server path (a 404), while `to()` gives '#/scan'.
export async function load({ parent }) {
	await parent(); // the layout has loaded app_status
	redirect(307, to(startRoute(app.status?.first_run)));
}
