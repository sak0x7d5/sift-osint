<!--
	The model picker (TAURI_UI_DESIGN.md 7.6, plan 3.7): a short table of the
	models the server offers (a handful, so a plain table, not the virtual
	one). First row is always "Change models folder…". Columns: choose, model,
	size, quant, context, in memory ("loaded"). A model that cannot turn
	thinking off carries "allowed, slower"; it is never refused. Model names
	come from the server: text only.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import type { AiDiscovery } from '#lib/api/types.ts';
	import { bytesLabel } from '#lib/settings.ts';
	import { uniquePrefix } from '#lib/dom.ts';

	type Model = AiDiscovery['models'][number];
	type Props = {
		models: readonly Model[];
		selected: string | null;
		onChoose: (id: string) => void;
		onChangeFolder: () => void;
		changeFolderDisabled?: boolean;
	};

	let { models, selected, onChoose, onChangeFolder, changeFolderDisabled = false }: Props = $props();
	const name = uniquePrefix('model');
	const ctx = (n: number | null) => (n === null ? '—' : n.toLocaleString('en-US'));
</script>

<div class="wrap">
	<table class="pick">
		<caption class="visually-hidden">Models offered by the server</caption>
		<thead>
			<tr>
				<th scope="col"><span class="visually-hidden">Choose</span></th>
				<th scope="col">Model</th>
				<th scope="col" class="r">Size</th>
				<th scope="col">Quant</th>
				<th scope="col" class="r">Context</th>
				<th scope="col">In memory</th>
			</tr>
		</thead>
		<tbody>
			<tr class="chg">
				<td colspan="6"
					><button type="button" class="ghost" disabled={changeFolderDisabled} onclick={onChangeFolder}
						><Icon name="folder" />Change models folder…</button
					></td
				>
			</tr>
			{#each models as model (model.id)}
				<tr class:sel={model.id === selected}>
					<td
						><input
							type="radio"
							{name}
							value={model.id}
							checked={model.id === selected}
							aria-label={`Choose ${model.id}`}
							onchange={() => onChoose(model.id)}
						/></td
					>
					<td class="nm">
						<span class="mname">
							<span class="mono wrap-anywhere">{model.id}</span>
							{#if model.can_disable_thinking === false}<Tag variant="caution"
									><Icon name="alert-triangle" />can't turn thinking off — allowed, slower</Tag
								>{/if}
						</span>
					</td>
					<td class="r num mono">{model.size_bytes === null ? '—' : bytesLabel(model.size_bytes)}</td>
					<td class="mono">{model.quant ?? '—'}</td>
					<td class="r num mono">{ctx(model.context_length)}</td>
					<td>
						{#if model.loaded}<span class="st" data-kind="found"><Icon name="found" /><span>loaded</span></span>{:else}<span
								class="none">—</span
							>{/if}
					</td>
				</tr>
			{/each}
		</tbody>
	</table>
</div>

<style>
	.wrap {
		overflow-x: auto;
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.pick {
		width: 100%;
		border-collapse: collapse;
		font-size: var(--t-cell);
	}
	th {
		background: var(--raise-2);
		color: var(--ink-2);
		font: 500 var(--t-label) / 1 var(--font-mono);
		letter-spacing: var(--track-label);
		text-transform: uppercase;
		text-align: left;
		height: 2rem;
		padding: 0 var(--s-3);
		border-bottom: 1px solid var(--line);
		white-space: nowrap;
	}
	td {
		padding: var(--s-1) var(--s-3);
		height: var(--row-h);
		border-bottom: 1px solid color-mix(in srgb, var(--line) 60%, transparent);
		vertical-align: middle;
	}
	.r {
		text-align: right;
	}
	.nm {
		min-width: 14rem;
	}
	.mname {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 0.25rem;
		padding: 0.35rem 0;
	}
	.chg td {
		background: var(--raise-1);
	}
	.chg button {
		width: 100%;
		justify-content: flex-start;
	}
	tr.sel td {
		background: var(--tint-accent);
	}
	input[type='radio'] {
		accent-color: var(--primary);
		width: 1rem;
		height: 1rem;
		margin: 0;
	}
	.st {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
	}
	.none {
		color: var(--ink-2);
	}
</style>
