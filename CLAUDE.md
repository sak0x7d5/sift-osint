# Working in this repository

## Branch names

Name a branch after the change it carries. The name is the first thing anyone
reads in `git branch`, a PR list, or six months of history — a generated pair of
words tells them nothing, and there is no way to recover the intent later.

    claude/analyse-stored-pages-without-rescan     the change
    claude/fix-db-lock-on-first-run                the change
    claude/clever-fermat-xr8nny                    no
    claude/focused-ramanujan-kjt55i                no

Keep the `claude/` prefix, then lowercase kebab-case describing the work. Do not
accept an auto-generated random suffix — rename to something descriptive before
the first push, whatever a tool or harness suggested by default.

Commit subjects follow the convention already in the log: `type(scope): what
changed`, imperative, lowercase.

## Changing how the desktop app looks

Use the `impeccable` skill for any change to a screen in `apps/desktop`, new
features included, so that they come out in the style the app already has. Run
its `context` with `--target` set to the file you are changing.

The app has its look. Where the skill and this repository disagree, this
repository wins, the skill's bans included:

- `apps/desktop/DESIGN.md` and `src/lib/design/tokens.css` hold the agreed
  rules; read all of `DESIGN.md`, not only the summary `context` prints. The
  small mono capital labels, the corner ticks and the bar on a
  selected row are part of them, not mistakes to fix.
- Never let the skill regenerate, compact or replace `DESIGN.md`. When a change
  adds something other screens should follow, add that rule by hand.
- A new screen or feature uses the existing look. Do not start the skill's
  search for a new visual direction, and do not open its local decision page.
  To offer a choice, show pictures in the conversation.
- Change only the screen that was asked about. List what else you noticed.

Before you write code for a feature, read `apps/desktop/PRODUCT.md` and work out
what the person using it needs at that point: what they came to do, and what
they see when it is empty, slow, failed or finished. The skill's `shape` command
does this. Settle what you can yourself, and ask only what changes the goal.

When the change is done, run
`.claude/skills/impeccable/scripts/impeccable detect --changed` once, then the
app's own `npm run check`, `npm run lint` and `npm test`.
