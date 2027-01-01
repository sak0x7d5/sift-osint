import { describe, expect, it } from 'vitest';
import { addAnchor, knownLabel, suggestKnown, autoField, canonicalField, normalizeValue } from './anchors';

describe('anchors', () => {
	it('files fields under their canonical names', () => {
		expect(canonicalField('Real Name')).toBe('full_name');
		expect(canonicalField('role')).toBe('roles');
		expect(canonicalField('E-mail address')).toBe('e_mail_address');
		expect(canonicalField('email_address')).toBe('email');
		expect(canonicalField('...')).toBe('fact');
	});

	it('types an email or a URL with no field', () => {
		expect(autoField('ada@example.com')).toBe('email');
		expect(autoField('https://ada.example/me')).toBe('url');
		expect(autoField('www.ada.example')).toBe('url');
		expect(autoField('Zurich')).toBeNull();
		const added = addAnchor([], '', ' ada@example.com ');
		expect(added).toEqual({ anchors: [{ field: 'email', value: 'ada@example.com' }] });
		expect(addAnchor([], '', 'Zurich')).toHaveProperty('error');
	});

	it('refuses duplicates compared canonically', () => {
		const start = [{ field: 'email', value: 'Ada@Example.com' }];
		expect(addAnchor(start, 'mail', '@ada@example.com')).toHaveProperty('error');
		expect(addAnchor([{ field: 'url', value: 'https://www.ada.example/me/' }], 'website', 'ada.example/me')).toHaveProperty('error');
		expect(addAnchor([{ field: 'phone', value: '+41 44 123' }], 'telephone', '4144123')).toHaveProperty('error');
		expect(normalizeValue('location', '  Zürich   CH ')).toBe('zürich ch');
		const ok = addAnchor(start, 'location', 'Zurich');
		expect(ok).toEqual({ anchors: [...start, { field: 'location', value: 'Zurich' }] });
	});

	it('refuses what the engine would misread', () => {
		expect(addAnchor([], 'strong:email', 'a@b.c')).toHaveProperty('error');
		expect(addAnchor([], 'location', '[a, b]')).toHaveProperty('error');
		expect(addAnchor([], 'location', '   ')).toHaveProperty('error');
	});
});

describe('suggestKnown', () => {
	const page = (site_name: string, facts: Record<string, string[]> | null) => ({ site_name, facts });
	const pages = [
		page('A', { display_name: ['Mara Quill'], bio: ['likes owls'] }),
		page('B', { full_name: ['mara quill'], email: ['m.quill@example.org'], username: ['night_owl'] }),
		page('C', { display_name: ['Night_Owl'], location: ['Porto'] }),
		page('D', null)
	];

	it('offers what tells people apart, most sites first, never the username itself', () => {
		expect(suggestKnown(pages, ['night_owl'], [])).toEqual([
			{ field: 'full_name', value: 'Mara Quill', sites: 2 },
			{ field: 'email', value: 'm.quill@example.org', sites: 1 },
			{ field: 'location', value: 'Porto', sites: 1 }
		]);
	});

	it('leaves out what is already chosen, whatever its trust or spelling', () => {
		const chosen = [{ field: 'strong:email', value: 'M.Quill@example.org' }, { field: 'name', value: 'Mara Quill' }];
		expect(suggestKnown(pages, ['night_owl'], chosen).map((s) => s.field)).toEqual(['location']);
	});

	it('names a stored field for people', () => {
		expect(knownLabel('strong:email')).toBe('Email');
		expect(knownLabel('full_name')).toBe('Full name');
		expect(knownLabel('favourite_tea')).toBe('favourite tea');
	});
});
