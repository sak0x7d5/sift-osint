<!--
  Record > Evidence: what the model read from each found site. The list is
  ranked (most facts first, analysed before never analysed, then name) and
  its first site is selected on arrival; the detail beside it shows the
  model, the scan time, the contract, FACTS and REASONING. Everything here is
  model output: plain text only. A fact that is an http(s) address gets an
  explicit Open button (full address shown, never an auto-link).

  The list is a listbox (one Tab stop, arrows move, selection follows).
  Found accounts number in the tens, so it is not virtualised.

  With a `corrector` this is where accounts are gone through one by one: T, U
  and N say whose the selected account is, A goes back to the automatic
  decision, and each fact can be removed and put back.
-->
<script lang="ts">
	import Callout from '../ui/Callout.svelte';
	import EmptyState from '../ui/EmptyState.svelte';
	import KvLine, { type KvItem } from '../ui/KvLine.svelte';
	import Skeleton from '../ui/Skeleton.svelte';
	import Tag from '../ui/Tag.svelte';
	import ExternalLink from '../ExternalLink.svelte';
	import AccountVerdict from '../record/AccountVerdict.svelte';
	import DisabledAction from '../record/DisabledAction.svelte';
	import VerdictMark from '../record/VerdictMark.svelte';
	import { REASONS } from '../record/actions.ts';
	import Icon from '#lib/icons/Icon.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';
	import type { AppError, SiteExtraction } from '#lib/api/types.ts';
	import { ACCOUNT_STATES, AUTOMATIC_KEY } from '#lib/corrections.ts';
	import type { Corrector } from '#lib/corrector.svelte.ts';
	import { plural } from '#lib/format.ts';
	import { looksLikeUrl, sourceName } from '#lib/profile.ts';
	import {
		extractionSummary,
		fieldLabel,
		isTyping,
		otherModelCount,
		reasoningClauses,
		sortExtractions,
		type KnownRecord
	} from '#lib/library.ts';

	let {
		record,
		extractions,
		error = null,
		configuredModel,
		onRetry,
		corrector
	}: {
		record: KnownRecord;
		/** null while loading. */
		extractions: readonly SiteExtraction[] | null;
		error?: AppError | null;
		configuredModel?: string | undefined;
		onRetry?: () => void;
		corrector?: Corrector;
	} = $props();

	const prefix = uniquePrefix('evidence');
	const sorted = $derived(extractions ? sortExtractions(extractions) : []);
	const summary = $derived(extractionSummary(extractions ?? []));
	const others = $derived(otherModelCount(record.extraction_models, configuredModel));
	const otherModels = $derived(
		configuredModel
			? record.extraction_models.filter((m) => m.model !== null && m.model !== configuredModel).map((m) => m.model ?? '')
			: []
	);

	let selectedId: number | null = $state(null);
	const index = $derived(Math.max(0, sorted.findIndex((e) => e.site_id === selectedId)));
	const selected = $derived(sorted[index] ?? null);
	let list: HTMLUListElement | undefined = $state();

	// "With facts" is the Evidence tab's own count ([53]); every number once
	// per screen, so the summary carries only what the tab does not.
	const kv: KvItem[] = $derived([
		{ key: 'Empty', value: summary.empty },
		{ key: 'Never', value: summary.never }
	]);

	function select(i: number) {
		const row = sorted[Math.max(0, Math.min(sorted.length - 1, i))];
		if (!row) return;
		selectedId = row.site_id;
		list?.querySelector(`[data-index="${Math.max(0, Math.min(sorted.length - 1, i))}"]`)?.scrollIntoView({ block: 'nearest' });
	}

	const automatic = $derived(
		record.profile === null
			? 'Automatic'
			: record.profile.mode === 'aggregate'
				? 'Automatic. Nothing was checked: the profile has no anchors.'
				: 'Automatic, matched against your anchors'
	);

	/** One key per decision. The list keeps its place, so arrow down goes on. */
	function onKeydown(event: KeyboardEvent) {
		if (!corrector || !selected || event.defaultPrevented || event.repeat) return;
		if (event.ctrlKey || event.altKey || event.metaKey || isTyping(event.target)) return;
		if (event.target instanceof Element && event.target.closest('[role="dialog"]')) return;
		const key = event.key.toUpperCase();
		const state = key === AUTOMATIC_KEY ? null : ACCOUNT_STATES.find((option) => option.key === key)?.id;
		if (state === undefined) return;
		event.preventDefault();
		void corrector.mark(selected, state);
	}

	function onListKeydown(event: KeyboardEvent) {
		const to =
			event.key === 'ArrowDown'
				? index + 1
				: event.key === 'ArrowUp'
					? index - 1
					: event.key === 'Home'
						? 0
						: event.key === 'End'
							? sorted.length - 1
							: null;
		if (to === null) return;
		event.preventDefault();
		select(to);
	}
</script>

<svelte:window onkeydown={onKeydown} />

<div class="evidence">
	{#if others > 0}
		<Callout
			tone="caution"
			title="These facts were read by another model"
			text="{plural(others, 'extraction comes', 'extractions come')} from {otherModels.join(', ')}, not your current model {configuredModel}. Changing model does not re-extract anything; Re-scan all does."
		/>
	{/if}

	{#if error}
		<Callout tone="danger" alert title="The evidence could not be read" text={error.message}>
			{#if error.detail}<details><summary>Details</summary><p class="mono wrap-anywhere">{error.detail}</p></details>{/if}
			{#snippet action()}
				<button type="button" onclick={() => onRetry?.()}><Icon name="refresh-cw" />Retry</button>
			{/snippet}
		</Callout>
	{:else if extractions === null}
		<div class="split">
			<div class="panel"><Skeleton rows={6} label="Loading the evidence" /></div>
			<div class="panel pad"><Skeleton block /></div>
		</div>
	{:else if extractions.length === 0}
		<div class="card">
			<EmptyState icon="file-text" text="No evidence" note="No accounts were found for this username, so no page was read." />
		</div>
	{:else}
		<div class="split">
			<div class="panel">
				<header class="panel-h">
					<h2 class="label" id={domId(prefix, 0)}>Sites</h2>
					<KvLine items={kv} label="Summary" />
				</header>
				<ul
					class="list"
					role="listbox"
					tabindex="0"
					aria-labelledby={domId(prefix, 0)}
					aria-activedescendant={selected ? domId(prefix, 1, index) : undefined}
					bind:this={list}
					onkeydown={onListKeydown}
				>
					{#each sorted as row, i (row.site_id)}
						<!-- svelte-ignore a11y_click_events_have_key_events -->
						<li
							role="option"
							id={domId(prefix, 1, i)}
							data-index={i}
							aria-selected={i === index}
							class:sel={i === index}
							class:out={corrector?.verdictOf(row).state === 'not_them'}
							onclick={() => select(i)}
						>
							<span class="site wrap-anywhere" data-testid="extraction-site"
								>{row.site_name}{#if row.username !== undefined}<span class="owner">{row.username}</span>{/if}</span
							>
							{#if corrector}<span class="verdict"><VerdictMark verdict={corrector.verdictOf(row)} /></span>{/if}
							{#if row.facts === null}
								<span class="never"><span class="dot" aria-hidden="true"></span>never analysed</span>
							{:else}
								<span class="n num" class:zero={row.fact_count === 0}
									>{row.fact_count}<span class="visually-hidden"> {row.fact_count === 1 ? 'fact' : 'facts'}</span></span
								>
							{/if}
						</li>
					{/each}
				</ul>
			</div>

			<div class="panel detail tick" aria-live="polite">
				{#if selected}
					<header class="d-h">
						<h2 class="wrap-anywhere" data-testid="extraction-title">{selected.site_name}</h2>
						{#if selected.username !== undefined}<span class="owner wrap-anywhere">{selected.username}</span>{/if}
						<div class="chips">
							<span class="kvk">Model</span>
							{#if selected.model}
								<span class="kvv mono wrap-anywhere" class:warn={!!configuredModel && selected.model !== configuredModel}
									>{selected.model}</span
								>
							{:else}
								<span class="kvv quiet">not recorded</span>
							{/if}
							{#if selected.scanned_at}
								<KvLine items={[{ key: 'Scanned', time: selected.scanned_at }]} />
							{/if}
							{#if selected.facts !== null}
								<span class="kvk">Contract</span>
								{#if selected.contract === 'current'}
									<Tag variant="ok" text="Current" />
								{:else if selected.contract === 'superseded'}
									<Tag variant="caution" text="Superseded" />
								{:else}
									<Tag text="Can't tell yet" />
								{/if}
							{/if}
						</div>
						{#if corrector}
							{@const account = selected}
							<AccountVerdict
								site={sourceName(account)}
								verdict={corrector.verdictOf(account)}
								{automatic}
								keys
								onMark={(state) => void corrector.mark(account, state)}
							/>
						{/if}
					</header>

					{#if selected.facts === null}
						<EmptyState
							icon="clock"
							text="Never analysed"
							note="The account was found and its page was saved, but no analysis of it is stored. It waits for the next analysis; nothing needs fetching again."
						>
							{#snippet action()}
								<DisabledAction label="Analyse waiting pages" icon="play" primary reason={REASONS.analyse} />
							{/snippet}
						</EmptyState>
					{:else}
						{#if selected.contract === 'superseded'}
							<Callout
								tone="caution"
								title="Made with older analysis instructions"
								text="It is shown as stored, and the next analysis runs it again."
							/>
						{/if}
						<section>
							<h3 class="label">Facts · {selected.fact_count}</h3>
							{#if selected.fact_count === 0}
								<p class="quiet">
									The model read this page and found nothing about the owner. That is a result, not a failure: most pages hold
									no facts.
								</p>
							{:else}
								<dl class="facts" class:out={corrector?.verdictOf(selected).state === 'not_them'}>
									{#each Object.entries(selected.facts) as [field, values] (field)}
										<div class="fact">
											<dt class="wrap-anywhere">{fieldLabel(field)}</dt>
											<dd>
												{#each values as value, i (i)}
													{@const removed = corrector?.removed(field, value)}
													<span class="line" class:removed={removed !== undefined}>
														<span class="value wrap-anywhere" data-testid="fact-value">
															{#if looksLikeUrl(value)}<ExternalLink url={value} />{:else}<span class="clamp">{value}</span>{/if}
														</span>
														{#if corrector && removed}
															<span class="visually-hidden">Removed from the profile.</span>
															<button type="button" class="sm" onclick={() => void corrector.restore(removed)}
																><Icon name="rotate-ccw" />Put back</button
															>
														{:else if corrector}
															<button
																type="button"
																class="ghost sm remove"
																aria-label="Remove {fieldLabel(field)}: {value}"
																onclick={() => void corrector.remove(field, value, [selected.username])}
																><Icon name="x" />Remove</button
															>
														{/if}
													</span>
												{/each}
											</dd>
										</div>
									{/each}
								</dl>
							{/if}
						</section>
						<section>
							<h3 class="label">Reasoning</h3>
							{#if !selected.reasoning}
								<p class="quiet">
									Not recorded. Either this extraction predates reasoning being stored, or the model reasons on its own and was
									sent the prompt that has no reasoning field.
								</p>
							{:else}
								<ol class="reasoning">
									{#each reasoningClauses(selected.reasoning) as clause, i (i)}
										<li class="wrap-anywhere" class:skipped={clause.skipped} data-testid="reasoning-clause">{clause.text}</li>
									{/each}
								</ol>
								<p class="quiet">The model's short notes, in the order things appear on the page.</p>
							{/if}
						</section>
					{/if}
				{/if}
			</div>
		</div>
	{/if}
</div>

<style>
	.evidence {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
		min-height: 0;
	}
	.split {
		display: grid;
		grid-template-columns: minmax(15rem, 20rem) minmax(0, 1fr);
		gap: var(--s-4);
		align-items: start;
	}
	.panel {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		min-width: 0;
	}
	.pad {
		padding: var(--s-4);
	}
	.card {
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
		padding: var(--s-6) var(--s-4);
	}
	.panel-h {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-2) var(--s-3);
		padding: var(--s-2) var(--s-3);
		border-bottom: 1px solid var(--line);
		min-height: 2.25rem;
	}
	.panel-h h2 {
		margin: 0;
		font-size: var(--t-label);
	}
	.list {
		list-style: none;
		margin: 0;
		padding: var(--s-1);
		max-height: 32rem;
		overflow: auto;
		border-radius: 0 0 var(--r-2) var(--r-2);
	}
	.list li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto auto;
		gap: var(--s-2);
		align-items: center;
		padding: 0.4rem var(--s-2);
		border-radius: var(--r-1);
		cursor: pointer;
	}
	.list li:hover {
		background: var(--raise-2);
	}
	.list li.sel {
		background: var(--tint-accent);
		box-shadow: inset 2px 0 0 var(--primary);
	}
	.list li.out .site,
	.list li.out .n {
		color: var(--ink-3);
	}
	.list li:not(:has(.verdict)) .site {
		grid-column: 1 / 3;
	}
	.verdict {
		display: inline-flex;
	}
	.owner {
		display: block;
		font: 400 var(--t-meta) / 1.3 var(--font-mono);
		color: var(--ink-2);
	}
	.n {
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		color: var(--ink-1);
	}
	.n.zero {
		color: var(--ink-2);
	}
	.never {
		display: inline-flex;
		align-items: center;
		gap: var(--s-1);
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1 var(--font-mono);
	}
	.dot {
		width: 7px;
		height: 7px;
		border-radius: 50%;
		border: 1px solid var(--ink-2);
	}
	.detail {
		padding: var(--s-4);
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.d-h {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	/* The site name is data, so not the global mono-caps h2 label. */
	.d-h h2 {
		margin: 0;
		font: 600 var(--t-title) / 1.25 var(--font-sans);
		letter-spacing: 0;
		text-transform: none;
		color: var(--ink-1);
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--s-1) var(--s-2);
	}
	.kvk {
		font: 400 var(--t-meta) / 1.5 var(--font-mono);
		letter-spacing: 0.04em;
		text-transform: uppercase;
		color: var(--ink-2);
	}
	/* The model is a KEY value pair like the rest of the line (mockup), not a
	 * boxed tag; a model other than the configured one reads in caution. */
	.kvv {
		font: 500 var(--t-meta) / 1.5 var(--font-mono);
		letter-spacing: 0.04em;
		color: var(--ink-1);
		margin-right: var(--s-3);
	}
	.kvv.quiet {
		color: var(--ink-2);
		font-weight: 400;
	}
	.kvv.warn {
		color: var(--caution);
	}
	section {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	h3.label {
		margin: 0;
		font-size: var(--t-label);
	}
	.facts {
		margin: 0;
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.fact {
		display: grid;
		grid-template-columns: 10rem minmax(0, 1fr);
		gap: var(--s-3);
		align-items: baseline;
	}
	.fact dt {
		color: var(--ink-1);
		font-weight: 500;
	}
	.fact dd {
		margin: 0;
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
		color: var(--ink-1);
		min-width: 0;
	}
	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
		min-height: 1.625rem;
	}
	.line .value {
		min-width: 0;
	}
	.line button {
		flex: none;
	}
	.line .remove {
		color: var(--ink-3);
	}
	.line:hover .remove,
	.line .remove:focus-visible {
		color: var(--ink-1);
	}
	.facts.out dt,
	.facts.out .value {
		color: var(--ink-3);
	}
	.facts.out .remove {
		visibility: hidden;
	}
	.line.removed .value {
		color: var(--ink-3);
		text-decoration: line-through;
	}
	.reasoning {
		margin: 0;
		padding-left: 1.4rem;
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
		color: var(--ink-1);
	}
	.reasoning li.skipped {
		color: var(--ink-2);
	}
	.quiet {
		margin: 0;
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.mono {
		font-family: var(--font-mono);
	}
	@media (max-width: 760px) {
		.split {
			grid-template-columns: minmax(0, 1fr);
		}
		.fact {
			grid-template-columns: minmax(0, 1fr);
			gap: 0;
		}
	}
</style>
