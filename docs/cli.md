# Command line guide

- [Install](#install)
- [Commands](#commands)
- [Scanning](#scanning)
- [Reading results](#reading-results)
- [Building a profile](#building-a-profile)
- [People: one profile across several usernames](#people-one-profile-across-several-usernames)
- [Terminal interface](#terminal-interface)

## Install

sift-osint needs **Python 3.13 or newer** and does not install on older versions.
It is not on PyPI yet. The command is called `sift-osint`, so it can be installed
next to Sherlock's `sherlock`.

**uv** also downloads Python 3.13 if you do not have it:

```bash
uv tool install --python 3.13 git+https://github.com/sak0x7d5/sift-osint
```

**pipx**, if you already have Python 3.13:

```bash
pipx install git+https://github.com/sak0x7d5/sift-osint
```

**Docker:**

```bash
git clone https://github.com/sak0x7d5/sift-osint
cd sift-osint
docker build -t sift-osint .
docker run --rm sift-osint someusername
```

The browser is not part of the image and is downloaded on the first run that needs
it. To keep the browser and your results between containers, mount volumes at
`/root/.cloakbrowser` and `/root/.local/share/sift-osint`.

**From a clone:**

```bash
git clone https://github.com/sak0x7d5/sift-osint
cd sift-osint
python3.13 -m venv .venv && source .venv/bin/activate
pip install .
```

**For development**, Poetry adds the test tools. Commands then start with
`poetry run`:

```bash
poetry install
poetry run sift-osint --help
```

## Commands

```
sift-osint USERNAME...        Scan for one or more usernames
sift-osint show USERNAME      Read what is stored. Never scans, never writes
sift-osint ui                 Full-screen terminal interface
sift-osint setup ai           Choose the model that reads the pages
sift-osint settings           Change the stored defaults
sift-osint calibrate          Test every site rule and find which sites need the browser
sift-osint person ...         Group usernames into a person, with one profile for all
```

## Scanning

```bash
sift-osint someusername                  # one username
sift-osint user1 user2 user3             # several
sift-osint --no-webbrowser someusername  # faster and less accurate
sift-osint --fresh someusername          # scan every site again
```

A scan continues where the last one stopped. Sites that already have an answer are
skipped unless you pass `--fresh`.

| Option | Effect |
| - | - |
| `--ai` | Read the pages found with the configured model and build a profile. With `--site`, only refreshes those sites' facts |
| `--ai-synthesize-only` | Build the profile from facts already stored, without scanning |
| `--anchor [TRUST:]FIELD=VALUE` | Something you already know about the person. For this run only. Repeatable |
| `--force-ai-synthesis` | Build the profile again even if nothing changed |
| `--fresh` | Scan every site again. With `--ai`, also reads every page again, which is how a new model is applied to old results |
| `--auto` / `--webbrowser` / `--no-webbrowser` | How pages are fetched. See [accuracy](accuracy.md#browser-or-plain-https) |
| `-c`, `--concurrency COUNT` | Sites checked at the same time (default 30) |
| `--site SITE_NAME` | Only this site. Repeatable |
| `--timeout SECONDS` | Longest wait per request (default 60) |
| `--nsfw` | Include the 39 NSFW sites |
| `--proxy URL` | Send requests through a proxy, for example `socks5://127.0.0.1:1080` |
| `--output`, `--folderoutput`, `--txt` | Write the results to a file |
| `--print-all` / `--print-found` | Also show sites where the username was absent / only show where it was found |
| `--browse` | Open every result in your own browser |
| `--json FILE` | Load another site list: a file, a URL, or the number of a Sherlock pull request |
| `--local` | Always use the bundled site list. The default already does |
| `--ignore-exclusions` | Only for lists loaded with `--json`: skip Sherlock's list of known false hits |
| `--dump-response` | Print the raw responses, for debugging |
| `--verbose`, `-v` | Show diagnostics |
| `--no-color` | Plain output |

## Reading results

```bash
sift-osint show someusername
```

| Option | Effect |
| - | - |
| `--accounts` | Only the accounts found |
| `--profile` | Only the profile |
| `--unresolved` | The sites that gave no answer, and why |
| `--sources` | The full link behind every fact, instead of a count |
| `--json` | Machine-readable output |
| `--verbose`, `-v` | Notes recorded while the profile was built |

## Building a profile

Set up a model first ([AI models](ai-models.md)), then:

```bash
sift-osint --ai someusername
```

This happens in two passes:

1. **Per site.** Each page found is cut down to its main content and given to the
   model, which returns facts as named fields. They are stored, and a page is not
   read again unless the instructions to the model changed or you pass `--fresh`.
2. **Across sites.** The facts from all sites are combined into one profile. Every
   value keeps the list of sites it came from.

### Anchors

Without an anchor, the second pass merges every account with the username. It does
not decide whether they belong to one person, and the profile says so.

An anchor is something you already know to be true. With one, each account is judged
against it and goes under CONFIDENT, under UNSURE, or is left out:

```bash
sift-osint --ai --anchor "name=Jane Doe" --anchor "verified:location=Berlin" janedoe
```

The part before the colon says how sure you are: `verified`, `strong` or `context`.
`context` is used when you leave it out. Anchors about interests, employers or known
events help as much as a name.

## People: one profile across several usernames

One person often uses several names. A **person** groups the usernames you believe
are theirs and builds one profile from all of their pages. Each value says which
username's page it came from, such as `GitHub (alice)`.

```bash
sift-osint person suggest                     # usernames the stored pages connect
sift-osint person create "Alice Smith" alice alice_dev
sift-osint person build "Alice Smith"         # --anchor works here too
sift-osint person show "Alice Smith" --sources
```

You make every link yourself. `suggest` only lists pairs whose pages point at each
other: one names the other as a handle, links to its profile, or shows the same email
address. A shared name or city does not count. A username belongs to one person at
most.

| Command | Effect |
| - | - |
| `list` | Every person and their usernames |
| `create NAME [USERNAME...]` | Create a person, with usernames if you like |
| `link NAME USERNAME...` / `unlink NAME USERNAME...` | Add or remove usernames |
| `rename OLD NEW` | Rename a person |
| `delete NAME [--yes]` | Remove the person and the shared profile. Usernames and results stay |
| `suggest` | Pairs of usernames that look connected, with reasons. Never writes |
| `show NAME [--sources] [--json] [-v]` | The stored profile. Never writes |
| `build NAME [--anchor ...] [--force] [--analyse]` | Build the profile from the stored pages of every linked username |

## Terminal interface

`sift-osint ui` puts scanning, results and settings on one screen. `alt+1`, `alt+2`
and `alt+3` switch tabs, and `alt+q` quits.

On the RESULTS tab, people are listed first with their usernames below them. On a
username, `n` adds it to a person and `p` opens the person it belongs to. `g` opens
the suggested links.

> [!NOTE]
> **On macOS, turn on Option-as-Meta first.** Otherwise the terminal types a symbol
> instead of sending the shortcut.
>
> - **Terminal.app:** Settings → Profiles → Keyboard → *Use Option as Meta key*
> - **iTerm2:** Settings → Profiles → Keys → *Left Option key* → `Esc+`
