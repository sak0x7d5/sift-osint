# Changing the look (desktop app)

The app's look lives in four places. Change these; never put a colour, size or
font in a component.

| What | Where |
| - | - |
| A theme's 13 colours | `src/lib/themes/<name>.css` |
| Everything derived from them (text inks, lines, status colours, type, space, corners, motion, density, grid, ticks) | `src/lib/design/tokens.css` |
| Base styles for buttons, inputs, tags, callouts, headings | `src/app.css` |
| Fonts | `static/fonts/` + `src/lib/design/fonts.css` |
| Icons | `src/lib/icons/paths.ts` (drawn by `Icon.svelte`) |

## Common changes

- **Rounder or squarer corners:** `--r-1` / `--r-2` / `--r-3` in `tokens.css`.
- **Turn the background grid off:** set `--grid-bg: none;` in `tokens.css`
  (or only in one theme file, for one theme). `--grid-line` sets how faint it is,
  `--grid-step` its spacing.
- **Corner ticks:** `--tick-size` and `--tick-colour`. Put the `tick` class on
  one panel per screen, no more.
- **Denser tables:** set `data-density="compact"` on `<html>` (rows 28 px, 13 px
  cells). `--row-h` and `--t-cell` are what tables read.
- **Secondary text too faint in a theme:** raise `--ink-2-mix` in that theme's
  file (e.g. 66% to 75%). That changes no colour, only how much of `--fg` the
  quieter text takes. Then run `npm test`: the contrast test checks it reaches
  4.5:1.
- **A different identicon colour:** `--identicon` in `tokens.css`.
- **A different status colour** (found, blocked, ...): the `--st-*` lines in
  `tokens.css`. They point at theme colours; keep them pointing at a theme
  colour rather than a hex value, so all ten themes follow.
- **A different typeface:** replace the files in `static/fonts/`, edit
  `fonts.css`, and point `--font-sans` / `--font-cond` / `--font-mono` at the
  new names. Only `.woff2` and `OFL.txt` are accepted in that folder (the safety
  lint checks); a font under another licence needs its text there too and a lint
  change, plus a line in `NOTICE.md`.
- **A new icon:** copy its shapes from Lucide (`lucide-static`), convert to
  path data and add a key in `paths.ts`. `<Icon name="..." />` then draws it.

## Rules that keep it working

- Colour roles: `--primary` is the only interaction colour; `--accent` is only
  the focus ring; status colours are only for status; `--ink-3` only for
  disabled text and decoration (it is too faint to carry information).
- Changing one of a theme's 13 palette colours is a design decision; the
  contrast test (`src/lib/themes/themes.test.ts`) fails if text drops below
  4.5:1 or a status colour below 3:1, and lists accepted exceptions in
  `KNOWN_SHORTFALLS`.
- If you change a theme's `--bg` or `--fg`, change `static/boot.css` to match
  (the test checks); it paints the window before the app loads.

## Words on the screen

Keep them few. A sentence stays only if someone would do something else after
reading it.

- Say a thing where it matters and when it matters: a warning when it applies, a
  limit when someone runs into it. When all is as usual, say nothing.
- No help line where the label is enough. Otherwise one short sentence.
- Never say the same thing twice on one screen.
- How something works, what a program is called and where files are kept go in
  `docs/settings.md`, not on the screen.
- What is sent to another company, what is deleted and what can go wrong are
  always said, in one plain sentence.

## The shell

`src/routes/+layout.svelte` draws the window: an optional sample-data strip at
the very top, then the title bar, then the rail (left) and the main column. The main column is the
OPSEC strip, then the screen. Screens never draw any of these themselves.

| Part | File | Notes |
| - | - | - |
| Title bar | `src/lib/components/shell/TitleBar.svelte`, `src/lib/window-state.svelte.ts`, `src-tauri/src/title_bar.rs` | Replaces the Windows one. `--titlebar-h` (38px) in `app.css`. Mark, search / command button, then minimize, maximize, close: Windows' order and 46px width, never moved or restyled into something else. Anything added to it that is not a button moves the window. The native title stays "sift-osint": the taskbar never shows a username. |
| Rail | `src/lib/components/shell/Rail.svelte` | `--rail-width` (192px) in `app.css`; `--rail-width-collapsed` (56px) under 960px or when the user collapses it (session only). Under 760px it becomes a top bar. |
| Status dock | `shell/StatusDock.svelte` + `shell/dock.ts` | Database / Browser / Model from `app.status` only. Words on the full rail, state icons (check, dash, cross, spinner) on the collapsed one. |
| OPSEC strip | `shell/OpsecStrip.svelte` + `shell/opsec.ts` | Only there when something is out of the ordinary: caution for fast mode or a proxy, danger for a cloud model. Change the wording in `opsec.ts` (it has tests). |
| Palette, key help | `shell/CommandPalette.svelte`, `shell/KeyHelp.svelte`, `shell/overlays.svelte.ts` | One store says which overlay is open. Add a shortcut to `KeyHelp.svelte` when you add its handler. |

The window goes down to 560 x 420, so it can be snapped to half or a quarter of
a small or scaled screen. Every screen fits that without scrolling sideways: a
table drops its least useful column, cards go one under the other.

Breakpoints: 1200px (screens move side panels below), 960px (rail icons-only),
760px (rail becomes a top bar, drawers become full-width sheets, KPI strips go
two-up).

## The Scan screen while it runs (`src/lib/components/scan/`)

`RunCard`, from the first request to the last result. It is read by someone who
is investigating: whose accounts are these, can I open them, what is not known
yet, is the scan still healthy. What answers none of those is left out.

| Part | File | What it answers |
| - | - | - |
| The strip | `RunCard.svelte`, `live.ts` | How many accounts, how far, how long, how fast now and on average. Afterwards what it took and what comes next: Build profile, or Resume. |
| Progress and speed | `SpeedBar.svelte`, `run/speed.ts` | One drawing: left to right is the sites done, the height is the speed there. A stretch that was blocked stays low, so it can be seen afterwards. |
| The accounts | `AccountList.svelte`, `accounts.ts` | Who each account says it is: the name and bio of its page (`page` in `site_result`). Accounts without either are only a name, below the others. |
| The chosen account | `AccountList.svelte`, `marks.svelte.ts` | Its address, Open and Copy, and whose it is: Theirs, Unsure, Not them. Saved as a correction, the same as on a record. |
| The side | `AccountList.svelte` | The filters: result and kind of site, with counts. |

- Nothing pops up, moves or changes by itself but the count, the clock, the
  speed and the drawing. Accounts keep the order they were found in and new ones
  go to the end, so none slides away from a click. Site names stand in the strip
  only at the end, where they say what the scan waits for.
- No logos of sites and no symbols for kinds: the page's own request does not
  bring a logo, and the filters already name the kinds. Nothing is said twice.
- "Accounts" means accounts. Searches, archives and the like answer for a name
  without being anyone's account: they are under "Other pages". A site the list
  checks under several names is one account (`accounts.ts`). The engine, the
  Library and the Windows notification count the pages.
- The name and bio are the page's words for a person to judge, not facts. The
  engine leaves out what the site says of itself (`sift-extract` `preview.rs`).
- A mark goes on to the next account without one, and can be taken back. T, U
  and N mark the account that has the keyboard, the arrows move.
- Under 1000px the side becomes a row above the list and the kinds a menu; under
  640px the chosen account takes the list's place, with a way back.
- Nothing that can't be used yet is shown: no filters before the first answer,
  no Copy of the list or Check again before the end. Both are for what is shown.
- The list can be long, so what needs the person stands above it, and the strip
  has the way to the profile below it.
- Green is an account and blue the one interaction colour. Amber and red stay
  free for things that need the person. Nothing pulses, glows or flies.
- Everything shown comes from the engine's events.
- Squares for pages are `.sq` with `data-k` in `app.css`: a shape each, so colour
  is never the only signal. The hollow one is `--sq-silent` in `tokens.css`; a
  theme file may set its mix where 3:1 needs it (the contrast test checks).
- No time-left guess: sites are slowest first and the last few can take a minute
  each, so a guess is wrong when it matters.
- The words are "accounts", "no answer" and "not there"; the sentences are in
  `live.ts` (it has tests).
- A scan that ends while another program is in use says so in a Windows
  notification (`src-tauri/src/alert.rs`, not the page: a minimised window
  draws no frames). It gives the counts and never the username, which Windows
  would keep in its list and show on the lock screen. Turning it off is
  Windows' own setting, so the app has none.

## The library and a record: rules every screen follows

- The answer comes first. Above it: one line of facts about the record
  (`KvLine`), the tabs, and at most one notice with the one thing to do. No
  strips of large numbers.
- Facts are rows, `label | value | sources | remove` (`FactCard` in a
  `FactList`), who they are first (`readingOrder` in `library.ts`), one box per
  level.
- Three levels, and each says why (`SAY` in `ProfileView`): **Confident**, the
  account matches what the user knows; **Unsure**, it may be someone else's;
  **Not checked**, there was nothing to check against. Never write Confident on
  a profile that was not checked.
- What the user already knows is asked in those words, with `KnownFacts`,
  wherever it is asked. "Anchor" is a word for the code only.
- Say what stops something before the work, not after it (`NeedsLocalModel`).
- A control that can never work here is left out. Disabled, with its reason, is
  for one that works at another time.
- The same words as the scan: found, not there, unclear, blocked, no answer.
- A table fits a 1280px window without scrolling sideways; the username is
  never cut to make room for a figure that is the same on every row.

`HowItWorks.svelte` is the whole introduction: the last step of the first run,
and "How it works" in the rail. Three steps, drawn with the real marks. When a
mark or a level changes, change it there too. No tour over the screens: an
empty screen says what goes there and offers the way to start.

## A profile being built, and correcting one (`src/lib/components/record/`)

| Part | File | Notes |
| - | - | - |
| Live profile | `LiveProfile.svelte` | What is being read, a square per page, and every fact so far. The same piece on a record, a person and the Scan screen (`scan/ScanProfile.svelte`). |
| Whose account | `AccountVerdict.svelte` | Theirs, Unsure, Not them. A dashed outline is the automatic decision, a filled one is the user's, which also has the way back. |
| The mark in lists | `VerdictMark.svelte` | The person outline means "you decided this", everywhere. Nothing is shown for an automatic Theirs. |
| All corrections | `CorrectionsList.svelte` | One line with the count; each correction has its own way back. |

- Facts come in the order they were read and stay where they are, so nothing
  moves under the pointer. Only the matching to what the user knows moves a fact, to
  Confident or Unsure, and it lights up there.
- A correction asks nothing first. It applies at once, and a toast offers Undo;
  there is one such toast at a time.
- Pages are read one after another, so here a time left can be said: only once
  no page can be added and three were read. (A scan has none, see above.)
- A fact is removed or it stays. There is no editing, no adding and no marking
  of single facts as unsure: that belongs to the account.

## Settings (`src/routes/settings/`, `src/lib/components/settings/`)

- Every group opens in the one panel. No group is a button that leads to a page
  of its own, and no group has a second Save: the save bar keeps everything.
  The two exceptions act at once and say so: an API key goes straight to the
  Windows credential store, and downloading or removing the browser.
- A "pick one" setting with consequences is a row of `OptionCard`s: a name and one
  short sentence each. What a choice needs is asked for below it, once it is
  picked.
- What is filled in already, and only an expert changes, goes under "Advanced".
- A technical name people meet on other websites (API key, Model) keeps that name.
- One name per thing: the label here is the word the Scan screen uses
  (Fetching, Timeout).
- A control must do something. `ai.context_length` is stored but never sent to a
  model, so it has none.

## Shared components (`src/lib/components/ui/`)

Presentational: props in, callbacks out, no API calls. Variants are
`class:name={...}` toggles or `data-*` attributes matched in CSS, never a class
string built from data (the safety lint only accepts `cls()` for that).

- **Callout**, **Tag**, **StatusChip** (five statuses + `stored`), **ConfidenceMark**.
- **Tabs**: mono caps with bracket counts, `ACCOUNTS [9]`. Arrows move, Enter/Space select.
- **KpiStrip** + **KpiCell**: the number alone, its qualifier on a quiet line
  beneath. A cell with `onToggle` is an `aria-pressed` filter button; an absent
  count never is.
- **KvLine**: the mono `KEY value` metadata line (a `<dl>`).
- **Identicon**: 5x5 from `identiconCells(username)` (`identicon.ts`); colour is `--identicon`.
- **Tooltip**: never use `title=` for information. Around a button, the button
  sets `aria-describedby={domId(tip, 0)}` with the id the snippet hands it;
  around a time or an icon, pass `focusable`. No ancestor may clip it. In a list
  of hundreds, use `.peek` (app.css) inside the button instead: CSS only.
- **RelativeTime**: "3 days ago · 15 Nov"; the formatters are in `src/lib/format.ts`.
- **Drawer** (non-modal, right side), **EmptyState**, **KeyHint** (`Mod` = Ctrl or ⌘),
  **ToggleButton** (a view mode you flip while reading) vs **Switch** (a saved setting only),
  **Skeleton** (no spinners).

Shadows only on dialogs, the palette and toasts (`--shadow`); a modal's
backdrop is `--scrim`.
