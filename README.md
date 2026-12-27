<p align="center">
  <picture>
    <source media="(max-width: 600px) and (prefers-reduced-motion: reduce)" srcset="docs/images/banner-phone-still.svg">
    <source media="(max-width: 600px)" srcset="docs/images/banner-phone.svg">
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/banner-still.svg">
    <img src="docs/images/banner.svg" width="100%" alt="sift-osint: raw page source breaks into grains that form a person, with three facts beside them, each naming the sites it came from">
  </picture>
</p>

<p align="center">
  <strong>Raw profile pages in. One sourced profile out.</strong><br>
  Search a username across about 700 sites, read every page that turns up with a model on your own machine,<br>
  and get a single profile where each fact links back to the page it came from.
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-2dd4a0?style=flat-square"></a>
  <img alt="Desktop app: Windows" src="https://img.shields.io/badge/desktop-Windows-38bdf8?style=flat-square">
  <img alt="Command line: Windows, Linux, macOS" src="https://img.shields.io/badge/CLI-Windows%20%7C%20Linux%20%7C%20macOS-38bdf8?style=flat-square">
  <img alt="Python 3.13 or newer" src="https://img.shields.io/badge/python-3.13%2B-38bdf8?style=flat-square">
  <img alt="AI runs locally by default" src="https://img.shields.io/badge/AI-local%20by%20default-2dd4a0?style=flat-square">
</p>

<p align="center">
  <a href="#get-started">Get started</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#how-it-compares">Comparison</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#documentation">Documentation</a>
</p>

![The profile screen: one email address given as an anchor, four confident facts, three unsure ones, and the sites behind the selected fact highlighted](docs/images/desktop-profile.png)

<p align="center"><sub>The desktop app, showing sample data. Point at a fact and the sites behind it light up.</sub></p>

## Why sift-osint

Username search tools answer one question: does this name exist on these sites?
You get a list of links, and then the real work starts. You open each page, read
it, and work out by hand what it says and whether it is even the same person.

sift-osint does that part too, and shows its working.

- **Every fact has a source.** Each name, location or employer in a profile
  names the sites it was read from, with the full link one click or one flag away.
- **It separates people who share a username.** Give it something you already
  know, such as an email address or a real name, and each account is judged
  against it: a confident match, unsure, or left out.
- **"No answer" is not reported as "not found".** Sites that blocked the request
  or gave an unclear reply are listed separately, so you know what still needs a
  look.
- **It uses a real browser where one is needed.** Many profile pages are empty
  until JavaScript runs. A plain request can miss an account that exists.
- **The AI runs on your machine.** Pages are read by a local model through
  llama.cpp. Hosted models are optional and off by default.
- **Your work is kept.** Results are saved to a local SQLite database. An
  interrupted scan resumes, and old results can be reopened without scanning again.

![A scan in progress: 30 accounts found, one square for each site, a graph of the speed, and the names of the sites being checked](docs/images/desktop-scan.png)

<p align="center"><sub>A scan as it runs. Every square is a site: found, not there, unclear or blocked. This is a recording made with test sites.</sub></p>

## Get started

There are two ways to use sift-osint. Both keep their results in the same place,
so on Windows you can move between them.

| | Desktop app | Command line |
| - | - | - |
| Runs on | Windows | Windows, Linux, macOS, Docker |
| Local AI | yes | yes |
| Hosted AI (optional) | Gemini, OpenAI, Anthropic, OpenRouter, Groq, or any OpenAI-compatible endpoint | Gemini |
| Several usernames in one scan | no | yes |
| Anchors with a hosted AI | not yet | yes |
| One profile across several usernames | [in review](https://github.com/sak0x7d5/sift-osint/pull/6) | yes |
| Export | JSON, TXT | JSON, TXT |

### Desktop app

There is no installer to download yet, so you build it once. You need
[Node.js](https://nodejs.org) 22.17 or newer, [Rust](https://rustup.rs) 1.98.1 or
newer, and the
[Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```powershell
git clone https://github.com/sak0x7d5/sift-osint
cd sift-osint/apps/desktop
npm install
npm run tauri build
```

The last line of the output is the path of the installer. In the app, install the
browser from **Settings** first, because scans without it miss accounts. Then type a
username and press **Scan**. The AI model is set up in **Settings** too.

> [!TIP]
> Only want to look around? `npm run dev` serves the interface at
> `http://localhost:5173` on sample data. It needs no Rust and scans nothing.

### Command line

With [uv](https://docs.astral.sh/uv/), which also fetches Python 3.13 if you do
not have it:

```bash
uv tool install --python 3.13 git+https://github.com/sak0x7d5/sift-osint

sift-osint someusername            # scan
sift-osint show someusername       # read what is stored, without scanning
sift-osint ui                      # full-screen terminal interface
```

The first scan that needs the browser downloads it. To have the pages read by a
model, install [llama.cpp](https://github.com/ggml-org/llama.cpp), download a
`.gguf` model ([which one?](docs/ai-models.md#which-model)), and then:

```bash
sift-osint setup ai --models-dir <folder with your models>
sift-osint --ai someusername
```

If you know something about the person, pass it as an anchor to separate them
from others who use the same name:

```bash
sift-osint --ai --anchor "name=Jane Doe" --anchor "verified:location=Berlin" janedoe
```

pipx, Docker, installing from a clone, and every option are in the
[command line guide](docs/cli.md).

## How it works

```mermaid
flowchart LR
    U([username]) --> S["<b>Scan</b><br/>about 700 sites"]
    S -->|page found| R["<b>Read</b><br/>page to facts"]
    S -->|unclear| N["listed as<br/>unresolved"]
    R --> M["<b>Match</b><br/>same person?"]
    M --> P(["<b>One profile</b><br/>every fact sourced"])
```

1. **Scan.** Each site has two rules, one that proves the account exists and one
   that proves it does not. If neither matches, the site is reported as unresolved.
2. **Read.** Every page found is cut down to its main content and given to the
   model, which returns structured facts. They are stored per site, so a
   page is not read twice.
3. **Match and merge.** With anchors, the model judges each account against them.
   Confident matches and unsure ones are kept in separate sections, and accounts
   that do not match are left out. Without anchors all accounts are merged, and the
   profile warns that it may describe more than one person.

The [architecture document](docs/architecture_doc.md) explains the design in detail.

### What to expect

- **A model can be wrong.** A profile is a set of leads to check, not a record.
  That is why every fact carries its source.
- **Skipping the browser misses accounts.** Browser-free scans are faster, and
  each result remembers how it was fetched, so a later browser scan checks the
  doubtful ones again. See [accuracy and site coverage](docs/accuracy.md).

## How it compares

sift-osint covers fewer sites than Maigret and has fewer report formats. It is
built for what happens after the accounts are found.

| | [Sherlock](https://github.com/sherlock-project/sherlock) | [Maigret](https://github.com/soxoj/maigret) | [Blackbird](https://github.com/antoniaci/blackbird) | **sift-osint** |
| - | - | - | - | - |
| Sites | 400+ | 10,000+ (top 500 by default) | 600+ | about 700 |
| Fetches pages with | HTTP requests | HTTP requests, optional FlareSolverr | HTTP requests | a real browser, or HTTPS where that is proven to work |
| You get | a list of accounts | accounts, with details from pages and site APIs | a list of accounts | one profile, with the source of every fact |
| AI | none | optional summary, OpenAI by default | optional profile, made from site names only | reads each page, local by default |
| Reports | TXT, CSV, XLSX | HTML, PDF, CSV, JSON, TXT, XMind, graph | PDF, CSV | JSON, TXT |
| Install | pip, Docker, Linux packages | pip, Snap, Docker, Windows program | from a clone, Docker | uv or pipx from GitHub, Docker, desktop build |

<sub>Based on each project's own documentation and dependencies, December 2026. Corrections are welcome.</sub>

**Choose Sherlock** for a quick check that installs anywhere, **Maigret** for the
widest coverage and finished reports, and **sift-osint** when you need to know
what the pages say and where each fact came from.

## Privacy

Scans, pages and profiles stay in a database on your computer. There is no
account and no telemetry. sift-osint contacts:

- the sites it checks for the username;
- the model you set up, which by default runs on your own machine;
- the browser's publisher, to download the browser;
- GitHub, to see if a newer release exists: once per command line scan, and in the
  desktop app only when you press **Check for updates** or turn on the check at startup.

If you choose a **hosted model**, the text of every profile page found is sent to
that provider. The desktop app asks for your consent first, and the command line
warns you during setup. More in [data and privacy](docs/data-and-privacy.md).

## Responsible use

Collecting public facts about a person into one profile is a different act from
checking whether a username is taken.

- **Have a lawful reason**, such as an authorised security assessment, a check of
  your own exposure, or research with ethical oversight. Never use it for
  stalking, harassment or doxxing.
- **You are responsible for the data you collect.** Privacy laws such as the GDPR
  can apply even when every single fact is public.
- **Verify before you act**, and do not publish the page content it stores.

Please read the [full statement](docs/data-and-privacy.md#responsible-use) before
using it on anyone but yourself.

## Documentation

| | |
| - | - |
| [Command line guide](docs/cli.md) | Install methods, every command and option, anchors, people |
| [AI models](docs/ai-models.md) | Which model to use, local setup, hosted providers |
| [Accuracy and site coverage](docs/accuracy.md) | Browser or plain HTTPS, unresolved sites, calibration, site categories |
| [Data and privacy](docs/data-and-privacy.md) | Where data lives, how to delete it, what is sent where, responsible use |
| [Architecture](docs/architecture_doc.md) | How the code is built and why |
| [Desktop app](apps/desktop/README.md) · [Rust crates](crates/README.md) | For contributors |

## Project status

sift-osint is young and changes quickly. Work happening now:

- [people in the desktop app](https://github.com/sak0x7d5/sift-osint/pull/6): one
  profile for someone who uses several usernames
- [watching a profile being built, and correcting it](https://github.com/sak0x7d5/sift-osint/pull/7)
- moving the command line from Python to the Rust engine the desktop app already uses

If it is useful to you, a star helps other people find it.

## Contributing

The most useful report is an account that exists and was missed. Include the site
and whether the browser was used. There are templates for
[missed accounts, false hits, bugs and ideas](https://github.com/sak0x7d5/sift-osint/issues/new/choose).

To change the code, start with the [contributing guide](CONTRIBUTING.md), which has the
setup and the checks for each part. Security problems should be reported
[privately](.github/SECURITY.md). The [changelog](CHANGELOG.md) lists what is new.

## Credits and licence

sift-osint began as a fork of the
[Sherlock Project](https://github.com/sherlock-project/sherlock) and is now an
independent tool. It is not affiliated with or endorsed by Sherlock, so please
report problems here and not there.

The site list is a copy of [WhatsMyName](https://github.com/WebBreacher/WhatsMyName)
by Micah Hoffman and contributors (CC BY-SA 4.0), a project that was archived in
November 2026. The browser is
[CloakBrowser](https://github.com/CloakHQ/CloakBrowser), downloaded from its
publisher and used under [its own licence](https://github.com/CloakHQ/CloakBrowser/blob/main/BINARY-LICENSE.md).

The code is released under the [MIT licence](LICENSE). [NOTICE.md](NOTICE.md) lists
what was inherited from Sherlock, what is new, and the other parts that carry
their own licence.
