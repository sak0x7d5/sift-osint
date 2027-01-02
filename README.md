<p align="center">
  <picture>
    <source media="(max-width: 600px) and (prefers-reduced-motion: reduce)" srcset="docs/images/banner-phone-still.svg">
    <source media="(max-width: 600px)" srcset="docs/images/banner-phone.svg">
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/images/banner-still.svg">
    <img src="docs/images/banner.svg" width="100%" alt="sift-osint: raw page source breaks into grains that form a person, with three facts beside them, each naming the sites it came from">
  </picture>
</p>

<p align="center">
  <strong>Search a username. Get one profile, with a source for every fact.</strong><br>
  sift-osint finds the accounts, reads the pages with AI on your own computer,<br>
  and keeps people who share a username apart.
</p>

<p align="center">
  <a href="#try-it">Try it</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#which-tool-should-you-use">Compared with Sherlock and Maigret</a> ·
  <a href="#learn-more">Docs</a>
</p>

## What you get

Most username searches end with a list of links:

```text
GitHub      https://github.com/avery_stone
Mastodon    https://mastodon.social/@avery_stone
Steam       https://steamcommunity.com/id/avery_stone
Twitch      https://twitch.tv/avery_stone
Chess.com   https://www.chess.com/member/avery_stone
```

You still have to open each one, read it, and work out whether it is the same person.
Tell sift-osint one thing you already know, here that Avery lives in Leeds, and it
does that part:

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/desktop-profile-phone.png">
  <img src="docs/images/desktop-profile.png" width="100%" alt="The finished profile. Confident: Avery Stone, Leeds UK, Cartographer, each with the sites it came from. Unsure: a bio from Twitch. Excluded: Chess.com">
</picture>

The Chess.com account belongs to someone else, so it is left out. Twitch could be
either, so it is marked **unsure** and not mixed in.

<sub>The desktop app, with an invented person. The command line prints the same profile.</sub>

## Try it

**Command line** (Windows, Linux, macOS). Install it with
[uv](https://docs.astral.sh/uv/), then search your own username first:

```bash
uv tool install --python 3.13 git+https://github.com/sak0x7d5/sift-osint
sift-osint your_username
```

That finds the accounts. To get the profile as well, install
[llama.cpp](https://github.com/ggml-org/llama.cpp), download
[a model](docs/ai-models.md#which-model) (about 5 GB), and run:

```bash
sift-osint setup ai --models-dir <folder with the model>
sift-osint --ai --anchor "location=Leeds" avery_stone
```

No room for a model? [Gemini can read the pages instead](docs/ai-models.md#hosted-models),
but then they are sent to Google.

**Desktop app** (Windows). The installer comes with the first release. Until then you
can [build it yourself](docs/desktop-app.md).

## How it works

1. **Find.** It checks about 700 sites, in a real browser where a page needs one. A
   site that blocks the request is listed as *no answer*, never as "not found".
2. **Read.** The model picks the facts out of each page and notes where they came from.
3. **Match.** Each account is compared with what you told it, and becomes *confident*,
   *unsure* or *excluded*. If you tell it nothing, all accounts are merged, and the
   profile warns you that it may describe several people.

Everything is saved on your computer, so you can stop, continue and reopen a search.

## Which tool should you use?

| | **sift-osint** | [Sherlock](https://github.com/sherlock-project/sherlock) | [Maigret](https://github.com/soxoj/maigret) | [Blackbird](https://github.com/antoniaci/blackbird) |
| - | - | - | - | - |
| **Best for** | knowing who the accounts belong to | a quick check | the widest search | usernames and emails |
| **Sites** | about 700 | 400+ | 30,000+, top 500 by default | 600+ |
| **Reads the pages** | yes, with AI | no | yes, with fixed rules | no |
| **Tells people apart** | yes, from what you already know | no | no, you compare | no |
| **AI** | reads each page, on your computer by default | none | optional summary, OpenAI by default | optional, sees site names only |
| **Reports** | TXT, JSON | TXT, CSV, XLSX | HTML, PDF, CSV, JSON and more | PDF, CSV |

Reading pages takes longer than checking links, and sift-osint is much younger than
the others. If a list of accounts is all you need, use Sherlock or Maigret.

<sub>From each project's own documentation, January 2027. Corrections are welcome.</sub>

## Before you use it

- **Treat a profile as leads, not proof.** The model can misread a page. Open the source
  before you rely on a fact.
- **Your results stay on your computer.** There is no account and no telemetry. Pages leave
  your computer only if you choose a hosted model.
  [What is sent where](docs/data-and-privacy.md#what-is-sent-where)
- **Have a lawful reason.** Check your own exposure, or work you are authorised to do.
  Never use it for stalking, harassment or doxxing.
  [Responsible use](docs/data-and-privacy.md#responsible-use)

## Learn more

- **Use it:** [command line](docs/cli.md) · [desktop app](docs/desktop-app.md) ·
  [AI models](docs/ai-models.md) · [accuracy and sites](docs/accuracy.md) ·
  [data and privacy](docs/data-and-privacy.md)
- **Help out:** [report a missed account](https://github.com/sak0x7d5/sift-osint/issues/new/choose) ·
  [contribute](CONTRIBUTING.md) · [architecture](docs/architecture_doc.md) ·
  [report a security problem](.github/SECURITY.md)
- **Follow it:** [changelog](CHANGELOG.md). A star helps other people find it.

[MIT licence](LICENSE). sift-osint began as a fork of
[Sherlock](https://github.com/sherlock-project/sherlock) and is now independent of it.
The site list is [WhatsMyName](https://github.com/WebBreacher/WhatsMyName) by Micah
Hoffman and contributors (CC BY-SA 4.0), and the browser is
[CloakBrowser](https://github.com/CloakHQ/CloakBrowser), under
[its own licence](https://github.com/CloakHQ/CloakBrowser/blob/main/BINARY-LICENSE.md).
Details are in [NOTICE.md](NOTICE.md).
