// DOM helpers that keep user-derived text out of attributes and inline styles.

let counter = 0;

/** A fresh prefix for one component instance's element ids. */
export function uniquePrefix(name: string): string {
	counter += 1;
	return `sift-${name}-${counter}`;
}

/** The ONLY way to build a dynamic `id` / `aria-*` id reference; the safety
 * lint rejects anything else. Parts must be app-generated (a uniquePrefix and
 * numbers), never user data. */
export function domId(prefix: string, ...parts: number[]): string {
	return [prefix, ...parts.map((n) => String(Math.trunc(n)))].join('-');
}

/** Every class name `cls()` will ever emit: the tables' column classes. A new
 * one is added here, deliberately, next to the CSS that styles it. */
export const CLASS_VOCABULARY = [
	'c-status',
	'c-mark',
	'c-site',
	'c-time',
	'c-detail',
	'c-facts',
	'c-user',
	'c-num',
	// Library case table and record Accounts table (D3/D4).
	'c-person',
	'c-profile',
	'c-note',
	'c-cat',
	'c-tags',
	'c-url',
	'c-act'
] as const;

export type ClassName = (typeof CLASS_VOCABULARY)[number];

const KNOWN_CLASSES: ReadonlySet<string> = new Set(CLASS_VOCABULARY);

/** The ONLY way to pass a dynamic `class` value; the safety lint rejects
 * anything else (use `class:name={cond}` for toggles). Returns the name only
 * if it is in CLASS_VOCABULARY, otherwise nothing -- checked at run time as
 * well as by the type, so a string from data can never reach the attribute
 * through here, whatever a caller casts. */
export function cls(name: ClassName | undefined): ClassName | undefined {
	return name !== undefined && KNOWN_CLASSES.has(name) ? name : undefined;
}

/** Svelte action: set a pixel height through the CSSOM. The CSP
 * (`style-src 'self'`) blocks `style="..."` attributes, but not property
 * writes on `element.style`, which is how the virtual table sizes its spacers. */
export function cssHeight(node: HTMLElement, px: number) {
	const set = (value: number) => node.style.setProperty('height', `${Math.max(0, value)}px`);
	set(px);
	return { update: set };
}
