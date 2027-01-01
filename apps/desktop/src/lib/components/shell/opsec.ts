// The privacy line above every screen. It is there only when something sends
// more off this PC, or finds less, than usual: a cloud model, a proxy, fast
// mode. Nothing to say means no line.

import type { AppStatus, SettingsView } from '#lib/api/types.ts';

export type OpsecTone = 'caution' | 'danger';
export type OpsecView = { tone: OpsecTone; items: string[] };

/** "http://127.0.0.1:8080/v1" → "127.0.0.1:8080". Anything unparsable is shown as given. */
export function endpointHost(url: string): string {
	try {
		return new URL(url).host || url;
	} catch {
		return url;
	}
}

export function opsecView(status: AppStatus | null, settings: SettingsView | null): OpsecView | null {
	const cloud = status?.ai.is_cloud === true;
	const scan = settings?.values.scan;
	const items: string[] = [];
	if (cloud) {
		const url = status.ai.base_url ?? settings?.values.ai?.base_url;
		items.push(`Page text goes to ${url ? endpointHost(url) : 'the cloud provider'}`);
	}
	if (scan?.transport === 'http') items.push('Fast mode: can miss accounts');
	if (scan?.proxy?.trim()) items.push('Proxy on');
	// Settings name no proxy, but the environment or Windows does: requests use it.
	else if (scan && typeof status?.system_proxy === 'string') items.push('System proxy on');
	return items.length === 0 ? null : { tone: cloud ? 'danger' : 'caution', items };
}
