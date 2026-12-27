// What the OPSEC strip says (TAURI_UI_DESIGN.md 11.2-7, TAURI_UI_PLAN.md 6.1):
// what leaves this PC, stated from `app_status` and the saved settings only.
// It states only what the app guarantees, and it says requests DO go to the
// scanned sites. Fast mode or a proxy changes the picture (caution); a cloud
// model sends profile text off the machine (danger).

import type { AppStatus, SettingsView } from '#lib/api/types.ts';

export type OpsecTone = 'ok' | 'caution' | 'danger';
/** One segment: plain text, then an optional emphasised value ("Model" + "127.0.0.1:8080"). */
export type OpsecItem = { text: string; value?: string; tone?: OpsecTone };
export type OpsecView = { tone: OpsecTone; items: OpsecItem[]; sentence: string };

/** "http://127.0.0.1:8080/v1" → "127.0.0.1:8080". Anything unparsable is shown as given. */
export function endpointHost(url: string): string {
	try {
		return new URL(url).host || url;
	} catch {
		return url;
	}
}

export function opsecView(status: AppStatus | null, settings: SettingsView | null): OpsecView {
	const cloud = status?.ai.is_cloud === true;
	const scan = settings?.values.scan;
	const fast = scan?.transport === 'http';
	const proxy = scan ? scan.proxy !== null && scan.proxy.trim() !== '' : null;

	const baseUrl = status?.ai.base_url ?? settings?.values.ai?.base_url;
	let model: string;
	if (!status && !settings) model = 'unknown';
	else if (status ? !status.ai.configured : settings?.values.ai === null) model = 'none';
	else model = baseUrl ? endpointHost(baseUrl) : 'set';

	const items: OpsecItem[] = [];
	items.push(cloud ? { text: 'Cloud model', tone: 'danger' } : { text: 'Local only' });
	items.push({ text: cloud ? 'Profile text goes to the model provider' : 'Profile data stays on this PC' });
	// The start-up check for a new version is the one request nobody pressed a button for.
	const sites = settings?.values.update?.check_on_startup === true ? 'scanned sites and GitHub (new versions)' : 'scanned sites';
	items.push({ text: proxy ? `Requests go to ${sites} through your proxy` : `Requests go only to ${sites}` });
	if (fast) items.push({ text: 'Fast mode · no browser', tone: 'caution' });
	items.push({ text: 'Model', value: model, ...(cloud ? { tone: 'danger' as const } : {}) });
	items.push({
		text: 'Proxy',
		value: proxy === null ? 'unknown' : proxy ? 'set' : 'none',
		...(proxy ? { tone: 'caution' as const } : {})
	});

	const tone: OpsecTone = cloud ? 'danger' : fast || proxy ? 'caution' : 'ok';
	const sentence = items.map((i) => (i.value ? `${i.text} ${i.value}` : i.text)).join(', ');
	return { tone, items, sentence };
}
