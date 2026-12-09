// The model the cloud picker suggests, per hosted provider: a short list in
// order of preference. The FIRST id here that the provider's live list
// actually contains gets the "Recommended" badge (and is filled in when the
// model field is empty). An id that is not in the live list is skipped, never
// assumed to exist -- so a stale entry costs a suggestion, not a broken run.
//
// REVIEW THIS LIST when providers change their models (they rename, retire
// and add them every few months). Last reviewed 2026-12. What makes a good
// entry: cheap or free, fast, follows a JSON schema well, and reads ordinary
// web pages. Pass 1 sends a schema in `response_format`, so for OpenRouter
// the free models that state structured-output support come first.

import type { CloudModelListing } from '#lib/api/types.ts';

export const RECOMMENDED_MODELS: Readonly<Record<string, readonly string[]>> = {
	openrouter: [
		'meta-llama/llama-3.3-70b-instruct:free',
		'mistralai/mistral-small-3.2-24b-instruct:free',
		'google/gemma-3-27b-it:free',
		'qwen/qwen3-235b-a22b:free',
		'deepseek/deepseek-chat-v3-0324:free'
	],
	gemini: ['gemini-2.5-flash', 'gemini-2.5-flash-lite', 'gemini-2.0-flash'],
	openai: ['gpt-4.1-mini', 'gpt-4o-mini', 'gpt-4.1-nano'],
	groq: ['llama-3.3-70b-versatile', 'openai/gpt-oss-20b', 'llama-3.1-8b-instant'],
	anthropic: ['claude-haiku-4-5', 'claude-haiku-4-5-20251001', 'claude-3-5-haiku-latest', 'claude-3-5-haiku-20241022'],
	// Whatever the user runs: nothing to suggest.
	openai_compatible: []
};

/** The id to badge "Recommended", or null. Only ever an id present in
 * `listings`. On OpenRouter a curated FREE model that states structured
 * output wins over one that does not; then any curated free one. */
export function recommendedModel(provider: string, listings: readonly CloudModelListing[] | null): string | null {
	if (!listings || listings.length === 0) return null;
	const byId = new Map(listings.map((l) => [l.id, l]));
	const present = (RECOMMENDED_MODELS[provider] ?? []).flatMap((id) => {
		const found = byId.get(id);
		return found ? [found] : [];
	});
	if (provider === 'openrouter') {
		const free = present.filter((l) => l.free);
		return (free.find((l) => l.structured_output === true) ?? free[0])?.id ?? null;
	}
	return present[0]?.id ?? null;
}
