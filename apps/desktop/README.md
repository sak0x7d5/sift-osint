# sift-osint desktop app

Tauri 2 + SvelteKit 3 (Svelte 5, TypeScript, static adapter, SSR off). Windows first.
Milestone M1, the read-only Viewer: the Library shows your real database (usernames,
sites, extractions and the stored profile), opened read-only. Settings is still sample
data, and the app cannot scan yet; the Scan screen plays back a recorded scan.

## Commands

```bash
npm install
npm run dev        # the UI in a normal browser at http://localhost:5173, on fixture data
npm run check      # svelte-check, warnings fail
npm run lint       # the safety lint (scripts/lint-safety.mjs), see "The safety lint" below
npm test           # vitest: reducer, fixtures vs types, Library rules, hostile strings, dialog, themes, lint rules
npm run build      # the safety lint, then the static build into build/ (a lint failure fails the build,
                   # and so `tauri build`, whose beforeBuildCommand is this)
npm run tauri dev  # the real window
npm run tauri build -- --debug --no-bundle
```

`src-tauri/` is its own cargo workspace (own `Cargo.lock`); the repository root's workspace
excludes it, so the Rust port's gates never compile Tauri. It depends on `crates/sift-app`
and `crates/sift-store` by path. It builds into the repository root's `target/`, shared
with that workspace (so the app is at `target/debug/sift-osint-desktop` or
`target/release/...`, and bundles under `target/release/bundle/`); see "Disk use" in
`crates/README.md` for how to check its size and prune it.

To try the window on the test database instead of your own, point `SIFT_DB` at a copy of
`tests/golden/sample.sqlite` (and `SIFT_CONFIG` at a path that does not exist).

## Layout

- `src/lib/api/` — `types.ts` (the contract, hand-written to mirror the Rust types in
  `crates/sift-app`), `guards.ts` (runtime checks for those types), `client.ts` (one
  function per command, one invoke wrapper), `mock.ts` (answers outside Tauri and for
  commands the Rust side lacks), and `fixtures/*.json`.
- `src/lib/api/fixtures/` — the exact JSON the Rust commands return for
  `tests/golden/sample.sqlite`. Written by `src-tauri/tests/fixtures.rs`
  (`UPDATE_FIXTURES=1 cargo test --test fixtures` after an intended change), served by
  the mock, and checked against the TypeScript types by `fixtures.test.ts`, so the two
  sides cannot drift apart silently.
- `src/lib/library.ts`, `src/lib/profile.ts` — the Library's rules and the profile layout
  (the CLI's `render_profile`: CONFIDENT and UNSURE as separate sections, nothing
  reordered, capped or hidden), pure and unit-tested.
- `src/lib/people.ts` — a person is a named group of usernames with one profile: what the
  suggestions say, and which usernames can be picked. A person's record reuses the Library's
  three sections, with the username beside each site name.
- `src/lib/build.svelte.ts` — the one profile build that can run at a time. It lives outside the
  pages, so leaving a record or a person does not lose sight of the build.
- `src/lib/live-profile.ts` — a profile while it is being built, folded from the AI events of a
  scan or a build: the pages read, their facts, and whose each account turned out to be.
- `src/lib/corrections.ts`, `src/lib/corrector.svelte.ts` — what the user corrects by hand (whose
  an account is, a fact that is wrong), and the one object every screen uses to do it, with its
  Undo. The engine lays corrections over the profile; a screen never does that itself.
- `src/lib/run/` — the pure scan reducer, the per-frame batcher, the fixture player, and
  `fixtures/*.jsonl`: the contract test the Rust engine's event stream must also pass.
- `src/lib/components/` — virtual `Table`, `Dialog`, `Toast`, `ProfileView`,
  `library/` (the three Library sections and the username list), and `people/`.
- `src/lib/themes/` — the ten token files.

## Rules that are easy to break

- No inline `<script>` or `style=""` in our markup: the CSP is `script-src 'self'; style-src 'self'`.
  Runtime sizes go through the CSSOM (`cssHeight` in `src/lib/dom.ts`). The build is not
  entirely free of inline styles, though: SvelteKit's route announcer (`#svelte-announcer`) is
  created with an inline `style=""`, which the CSP refuses, so every page load logs one
  "Applying inline style violates ... style-src 'self'" console error. SvelteKit has no switch
  for it. `app.css` hides the announcer with the same rules from a stylesheet, so it stays
  invisible and still announces. Do not "fix" the error by adding `'unsafe-inline'` or a hash.
  (SvelteKit's fallback error page also carries a `<style>` block; it is only used after a
  fatal load failure, and would render unstyled.)
- User-derived text (site names, usernames, model output) reaches the page only through
  plain `{value}` interpolation, never as an `href`, `src`, class or id. Links are buttons
  that call `open_external`, which Rust checks (http/https only).
- `#lib/...` imports need the file extension (SvelteKit 3 replaced `$lib` with package
  subpath imports).
- A new Rust command must be added in four places: `build.rs` (`COMMANDS`), the handler
  list in `src/lib.rs`, `capabilities/main.json` (`allow-<name>`), and `NATIVE_COMMANDS`
  in `src/lib/api/client.ts`.
- The database is only ever opened read-only in this milestone. The window gets no
  plugin permissions at all: opening links, Explorer and the Save dialog happen in Rust.

## The safety lint

`src/lib/safety/lint-rules.ts`, run by `npm run lint` and therefore by every `npm run build`.
It is the third line of defence after Svelte's escaping `{value}` interpolation and the CSP,
and its job is to stop a raw-HTML, URL, style or code sink being introduced by accident.

It reads every file under `src/` and `static/`. Code (`.svelte`, `.ts`, `.svelte.ts`, `.js`,
`.mjs`) is parsed with `svelte/compiler`'s own parser (templates as Svelte nodes, every script
and template expression, `<svelte:options>` included, as ESTree; plain modules as the body of
a `<script module>`), so comments and strings cannot hide code. `src/app.html` gets shell
rules (the only script is an empty `<script src="%sveltekit.assets%/...">`; no `on*`, style,
http-equiv or remote URL); `.css` and component `<style>` get no `@import` and `url()` only to
a same-origin path or `data:`; `.svg` fails on any script, `foreignObject`, `on*`,
`javascript:` or remote `href`; `.json`/`.jsonl` must parse. **Any other file type fails the
lint**: add a check before adding one. A file that does not parse fails, and the run fails
unless every file was actually walked. Exempt: the lint's own two files, and `*.test.ts` files
that no non-test file imports. The full rule list is in the header of `lint-rules.ts`. In
short:

- no `{@html}`, `bind:innerHTML`, `<svelte:element>`, spreads, `style:` directives, string
  `on*` handlers, `<iframe>`/`<object>`/`<embed>`/`<base>`/nested `<script>`/`<style>`, and no
  dynamic value in any URL/markup/style attribute (including SVG `to`/`from`/`by`/`values`/
  `attributeName`), on `<meta>`/`<link>`, or inside `<svelte:head>`; dynamic `class` only via
  `cls()`, dynamic ids only via `domId()`;
- in script: nothing that names a raw-HTML sink (`innerHTML`, `insertAdjacentHTML`,
  `DOMParser`, ...), no `obj[expr] = ...` / `obj[expr](...)` with a non-constant key (write a
  fresh object literal or use a `Map`), no `eval` / `Function` / `Reflect` / string timers /
  dynamic `import()`, no reflection (`constructor`, `prototype`, `call`/`apply`/`bind`,
  `defineProperty`, ...), no URL property writes, `location` changes, `window.open` or
  `navigation.navigate`, no `setAttribute` of a URL/markup/style/handler attribute or with a
  non-constant name, no `.style` / `.classList` other than as `el.style.x` /
  `el.classList.x`, `className` and `classList` only with constants or `cls()`, no aliasing
  or destructuring of `window`, `document`, `defaultView` and similar.

Exemptions are by exact file and shape and are enforced by the lint: the one style write is
`node.style.setProperty('height', ...)` inside `cssHeight` in `src/lib/dom.ts`; the one way to
open a link is the `open_external` command.

**Known limits.** A syntactic lint is not a proof. It cannot see: a DOM method re-homed under
an innocent name and called with its receiver (`el.x = el[k]; el.x(...)`); sinks reached
through library code or a component that forwards a prop into one (`node_modules` is not
linted); where `goto(...)` navigates (SvelteKit refuses external URLs at run time); network
requests such as `fetch(url)` (the CSP's `connect-src` governs those); what a snippet passed
as a prop renders through `{@render}` (it is compiled Svelte; `createRawSnippet` is banned);
anything outside `src/` and `static/` (`vite.config.ts`, the Rust side, and the CSP itself in
`tauri.conf.json`). Those are left to the CSP and code review.
