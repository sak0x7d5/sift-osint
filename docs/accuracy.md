# Accuracy and site coverage

- [Three kinds of answer](#three-kinds-of-answer)
- [Browser or plain HTTPS](#browser-or-plain-https)
- [Calibration](#calibration)
- [What the AI can get wrong](#what-the-ai-can-get-wrong)
- [Sites](#sites)

## Three kinds of answer

Each site has two rules: one that proves the account exists and one that proves it
does not. When neither matches, or when they contradict each other, the site is
**unresolved**. It is not guessed either way.

Some sites answer a missing account by redirecting to another page. The desktop app
takes the redirect into account, except when it leads to a login or captcha page or
to another site. The command line only looks at the last page, so it leaves more of
these sites unresolved.

Unresolved also covers sites that blocked the request and sites that do not accept
the format of the username. None of these mean that the username is free.

```bash
sift-osint show someusername --unresolved
```

In the desktop app they are under **No answer** when a scan ends, grouped by reason.
**Check these again** scans only those sites. They are also counted on the
username's record.

## Browser or plain HTTPS

| Mode | Command line | What it does |
| - | - | - |
| **Auto** (default) | `--auto` | Uses plain HTTPS for sites where [calibration](#calibration) proved it correct, and the browser everywhere else |
| **Browser** | `--webbrowser` | Opens every page in the browser. The most accurate and the slowest |
| **Fast** | `--no-webbrowser` | Never starts the browser. The fastest and the least accurate |

Until you calibrate, Auto behaves like Browser on the command line.

Fast mode runs no JavaScript. A page that is built in the browser arrives as an
empty shell, so **an account that exists can be reported as absent**. This was
measured on Instagram, Scribd and Teespring.

Every stored result records how it was fetched. A later browser scan checks again
whatever fast mode could not confirm. A fast scan leaves results that are already
stored alone, unless you pass `--fresh`.

## Calibration

Calibration asks every site two questions with known answers: a username that
exists must be found, and a random one must not, twice in a row. It records the
cheapest method that passes for each site, and lists sites whose rules no longer
work.

```bash
sift-osint calibrate            # all sites
sift-osint calibrate --verbose  # and why a site failed
```

In the desktop app it is under **Settings**. A calibration is used for two weeks
and never changes your scan results. The desktop app and the command line fetch
pages differently, so a calibration made in one is not used by the other.

## What the AI can get wrong

A profile is an inference from web pages, not a record.

- **Without anchors, nothing is separated.** Every account with the username is
  merged into one profile, whoever it belongs to, and everything is listed under
  CONFIDENT. The profile carries a warning that says so.
- **With anchors, each account is judged as a whole.** Facts from accounts that
  match go under CONFIDENT, facts from partial matches under UNSURE, and accounts
  that do not match are left out. A wrong judgement moves all of that account's
  facts.
- **The model can misread a page.** Follow the source before relying on a fact:
  `sift-osint show <user> --sources` prints the full link behind each one.

## Sites

The bundled list has 691 entries. One is marked invalid at the source, which
leaves **690 sites in 20 categories**. The 39 NSFW sites are skipped unless you
pass `--nsfw`, so a normal scan checks **651**.

| Category | Sites | | Category | Sites |
| - | - | - | - | - |
| social | 194 | | shopping | 23 |
| gaming | 69 | | images | 22 |
| tech | 53 | | blog | 19 |
| hobby | 48 | | art | 13 |
| coding | 46 | | dating | 12 |
| NSFW | 39 | | video | 11 |
| misc | 30 | | political | 10 |
| finance | 26 | | news | 10 |
| business | 24 | | archived | 9 |
| music | 23 | | health | 9 |

The list ships with the program, so loading it needs no network request. It is an
unmodified copy of the final [WhatsMyName](https://github.com/WebBreacher/WhatsMyName)
dataset (CC BY-SA 4.0, see [NOTICE.md](../NOTICE.md)). WhatsMyName was archived by
its owner on 9 November 2026 and is no longer updated.

An older list of 478 sites, inherited from Sherlock, can still be loaded with
`--json`. A normal scan does not use it. See [the legacy list](sites.md).
