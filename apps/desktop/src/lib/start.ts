// Where the app opens. Only the root is ever redirected: a page the user
// reached deliberately (a link, a shortcut, a reload) is never taken away.

export type StartRoute = '/welcome' | '/scan';

/** The first screen for the root path: Welcome on a first run, else Scan. */
export function startRoute(firstRun: boolean | null | undefined): StartRoute {
	return firstRun === true ? '/welcome' : '/scan';
}
