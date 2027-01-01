import { describe, expect, it } from 'vitest';
import type { AppStatus, SettingsView } from '#lib/api/types.ts';
import { endpointHost, opsecView } from './opsec';

// Only the fields the strip reads; the rest of each shape does not matter here.
const status = (ai: Partial<AppStatus['ai']> = {}) =>
	({ ai: { configured: true, base_url: 'http://127.0.0.1:8080/v1', base_url_from_env: false, is_cloud: false, ...ai } }) as unknown as AppStatus;
const settings = (scan: { transport?: string; proxy?: string | null } = {}) =>
	({ values: { ai: null, scan: { transport: 'auto', proxy: null, ...scan } } }) as unknown as SettingsView;

describe('opsecView', () => {
	it('says nothing when all is as usual, or not known yet', () => {
		expect(opsecView(status(), settings())).toBeNull();
		expect(opsecView(status({ configured: false, base_url: undefined }), settings())).toBeNull();
		expect(opsecView(null, null)).toBeNull();
	});

	it('warns about fast mode and a proxy', () => {
		expect(opsecView(status(), settings({ transport: 'http' }))).toEqual({ tone: 'caution', items: ['Fast mode: can miss accounts'] });
		expect(opsecView(status(), settings({ proxy: 'http://127.0.0.1:3128' }))).toEqual({ tone: 'caution', items: ['Proxy on'] });
		expect(opsecView(status(), settings({ proxy: ' ' }))).toBeNull();
	});

	it('names the system proxy when Settings set none', () => {
		const sys = { ...status(), system_proxy: 'http://proxy.corp:3128' } as AppStatus;
		expect(opsecView(sys, settings())).toEqual({ tone: 'caution', items: ['System proxy on'] });
		// A proxy in Settings replaces the system one.
		expect(opsecView(sys, settings({ proxy: 'socks5://127.0.0.1:9050' }))?.items).toEqual(['Proxy on']);
	});

	it('says first, and in red, where page text goes with a cloud model', () => {
		const v = opsecView(status({ is_cloud: true, base_url: 'https://api.example.com/v1' }), settings({ transport: 'http' }));
		expect(v).toEqual({ tone: 'danger', items: ['Page text goes to api.example.com', 'Fast mode: can miss accounts'] });
		expect(opsecView(status({ is_cloud: true, base_url: undefined }), null)?.items).toEqual(['Page text goes to the cloud provider']);
	});

	it('shows an unparsable endpoint as given', () => {
		expect(endpointHost('not a url')).toBe('not a url');
	});
});
