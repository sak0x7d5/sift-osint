# Product

<!-- impeccable:product-schema 1 -->

What the desktop app is for. How it looks is in [DESIGN.md](DESIGN.md).

## Platform

web

(A Windows desktop app: a web interface in a Tauri window.)

## Users

Each works alone on their own Windows PC and may never have used a command line.

- Someone checking themselves: what can strangers learn from my usernames?
- A security tester with permission: what does this target expose, with sources
  for the report?
- An investigator, journalist or researcher: which of these accounts are one
  person, and how do I show it?

## Product Purpose

Take a username, find its accounts, read the pages and give back one profile in
which every fact names the page it came from. It works when the person can check
any claim without opening thirty tabs.

## Positioning

Other tools stop at a list of links. This one reads the pages it finds and shows
the evidence for what it says.

## Operating Context

A scan covers hundreds of sites and takes minutes, so people switch to another
program and come back. Results stay on their PC, and past scans can be opened
without scanning again. AI is optional, on their own PC or through a hosted
provider they agreed to.

## Capabilities and Constraints

- A site that gave no answer is not a site without the account. Never show one as
  the other. The words in the app are "not there" and "unclear".
- Confident and unsure facts stay apart. The app shows evidence that accounts
  belong together; it never claims certainty. The person decides.
- Site names, usernames and AI output are other people's text: shown as plain
  text only (see the safety lint in [README.md](README.md)).
- No time-left guess for a scan. The slowest sites come first, so it is wrong
  when it matters.
- Works with nothing else installed, and says what is missed that way.

## Brand Commitments

- Name: sift-osint. Plain words, no jargon, no alarm.
- Ten themes. Every screen has to work in all of them.

## Evidence on Hand

`npm run dev` shows the app with sample data. In pictures and examples use made-up
usernames only, never a real person's results.

## Product Principles

1. Accuracy first, speed second.
2. Every claim leads to its source.
3. Say what is not known as clearly as what is.
4. The person can see at any time what leaves their PC.
5. A stop, a crash or a closed window never loses saved results.

## Accessibility & Inclusion

Every screen works from the keyboard. Text reaches 4.5:1 and status marks 3:1
(accepted exceptions are listed in the theme test), and colour is never the only
signal.
