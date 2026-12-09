// Anchors (plan 3.3, design 7.10): facts the user already knows about the
// person, which Pass 2 checks every site against. The engine is the
// authority (sift-core `build_investigation_context` collapses duplicates
// and decides the grouping that feeds the synthesis hash); this module only
// keeps the dialog's list tidy, with the same canonical field names and the
// same value comparison, so a duplicate is never shown twice.

import type { AnchorInput } from '#lib/api/types.ts';

/** The canonical profile fields (sift-core `CANONICAL_PROFILE_FIELDS`), in
 * the order Pass 1 is offered them: the dialog's field suggestions. */
export const CANONICAL_FIELDS: readonly string[] = [
	'full_name',
	'bio',
	'roles',
	'organizations',
	'location',
	'languages',
	'usernames',
	'aliases',
	'url',
	'email',
	'phone'
];

/** sift-core `FIELD_ALIASES`. */
const ALIASES: Readonly<Record<string, string>> = {
	name: 'full_name',
	real_name: 'full_name',
	display_name: 'full_name',
	fullname: 'full_name',
	alias: 'aliases',
	handle: 'usernames',
	username: 'usernames',
	other_username: 'usernames',
	other_usernames: 'usernames',
	mail: 'email',
	email_address: 'email',
	telephone: 'phone',
	phone_number: 'phone',
	website: 'url',
	personal_website: 'url',
	link: 'url',
	company: 'organizations',
	organization: 'organizations',
	organisation: 'organizations',
	employer: 'organizations',
	job: 'roles',
	occupation: 'roles',
	role: 'roles',
	city: 'location',
	country: 'location',
	locations: 'location',
	about: 'bio',
	description: 'bio',
	headline: 'bio',
	summary: 'bio',
	language: 'languages'
};

function snake(text: string): string {
	return text
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, '_')
		.replace(/^_+|_+$/g, '');
}

/** The canonical name a field files under (the last dotted segment, through
 * the alias table). The engine also folds contextual parents
 * (`organizations.name`); the dialog never sends dotted names. */
export function canonicalField(field: string): string {
	const parts = field.split('.').map(snake).filter((p) => p !== '');
	const last = parts[parts.length - 1];
	if (last === undefined) return 'fact';
	return Object.hasOwn(ALIASES, last) ? (ALIASES[last] ?? last) : last;
}

/** The form two values are compared in, for `field` (sift-core
 * `normalize_value`, close enough for spotting a duplicate). */
export function normalizeValue(field: string, value: string): string {
	const canonical = canonicalField(field);
	const text = value.trim().replace(/\s+/g, ' ');
	if (canonical === 'email' || canonical === 'usernames') return text.replace(/^@/, '').toLowerCase();
	if (canonical === 'phone') return text.replace(/\D+/g, '');
	const folded = text.toLowerCase();
	if (canonical === 'url' || folded.startsWith('http://') || folded.startsWith('https://')) {
		try {
			const parsed = new URL(text.includes('://') ? text : `https://${text}`);
			const host = parsed.hostname.toLowerCase().replace(/^www\./, '');
			return `//${host}${parsed.pathname.replace(/\/+$/, '')}`;
		} catch {
			return folded;
		}
	}
	return folded;
}

const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const URLISH = /^(https?:\/\/|www\.)\S+$/i;

/** The field an email or a URL typed with no field gets; null otherwise. */
export function autoField(value: string): 'email' | 'url' | null {
	const text = value.trim();
	if (EMAIL.test(text)) return 'email';
	if (URLISH.test(text)) return 'url';
	return null;
}

export type AddResult = { anchors: AnchorInput[] } | { error: string };

/** Add one anchor: blank field auto-typed for an email or URL, the field
 * stored under its canonical name, duplicates refused (compared canonically). */
export function addAnchor(anchors: readonly AnchorInput[], field: string, value: string): AddResult {
	const text = value.trim();
	if (text === '') return { error: 'Type a value.' };
	const typed = field.trim() === '' ? autoField(text) : field.trim();
	if (typed === null) return { error: 'Name the field, for example full_name or location.' };
	// The engine reads `field=value` with an optional `trust:` prefix.
	if (/[:=]/.test(typed)) return { error: 'A field name cannot contain ":" or "=".' };
	if (text.startsWith('[') && text.endsWith(']')) return { error: 'One value per anchor: add each one separately.' };
	const canonical = canonicalField(typed);
	const key = normalizeValue(canonical, text);
	const duplicate = anchors.some((a) => canonicalField(a.field) === canonical && normalizeValue(a.field, a.value) === key);
	if (duplicate) return { error: 'That anchor is already in the list.' };
	return { anchors: [...anchors, { field: canonical, value: text }] };
}
