<!--
  What the user corrected in this profile: one line with the count that opens
  the list, each correction with its way back. Nothing is shown when there is
  none. Values and site names are data: text only.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import { stateLabel, correctionCount } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import { plural } from '#lib/format.ts';
	import { levelLabel } from '#lib/levels.ts';
	import { fieldLabel } from '#lib/library.ts';
	import { sourceName } from '#lib/profile.ts';

	let { corrector }: { corrector: Corrector } = $props();

	const prefix = uniquePrefix('corrections');
	let open = $state(false);
	const all = $derived(corrector.corrections);
	const count = $derived(correctionCount(all));
</script>

{#if count > 0}
	<div class="mine" data-testid="corrections">
		<button type="button" class="ghost sm" aria-expanded={open} aria-controls={domId(prefix, 0)} onclick={() => (open = !open)}
			><Icon name="user" />{plural(count, 'correction')} by you<Icon name={open ? 'chevron-up' : 'chevron-down'} /></button
		>
		{#if open}
			<ul id={domId(prefix, 0)}>
				{#each all.accounts as account (sourceName(account))}
					{@const { automatic } = corrector.verdictOf(account)}
					<li>
						<span class="what wrap-anywhere"
							><b>{sourceName(account)}</b> marked {stateLabel(account.state)}<span class="was"
								>{automatic ? `, was ${stateLabel(automatic)}` : ''}</span
							></span
						>
						<button type="button" class="sm" onclick={() => void corrector.mark(account, null)}><Icon name="rotate-ccw" />Undo</button>
					</li>
				{/each}
				{#each all.levels as fact (`${fact.field}\u0000${fact.value}`)}
					<li>
						<span class="what wrap-anywhere"
							><b>{fieldLabel(fact.field)}</b> marked {levelLabel(fact.level)}: <span class="clamp">{fact.value}</span></span
						>
						<button type="button" class="sm" onclick={() => void corrector.clearLevel(fact)}><Icon name="rotate-ccw" />Undo</button>
					</li>
				{/each}
				{#each all.removed as fact (`${fact.field}\u0000${fact.value}`)}
					<li>
						<span class="what wrap-anywhere"
							><b>{fieldLabel(fact.field)}</b> marked Wrong: <span class="clamp">{fact.value}</span></span
						>
						<button type="button" class="sm" onclick={() => void corrector.restore(fact)}><Icon name="rotate-ccw" />Put back</button>
					</li>
				{/each}
			</ul>
		{/if}
	</div>
{/if}

<style>
	.mine {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--s-2);
	}
	ul {
		align-self: stretch;
		list-style: none;
		margin: 0;
		padding: var(--s-1) var(--s-4);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	li {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
		padding: var(--s-2) 0;
	}
	li + li {
		border-top: 1px solid var(--line);
	}
	.what {
		min-width: 0;
		color: var(--ink-1);
	}
	.was {
		color: var(--ink-2);
	}
	b {
		font-weight: 600;
	}
	button {
		flex: none;
	}
</style>
