<!--
	One settings row (TAURI_UI_DESIGN.md 7.4): label, one line of help, the
	control. Nothing extra while a value is at its default. A value away from
	its default shows a small icon-only Reset (2rem, Tooltip "Reset to
	default · 60 s"); an edited, unsaved value also gets the caution Changed
	tag and the tinted row. The other tag is Environment variable (read-only,
	set outside the app). `wide` stacks the control under the label (transport
	cards, the theme gallery); there the tags and Reset sit on the label's line,
	not alone on a row under the control. `helpRich` replaces the help text
	when it needs more than words (a tag it names, drawn as that tag).
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import Icon from '#lib/icons/Icon.svelte';
	import Tag from '#lib/components/ui/Tag.svelte';
	import Tooltip from '#lib/components/ui/Tooltip.svelte';
	import { domId, uniquePrefix } from '#lib/dom.ts';

	type Props = {
		label: string;
		help: string;
		/** A real <label for> (inputs, selects); otherwise a span the control
		 * points at with aria-labelledby (radio groups, galleries). */
		labelled?: 'for' | 'by';
		wide?: boolean;
		changed?: boolean;
		/** Show Reset (the value differs from its default). */
		resettable?: boolean;
		resetText?: string;
		/** "60 s", for the tooltip. */
		defaultText?: string;
		onReset?: () => void;
		disabled?: boolean;
		envVar?: string;
		/** A validation problem, shown under the control. */
		problem?: string | null;
		/** Receives the row's id prefix: the control takes id={domId(p, 0)},
		 * aria-labelledby={domId(p, 1)} and, with a problem, aria-describedby={domId(p, 2)}. */
		control: Snippet<[string]>;
		extra?: Snippet;
		/** The help line with markup (a Tag), in place of `help`'s text. */
		helpRich?: Snippet;
	};

	let {
		label,
		help,
		labelled = 'for',
		wide = false,
		changed = false,
		resettable = false,
		resetText = '',
		defaultText = '',
		onReset,
		disabled = false,
		envVar,
		problem = null,
		control,
		extra,
		helpRich
	}: Props = $props();

	const hasMeta = $derived(changed || (resettable && onReset !== undefined) || envVar !== undefined || extra !== undefined);

	const p = uniquePrefix('srow');
</script>

{#snippet meta()}
	<div class="rmeta">
		{#if extra}{@render extra()}{/if}
		{#if envVar}
			<Tag variant="caution"><Icon name="lock" />Environment variable</Tag>
			<span class="var mono">{envVar}</span>
		{/if}
		{#if changed}<Tag variant="caution" text="Changed" />{/if}
		{#if resettable && onReset}
			<Tooltip side="left">
				{#snippet tip()}<span class="tip">Reset to default · <b>{defaultText}</b></span>{/snippet}
				{#snippet children(tipId)}
					<button
						type="button"
						class="reset"
						aria-label={resetText}
						aria-describedby={domId(tipId, 0)}
						{disabled}
						onclick={() => onReset?.()}><Icon name="refresh-cw" /></button
					>
				{/snippet}
			</Tooltip>
		{/if}
	</div>
{/snippet}

<div class="srow" class:wide class:changed>
	<div class="head">
		<div class="lab">
			{#if labelled === 'for'}
				<label class="t" for={domId(p, 0)} id={domId(p, 1)}>{label}</label>
			{:else}
				<span class="t" id={domId(p, 1)}>{label}</span>
			{/if}
			<span class="help">{#if helpRich}{@render helpRich()}{:else}{help}{/if}</span>
		</div>
		{#if wide && hasMeta}{@render meta()}{/if}
	</div>
	<div class="ctl">
		{@render control(p)}
		{#if !wide && hasMeta}{@render meta()}{/if}
	</div>
	{#if problem}<p class="problem" id={domId(p, 2)} role="alert">{problem}</p>{/if}
</div>

<style>
	.srow {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 24rem);
		gap: var(--s-2) var(--s-5);
		padding: var(--s-3) var(--s-4);
		box-shadow: 0 -1px 0 var(--line);
		align-items: start;
	}
	.srow:first-child {
		box-shadow: none;
	}
	.srow.wide {
		grid-template-columns: minmax(0, 1fr);
	}
	.srow.changed {
		background: var(--tint-accent);
		box-shadow:
			inset 3px 0 0 var(--primary),
			0 -1px 0 var(--line);
	}
	.head {
		min-width: 0;
		display: flex;
		align-items: flex-start;
		gap: var(--s-3);
	}
	.head .rmeta {
		margin-left: auto;
	}
	.lab {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
	}
	.t {
		font-weight: 500;
		color: var(--ink-1);
	}
	.help {
		color: var(--ink-2);
		font-size: var(--t-meta);
	}
	.ctl {
		min-width: 0;
		display: flex;
		align-items: center;
		gap: var(--s-2);
	}
	.wide .ctl {
		flex-direction: column;
		align-items: stretch;
	}
	.rmeta {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex: none;
		flex-wrap: wrap;
	}
	.var {
		font-size: var(--t-meta);
		color: var(--ink-2);
	}
	.reset {
		width: 2rem;
		min-height: 2rem;
		padding: 0;
		background: transparent;
		color: var(--ink-2);
	}
	.reset:hover:not(:disabled),
	.reset:focus-visible {
		color: var(--ink-1);
		background: var(--tint-accent);
	}
	.tip {
		color: var(--ink-2);
		white-space: nowrap;
	}
	.tip b {
		color: var(--ink-1);
		font-weight: 500;
	}
	.problem {
		grid-column: 1 / -1;
		margin: 0;
		color: var(--danger);
		font-size: var(--t-meta);
	}
	@media (max-width: 760px) {
		.srow {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
