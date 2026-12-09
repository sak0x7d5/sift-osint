// The shared-facts read (`shared_facts`), once per caller visit. A small
// loader module so the Library entry and the Connections screen read it the
// same way and screens stay presentational.

import { sharedFacts } from '#lib/api/client.ts';
import type { AppError, SharedFact } from '#lib/api/types.ts';

export class SharedFactsLoad {
	/** null until the first answer arrives. */
	facts: SharedFact[] | null = $state.raw(null);
	error: AppError | null = $state(null);
	loading = $state(false);

	async load(): Promise<void> {
		this.loading = true;
		try {
			this.facts = await sharedFacts();
			this.error = null;
		} catch (error) {
			this.error = error as AppError;
		} finally {
			this.loading = false;
		}
	}
}
