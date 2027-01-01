// One internal status type for the whole window. Stored records spell status
// the database's way ("Claimed", "WAF"); live events spell it lower-case
// ("claimed", "waf"). This is the only place that knows both, so the two
// spellings cannot drift apart screen by screen.
//
// Labels, glyphs and the fixed counter order are carried from the terminal UI
// (sift_osint/tui/theme.py): absent reads "not there", inconclusive "unclear", blocked is never
// merged with inconclusive. Status is never colour alone: icon + word always.

export type StatusKind = 'found' | 'absent' | 'inconclusive' | 'blocked' | 'rejected';

/** Fixed order of the five counters / filters. */
export const STATUS_ORDER: readonly StatusKind[] = [
	'found',
	'absent',
	'inconclusive',
	'blocked',
	'rejected'
] as const;

export const STATUS_META: Record<StatusKind, { glyph: string; word: string; description: string }> = {
	found: { glyph: '●', word: 'found', description: 'The account exists on this site.' },
	absent: { glyph: '·', word: 'not there', description: 'The site says no such account.' },
	inconclusive: {
		glyph: '?',
		word: 'unclear',
		description: 'No usable answer (timeout, error, unclear page). Not the same as not there.'
	},
	blocked: { glyph: '▲', word: 'blocked', description: 'Bot protection refused the check.' },
	rejected: {
		glyph: '✕',
		word: 'rejected',
		description: "The username does not fit this site's username rule."
	}
};

/** Map either spelling to the internal kind. Unknown spellings are
 * inconclusive: the honest reading of "we cannot tell". */
export function statusKind(raw: string | null | undefined): StatusKind {
	switch ((raw ?? '').toLowerCase()) {
		case 'claimed':
			return 'found';
		case 'available':
			return 'absent';
		case 'waf':
			return 'blocked';
		case 'illegal':
			return 'rejected';
		default:
			return 'inconclusive';
	}
}

/** The "fast check" tag: transport "http" only (transport is an open string). */
export function isNoBrowser(transport: string | null | undefined): boolean {
	return transport === 'http';
}
