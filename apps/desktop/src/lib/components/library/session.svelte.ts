// Library state that lasts for this session only (in memory, never stored):
// the dismissed "found your existing data" notice and the chosen sort.

import type { CaseSort } from '#lib/library.ts';

export const librarySession = $state<{ legacyDismissed: boolean; sort: CaseSort }>({
	legacyDismissed: false,
	sort: 'scanned'
});
