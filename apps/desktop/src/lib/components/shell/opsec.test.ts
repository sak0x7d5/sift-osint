import { describe, expect, it } from 'vitest';
import type { AppStatus, SettingsView } from '#lib/api/types.ts';
import { endpointHost, opsecView } from './opsec';

// Only the fields the strip reads; the rest of each shape does not matter here.
const status = (ai: Partial<AppStatus['ai']> = {}) =>
	({ ai: { configured: true, base_url: 'http://127.0.0.1:8080/v1', base_url_from_env: false, is_cloud: false, ...ai } }) as unknown as AppStatus;
const settings = (scan: { transport?: string; proxy?: string | null } = {}) =>
	({ values: { ai: null, scan: { transport: 'auto', proxy: null, ...scan } } }) as unknown as SettingsView;

const text = (v: ReturnType<typeof opsecView>) => v.items.map((i) => (i.value ? `${i.text} ${i.value}` : i.text));

describe('opsecView', () => {
	it('says local only, the model host and no proxy by default', () => {
		const v = opsecView(status(), settings());
		expect(v.tone).toBe('ok');
		expect(text(v)).toEqual([
			'Local only',
			'Profile data stays on this PC',
			'Requests go only to scanned sites',
			'Model 127.0.0.1:8080',
			'Proxy none'
		]);
	});

	it('says model none when no model is set up', () => {
		expect(text(opsecView(status({ configured: false, base_url: undefined }), settings()))).toContain('Model none');
	});

	it('turns caution for fast mode or a proxy', () => {
		const fast = opsecView(status(), settings({ transport: 'http' }));
		expect(fast.tone).toBe('caution');
		expect(text(fast)).toContain('Fast mode · no browser');
		const proxied = opsecView(status(), settings({ proxy: 'http://127.0.0.1:3128' }));
		expect(proxied.tone).toBe('caution');
		expect(text(proxied)).toContain('Proxy set');
		expect(text(proxied)).toContain('Requests go to scanned sites through your proxy');
	});

	it('names GitHub while the start-up check for new versions is on', () => {
		const on = { values: { ...settings().values, update: { check_on_startup: true } } } as SettingsView;
		expect(text(opsecView(status(), on))).toContain('Requests go only to scanned sites and GitHub (new versions)');
	});

	it('names the system proxy when Settings set none', () => {
		const sys = { ...status(), system_proxy: 'http://proxy.corp:3128' } as AppStatus;
		const v = opsecView(sys, settings());
		expect(v.tone).toBe('caution');
		expect(text(v)).toContain('Requests go to scanned sites through the system proxy');
		expect(text(v)).toContain('Proxy system');
		const on = { values: { ...settings().values, update: { check_on_startup: true } } } as SettingsView;
		expect(text(opsecView(sys, on))).toContain('Requests go to scanned sites and GitHub (new versions) through the system proxy');
		// A proxy in Settings replaces the system one.
		expect(text(opsecView(sys, settings({ proxy: 'socks5://127.0.0.1:9050' })))).toContain('Proxy set');
	});

	it('turns danger for a cloud model and stops saying profile data stays here', () => {
		const v = opsecView(status({ is_cloud: true, base_url: 'https://api.example.com/v1' }), settings({ transport: 'http' }));
		expect(v.tone).toBe('danger');
		expect(text(v)).not.toContain('Profile data stays on this PC');
		expect(text(v)).toContain('Model api.example.com');
	});

	it('says unknown rather than guessing when nothing is loaded', () => {
		const v = opsecView(null, null);
		expect(text(v)).toContain('Model unknown');
		expect(text(v)).toContain('Proxy unknown');
	});

	it('shows an unparsable endpoint as given', () => {
		expect(endpointHost('not a url')).toBe('not a url');
	});
});
