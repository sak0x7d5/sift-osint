import { describe, expect, it } from 'vitest';
import { addAnchor, autoField, canonicalField, normalizeValue } from './anchors';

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
