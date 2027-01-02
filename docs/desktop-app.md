# Desktop app

The desktop app runs on Windows. It does the same work as the
[command line](cli.md) and keeps its results in the same place, so you can move
between the two.

- [Build it](#build-it)
- [First steps](#first-steps)
- [Desktop app or command line](#desktop-app-or-command-line)

![A scan in progress: 30 accounts found, one square for each site, a graph of the speed, and the names of the sites being checked](images/desktop-scan.png)

<sub>A scan as it runs. Every square is a site: found, not there, unclear or blocked.
This is a recording made with test sites.</sub>

## Build it

There is no installer to download yet. To build one you need
[Node.js](https://nodejs.org) 22.17 or newer, [Rust](https://rustup.rs) 1.98.1 or
newer, and the
[Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```powershell
git clone https://github.com/sak0x7d5/sift-osint
cd sift-osint/apps/desktop
npm install
npm run tauri build
```

The last line of the output is the path of the installer.

> [!TIP]
> Only want to look around? `npm run dev` serves the interface at
> `http://localhost:5173` on sample data. It needs no Rust and scans nothing.

## First steps

1. Open **Settings** and install the browser. Scans without it
   [miss accounts](accuracy.md#browser-or-plain-https).
2. To get profiles and not only accounts, set up a model there too. See
   [AI models](ai-models.md).
3. Type a username and press **Scan**.

## Desktop app or command line

| | Desktop app | Command line |
| - | - | - |
| Runs on | Windows | Windows, Linux, macOS, Docker |
| Local AI | yes | yes |
| Hosted AI (optional) | Gemini, OpenAI, Anthropic, OpenRouter, Groq, or any OpenAI-compatible endpoint | Gemini |
| Anchors with a hosted AI | not yet | yes |
| Several usernames in one scan | no | yes |
| One profile across several usernames | [in review](https://github.com/sak0x7d5/sift-osint/pull/6) | yes |
| Export | JSON, TXT | JSON, TXT |

To work on the app itself, see [its developer notes](../apps/desktop/README.md).
