// The cloud model picker's logic, apart from the component so it can be
// tested: which listings show, in what order, how a price reads, and when an
// OpenRouter choice spends credit. Model names come from the provider: text
// only, never markup.

import type { CloudModelListing, ErrorCode } from '#lib/api/types.ts';

/** At most this many options are drawn; typing narrows the rest. */
export const MAX_OPTIONS = 80;

/** Only OpenRouter states which models are free, so only it gets the switch. */
export function hasFreeFilter(provider: string): boolean {
	return provider === 'openrouter';
}

/** The listings to offer: the "Free only" switch (OpenRouter only), then the
 * typed text against id and name, case-insensitive. Recommended first, then
 * by name. The typed text is the model field itself, so an exact match
 * (the current choice) does not hide the others. */
export function visibleModels(
	listings: readonly CloudModelListing[],
	options: { provider: string; query: string; freeOnly: boolean; recommended: string | null }
): CloudModelListing[] {
	const q = options.query.trim().toLowerCase();
	const exact = listings.some((l) => l.id.toLowerCase() === q);
	return listings
		.filter((l) => !(options.freeOnly && hasFreeFilter(options.provider)) || l.free)
		.filter((l) => q === '' || exact || l.id.toLowerCase().includes(q) || l.display_name.toLowerCase().includes(q))
		.sort((a, b) => {
			if (a.id === options.recommended) return -1;
			if (b.id === options.recommended) return 1;
			return a.display_name.localeCompare(b.display_name, 'en');
		});
}

function dollars(n: number): string {
	if (n === 0) return '$0';
	if (n < 0.01) return `$${n.toPrecision(2)}`;
	return `$${n.toFixed(2)}`;
}

/** "Free", "$0.15 in / $0.60 out per 1M tokens", or null when the provider
 * states no price (never "free" without evidence). */
export function priceLabel(l: CloudModelListing): string | null {
	if (l.free) return 'Free';
	const p = l.prompt_price_per_million;
	const c = l.completion_price_per_million;
	if (p === null && c === null) return null;
	const part = (n: number | null) => (n === null ? '?' : dollars(n));
	return `${part(p)} in / ${part(c)} out per 1M tokens`;
}

/** "65k context", or null. */
export function contextLabel(l: CloudModelListing): string | null {
	const n = l.context_length;
	if (n === null || n <= 0) return null;
	return n >= 1000 ? `${Math.round(n / 1000)}k context` : `${n} context`;
}

/** True when the chosen OpenRouter model charges credit: a listed model
 * that is not free, or, when it is not in the list, an id without `:free`
 * (OpenRouter's free variants all carry it). */
export function chargesCredit(provider: string, model: string, listings: readonly CloudModelListing[] | null): boolean {
	const id = model.trim();
	if (provider !== 'openrouter' || id === '') return false;
	const listed = listings?.find((l) => l.id === id);
	return listed ? !listed.free : !id.endsWith(':free');
}

/** Why the list did not load, in one short sentence. The provider's own
 * message can be long and technical, so it is never shown verbatim here. */
export function listErrorText(code: ErrorCode): string {
	switch (code) {
		case 'ai_key_missing':
			return 'No API key is stored for this provider.';
		case 'ai_key_rejected':
			return 'The provider refused the stored key.';
		case 'ai_consent_required':
			return 'The list loads from this address after you agree to use it.';
		case 'ai_endpoint_unreachable':
			return 'The provider could not be reached.';
		case 'ai_quota_exhausted':
		case 'ai_rate_limited':
			return 'The provider is not answering right now.';
		case 'invalid_input':
			return 'The endpoint address is not valid.';
		default:
			return 'The provider did not send a model list.';
	}
}
