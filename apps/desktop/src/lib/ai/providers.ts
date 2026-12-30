// The hosted AI providers the engine knows (sift-ai `CLOUD_PRESETS`), as the
// window needs them: the id the config stores, a name for people, the
// endpoint setup offers, and whether a key is required. The engine decides
// everything else (pacing, schema strictness, the key's account).

export type CloudProvider = {
	id: string;
	label: string;
	/** What setup offers; the user may change it. null = they must give one. */
	defaultBaseUrl: string | null;
	keyRequired: boolean;
	/** The provider's own page where a key is made. null = no such page. */
	keyPage: string | null;
};

export const CLOUD_PROVIDERS: readonly CloudProvider[] = [
	{ id: 'gemini', label: 'Google Gemini', defaultBaseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai', keyRequired: true, keyPage: 'https://aistudio.google.com/apikey' },
	{ id: 'openai', label: 'OpenAI', defaultBaseUrl: 'https://api.openai.com/v1', keyRequired: true, keyPage: 'https://platform.openai.com/api-keys' },
	{ id: 'openrouter', label: 'OpenRouter', defaultBaseUrl: 'https://openrouter.ai/api/v1', keyRequired: true, keyPage: 'https://openrouter.ai/settings/keys' },
	{ id: 'groq', label: 'Groq', defaultBaseUrl: 'https://api.groq.com/openai/v1', keyRequired: true, keyPage: 'https://console.groq.com/keys' },
	{ id: 'anthropic', label: 'Anthropic', defaultBaseUrl: 'https://api.anthropic.com/v1', keyRequired: true, keyPage: 'https://platform.claude.com/settings/keys' },
	{ id: 'openai_compatible', label: 'OpenAI-compatible service', defaultBaseUrl: null, keyRequired: false, keyPage: null }
];

export function cloudProvider(id: string | null | undefined): CloudProvider | undefined {
	return CLOUD_PROVIDERS.find((p) => p.id === id);
}

/** The provider's name for people; an unknown id is shown as written. */
export function providerLabel(id: string): string {
	return cloudProvider(id)?.label ?? id;
}

/** The host page text would go to, for the consent sentence. Never throws:
 * an unparsable URL is shown as typed. */
export function endpointHost(baseUrl: string): string {
	try {
		return new URL(baseUrl).host || baseUrl;
	} catch {
		return baseUrl;
	}
}

/** The model key stored extractions carry (`ai_extraction_model`): the
 * bare model locally, `provider:model` for a hosted one (sift-ai
 * `cloud_model_key`, which also drops Gemini's `models/` prefix). */
export function configuredModelKey(
	ai: { configured: boolean; is_cloud: boolean; provider?: string; model?: string } | undefined | null
): string | undefined {
	if (!ai?.configured || !ai.model) return undefined;
	if (!ai.is_cloud || !ai.provider) return ai.model;
	const bare = ai.model.trim().replace(/^models\//, '');
	return `${ai.provider}:${bare}`;
}

/** The exact consent sentence (TAURI_UI_DESIGN / stage-2 brief). */
export function consentSentence(provider: string, baseUrl: string): string {
	return `Profile content from scanned pages will be sent to ${providerLabel(provider)} (${endpointHost(baseUrl)}).`;
}
