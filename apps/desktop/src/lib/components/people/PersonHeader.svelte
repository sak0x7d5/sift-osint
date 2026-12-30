<!--
  The top of a person's page: their mark and name, the usernames they are
  made of (each opens its own record, or is taken out), and what those add up
  to. Presentational: callbacks out.
-->
<script lang="ts">
	import Icon from '#lib/icons/Icon.svelte';
	import Identicon from '../ui/Identicon.svelte';
	import KvLine, { type KvItem } from '../ui/KvLine.svelte';
	import Tooltip from '../ui/Tooltip.svelte';
	import MoreMenu, { type MenuItem } from '../record/MoreMenu.svelte';
	import PersonMark from './PersonMark.svelte';
	import { domId } from '#lib/dom.ts';
	import { plural, relativeLabel } from '#lib/format.ts';
	import type { PersonView, SiteExtraction } from '#lib/api/types.ts';
	import type { KnownRecord } from '#lib/library.ts';

	type Props = {
		person: PersonView;
		record: KnownRecord;
		links: number;
		/** Why the name and the group cannot change now (its profile is being built). */
		locked?: string;
		onBack: () => void;
		onCopy: () => void;
		onAdd: () => void;
		onOpen: (username: string) => void;
		onRemove: (username: string) => void;
		onRename: () => void;
		onDelete: () => void;
	};
	let { person, record, links, locked, onBack, onCopy, onAdd, onOpen, onRemove, onRename, onDelete }: Props =
		$props();

	const kv: KvItem[] = $derived([
		{ key: 'Scanned', time: record.last_scanned_at },
		...(record.unresolved.length > 0 ? [{ key: 'No answer', value: record.unresolved.length }] : [])
	]);
	const menu: MenuItem[] = $derived([
		{ id: 'rename', label: 'Rename…', icon: 'user', reason: locked, onSelect: onRename },
		{
			id: 'delete',
			label: 'Delete this person…',
			icon: 'trash',
			danger: true,
			reason: locked,
			note: 'The usernames and their scans stay.',
			onSelect: onDelete
		}
	]);
</script>

<button type="button" class="ghost sm back" onclick={onBack}><Icon name="chevron-left" />People</button>

<header class="person-h">
	<PersonMark usernames={person.usernames.map((u) => u.username)} size="lg" />
	<div class="who">
		<span class="label">Person · {plural(person.usernames.length, 'username')}</span>
		<h1 class="wrap-anywhere" data-testid="person-name">{person.name}</h1>
		<KvLine items={kv} label="About this person" />
	</div>
	<div class="acts">
		{#if links > 0}
			<button type="button" onclick={onCopy}><Icon name="copy" />Copy {plural(links, 'link')}</button>
		{/if}
		<MoreMenu items={menu} />
	</div>
</header>

<section class="names" aria-label="Usernames">
	<ul>
		{#each person.usernames as entry (entry.username)}
			<li>
				<button type="button" class="open" onclick={() => onOpen(entry.username)}>
					<Identicon username={entry.username} />
					<span class="text">
						<span class="u wrap-anywhere" data-testid="linked-username">{entry.username}</span>
						<span class="meta"
							>{plural(entry.accounts_found, 'account')}{entry.last_scanned_at ? ` · ${relativeLabel(entry.last_scanned_at)}` : ''}</span
						>
					</span>
				</button>
				<Tooltip text="Take out of {person.name}">
					{#snippet children(tip)}
						<button
							type="button"
							class="ghost sm out"
							aria-label="Take {entry.username} out of {person.name}"
							aria-describedby={domId(tip, 0)}
							onclick={() => onRemove(entry.username)}><Icon name="x" /></button
						>
					{/snippet}
				</Tooltip>
			</li>
		{/each}
		<li class="add">
			<button type="button" class="ghost" onclick={onAdd}><Icon name="link" />Add a username</button>
		</li>
	</ul>
</section>

<style>
	.back {
		align-self: flex-start;
		color: var(--ink-2);
		padding-left: 0;
	}
	.person-h {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		gap: var(--s-4);
		align-items: center;
	}
	.who {
		display: flex;
		flex-direction: column;
		gap: var(--s-1);
		min-width: 0;
	}
	h1 {
		font: 600 var(--t-case) / 1.1 var(--font-sans);
		letter-spacing: -0.01em;
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--s-2);
		justify-content: flex-end;
		align-items: center;
	}
	.names ul {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(17rem, 1fr));
		gap: var(--s-2);
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.names li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		padding-right: var(--s-2);
		background: var(--raise-1);
		border: 1px solid var(--line);
		border-radius: var(--r-2);
	}
	.names li:hover {
		border-color: var(--line-strong);
	}
	.open {
		justify-content: flex-start;
		gap: var(--s-3);
		min-height: 0;
		padding: var(--s-2) var(--s-3);
		background: none;
		border: 0;
		text-align: left;
		white-space: normal;
	}
	.text {
		display: flex;
		flex-direction: column;
		gap: 0.2rem;
		min-width: 0;
	}
	.u {
		font: 500 var(--t-body) / 1.2 var(--font-mono);
	}
	.open:hover .u {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.meta {
		color: var(--ink-2);
		font: 400 var(--t-meta) / 1.2 var(--font-sans);
	}
	.out {
		width: 1.625rem;
		padding: 0;
	}
	.names li.add {
		grid-template-columns: minmax(0, 1fr);
		padding: 0;
		background: none;
		border-style: dashed;
		border-color: var(--line-strong);
	}
	.add button {
		width: 100%;
		min-height: 3.125rem;
	}
	@media (max-width: 760px) {
		.person-h {
			grid-template-columns: auto minmax(0, 1fr);
		}
		.acts {
			grid-column: 1 / -1;
			justify-content: flex-start;
		}
	}
</style>
