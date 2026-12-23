import { describe, expect, it } from 'vitest';
import bootCss from '../../../static/boot.css?raw';
import bootJs from '../../../static/theme-boot.js?raw';
import designTokens from '../design/tokens.css?raw';
import { THEMES, resolveTheme } from './index';

const tokenFiles = import.meta.glob('./*.css', { query: '?raw', import: 'default', eager: true }) as Record<
	string,
	string
>;

function tokens(name: string): Record<string, string> {
	const css = tokenFiles[`./${name}.css`];
	if (!css) throw new Error(`no token file for ${name}`);
	const out: Record<string, string> = {};
	for (const match of css.matchAll(/--([a-z-]+):\s*(#[0-9a-fA-F]{6})/g)) out[match[1] as string] = (match[2] as string).toLowerCase();
	return out;
}

// WCAG 2.x relative luminance and contrast ratio.
function luminance(hex: string): number {
	const [r, g, b] = [1, 3, 5].map((i) => {
		const c = parseInt(hex.slice(i, i + 2), 16) / 255;
		return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
	}) as [number, number, number];
	return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
// `color-mix(in srgb, a p%, b)`: per channel, in gamma-encoded sRGB (what
// `in srgb` means), rounded to whole channel values (off by < 0.02 in ratio).
function mix(a: string, b: string, p: number): string {
	const ch = (h: string, i: number) => parseInt(h.slice(i, i + 2), 16);
	return (
		'#' +
		[1, 3, 5]
			.map((i) => Math.round(ch(a, i) * p + ch(b, i) * (1 - p)))
			.map((v) => v.toString(16).padStart(2, '0'))
			.join('')
	);
}
/** The theme's --ink-2-mix (percent), declared in its own file. */
function ink2Mix(name: string): number {
	const m = tokenFiles[`./${name}.css`]?.match(/--ink-2-mix:\s*(\d+(?:\.\d+)?)%/);
	if (!m) throw new Error(`${name} declares no --ink-2-mix`);
	return Number(m[1]) / 100;
}
function contrast(a: string, b: string): number {
	const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
	return (hi + 0.05) / (lo + 0.05);
}

// Measured shortfalls in the inherited palettes, kept visible rather than
// silently "fixed": the values are the published schemes' own (Textual's
// theme.py), and changing them is a design decision for the owner. The test
// fails if one gets worse or a new one appears. Value = the measured floor.
// Measured 2026-11-16:
//   solarized-light fg/surface 4.39 (base01 #586e75 on base2 #eee8d5)
//   solarized-light found      2.61 (green #859900 on base2 #eee8d5)
// Measured 2026-11-21 (derived tokens, src/lib/design/tokens.css):
//   solarized-light ink-2      3.46 at --ink-2-mix 88%. Its --fg is only 4.39:1
//     on --surface, so no mix can reach 4.5; 88% keeps ink-2 visibly quieter
//     than ink-1. Fixing it means changing the palette (owner's call).
const KNOWN_SHORTFALLS: Record<string, number> = {
	'solarized-light fg/surface': 4.39,
	'solarized-light found': 2.61,
	'solarized-light ink-2': 3.46
};

describe('themes', () => {
	it('has exactly the ten token files, named as the settings choices', () => {
		expect(Object.keys(tokenFiles).map((p) => p.slice(2, -4)).sort()).toEqual([...THEMES].sort());
		for (const name of THEMES) expect(tokenFiles[`./${name}.css`]).toContain(`[data-theme='${name}']`);
	});

	it('every theme defines every token', () => {
		const required = ['bg', 'surface', 'panel', 'rule', 'fg', 'primary', 'on-primary', 'secondary', 'accent', 'success', 'warning', 'error', 'selection'];
		for (const name of THEMES) expect(Object.keys(tokens(name)).sort()).toEqual([...required].sort());
	});

	it('falls back to sift for unknown names and maps legacy sherlock to sift', () => {
		expect(resolveTheme('sherlock')).toBe('sift');
		expect(resolveTheme('no-such-theme')).toBe('sift');
		expect(resolveTheme(42)).toBe('sift');
		expect(resolveTheme(undefined)).toBe('sift');
		expect(resolveTheme('nord')).toBe('nord');
	});

	it('static/boot.css paints the same background and text colour as the tokens', () => {
		for (const name of THEMES) {
			const t = tokens(name);
			const rule = new RegExp(`html\\[data-theme='${name}'\\]\\s*\\{\\s*background:\\s*(#[0-9a-fA-F]{6});\\s*color:\\s*(#[0-9a-fA-F]{6});`);
			const m = bootCss.match(rule);
			expect(m, `boot.css has no rule for ${name}`).not.toBeNull();
			expect(m?.[1]?.toLowerCase()).toBe(t.bg);
			expect(m?.[2]?.toLowerCase()).toBe(t.fg);
		}
	});

	it('the derived layer is declared on every [data-theme], and maps the roles the contrast test assumes', () => {
		// Declared on `:root, [data-theme]` so a nested theme preview gets its own derived colours.
		expect(designTokens).toMatch(/:root,\s*\[data-theme\]\s*\{/);
		expect(designTokens).toContain('--ink-2: color-mix(in srgb, var(--fg) var(--ink-2-mix, 66%), var(--bg));');
		expect(designTokens).toContain('--st-blocked: var(--error);');
		expect(designTokens).toMatch(/\[data-theme='nord'\]\s*\{[^}]*--st-blocked: var\(--warning\);/);
		expect(designTokens).toContain('--st-absent: var(--ink-2);');
		expect(designTokens).toContain('--st-rejected: var(--ink-2);');
		// Theme files use the bare attribute selector, never :root[data-theme=...].
		for (const name of THEMES) expect(tokenFiles[`./${name}.css`]).not.toContain(':root[data-theme');
	});

	it('static/theme-boot.js knows the same ten names', () => {
		for (const name of THEMES) expect(bootJs).toContain(`'${name}'`);
	});

	// WCAG contrast, computed from the token values (not a rendered window).
	// Body text (--ink-1 = fg, and the derived --ink-2) must reach 4.5:1; every
	// status colour (--st-*) must reach 3:1 against the surface it sits on (they
	// are always paired with an icon and a word, so colour is never the only
	// signal). --ink-3 is not checked: it is only for disabled text and decoration.
	it('meets minimum contrast for text and status colours', () => {
		const report: string[] = [];
		const failures: string[] = [];
		const check = (label: string, value: number, min: number) => {
			if (value < min && !(label in KNOWN_SHORTFALLS)) failures.push(`${label} ${value.toFixed(2)} < ${min}`);
			if (label in KNOWN_SHORTFALLS) expect(value, `${label} got worse`).toBeGreaterThanOrEqual(KNOWN_SHORTFALLS[label] as number);
		};
		for (const name of THEMES) {
			const t = tokens(name) as Record<string, string>;
			// The derived tokens, computed the way tokens.css declares them.
			const ink2 = mix(t.fg as string, t.bg as string, ink2Mix(name));
			// nord keeps blocked = warning (its error is 2.46:1); tokens.css says so.
			const blocked = name === 'nord' ? (t.warning as string) : (t.error as string);
			const row = {
				fg_bg: contrast(t.fg as string, t.bg as string),
				fg_surface: contrast(t.fg as string, t.surface as string),
				success: contrast(t.success as string, t.surface as string),
				warning: contrast(t.warning as string, t.surface as string),
				error: contrast(t.error as string, t.surface as string),
				primary_btn: contrast(t['on-primary'] as string, t.primary as string),
				ink2: contrast(ink2, t.surface as string),
				blocked: contrast(blocked, t.surface as string)
			};
			report.push(
				`${name.padEnd(17)} ${Object.entries(row)
					.map(([k, v]) => `${k}=${v.toFixed(2)}`)
					.join(' ')}`
			);
			check(`${name} fg/bg`, row.fg_bg, 4.5);
			check(`${name} fg/surface`, row.fg_surface, 4.5);
			check(`${name} found`, row.success, 3);
			check(`${name} inconclusive/blocked`, row.warning, 3);
			check(`${name} ink-2`, row.ink2, 4.5);
			check(`${name} blocked`, row.blocked, 3);
			check(`${name} absent/rejected`, row.ink2, 3);
		}
		console.log(`contrast report (WCAG ratio)\n${report.join('\n')}`);
		expect(failures).toEqual([]);
	});

	// The Scan screen's squares are shapes that carry a state, so each must
	// reach 3:1 on the surface (WCAG 1.4.11). The softened colours are the
	// theme's, mixed toward --surface: tokens.css has the default mixes, a
	// theme file may set its own. Solarized Light's --primary is itself just
	// under 3:1, so a square being checked is too; its name is on the board.
	it('the site squares reach 3:1 in every theme', () => {
		const PRIMARY_FLOOR: Record<string, number> = { 'solarized-light': 2.9 };
		const failures: string[] = [];
		for (const name of THEMES) {
			const t = tokens(name) as Record<string, string>;
			const share = (kind: string) => {
				const own = tokenFiles[`./${name}.css`]?.match(new RegExp(`--sq-${kind}-mix:\\s*(\\d+)%`));
				const usual = designTokens.match(new RegExp(`var\\(--sq-${kind}-mix, (\\d+)%\\)`));
				return Number((own ?? usual)?.[1]) / 100;
			};
			const colours: Record<string, string> = {
				unclear: t.warning as string,
				blocked: (name === 'nord' ? t.warning : t.error) as string,
				again: t.primary as string
			};
			for (const [kind, colour] of Object.entries(colours)) {
				const ratio = contrast(mix(colour, t.surface as string, share(kind)), t.surface as string);
				const min = colour === t.primary ? (PRIMARY_FLOOR[name] ?? 3) : 3;
				if (!(ratio >= min)) failures.push(`${name} ${kind} ${ratio.toFixed(2)} < ${min}`);
			}
		}
		expect(failures).toEqual([]);
	});
});
