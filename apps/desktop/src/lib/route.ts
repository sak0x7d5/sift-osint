// Router-agnostic navigation. The desktop build uses the pathname router; the
// browser-hosted "artifact" build (`vite build --mode artifact`) uses the hash
// router, because it is served from a URL path nobody knows in advance. In hash
// mode the route lives in `location.hash`, so a bare '/library' is an external
// URL and `page.url.pathname` is the host's path, not the route.
//
// Everything that builds an in-app URL goes through `to()` / `recordHref()`
// (SvelteKit's `resolve()` underneath), and everything that reads the current
// route goes through `routeUrl()`.
import { resolve } from '$app/paths';
import type { RouteId } from '$app/types';

/** True when the router is the hash router: resolve() then yields '#/...'. */
const hashRouting = resolve('/').startsWith('#');

/** The route's own URL: `page.url` as-is, or the one inside `location.hash`. */
export function routeUrl(url: Pick<URL, 'hash' | 'pathname' | 'search'> & { searchParams: Pick<URLSearchParams, 'get'> }): Pick<URL, 'pathname' | 'search'> & { searchParams: Pick<URLSearchParams, 'get'> } {
	if (!hashRouting) return url;
	return new URL(url.hash.replace(/^#/, '') || '/', 'http://route.invalid');
}

/**
 * An in-app URL for a static route, optionally with a query: `to('/scan')`,
 * `to('/settings?group=ai')`. The query is appended after resolving, so it
 * works the same under both routers.
 */
export function to(path: string): string {
	const q = path.indexOf('?');
	if (q === -1) return resolve(path as RouteId & '/');
	return resolve(path.slice(0, q) as RouteId & '/') + path.slice(q);
}

/** The record screen for a username, optionally on a section. */
export function recordHref(username: string, section?: string): string {
	const base = resolve('/library/[username]', { username });
	return section ? `${base}?section=${section}` : base;
}

/** The screen of one person (several usernames), optionally on a section. */
export function personHref(name: string, section?: string): string {
	const base = resolve('/people/[name]', { name });
	return section ? `${base}?section=${section}` : base;
}
