# AI models

The AI step is optional. Without it, sift-osint finds and stores accounts. With
it, a model reads the pages and builds a profile. By default the model runs on
your own computer.

- [Local models](#local-models)
- [Which model](#which-model)
- [Hosted models](#hosted-models)

## Local models

sift-osint uses [llama.cpp](https://github.com/ggml-org/llama.cpp). You need its
`llama-server` program and at least one model in `.gguf` format. sift-osint starts
and stops the server itself.

**Desktop app:** open **Settings**, then **Model setup**. It looks for a running
server, asks for the program and your models folder if it needs them, and lists the
models it finds.

**Command line:**

```bash
sift-osint setup ai --models-dir <folder>   # the folder your models are in
sift-osint setup ai --show                  # print what is stored
```

You name the folder once. Any layout works, because it searches inside, so a folder
that LM Studio or another program already fills is fine. `llama-server` must be on
your `PATH`; if it is not, add `--server-binary <path>`.

Good to know:

- Every model found can be selected, and switching needs no restart. Models load
  when first used, so the first request after a switch can take tens of seconds.
- If you already run your own `llama-server`, it is used as it is and never
  restarted or stopped. That includes single-model servers (`-m model.gguf`).
- The command line does not support other local runtimes such as Ollama or vLLM.
  The desktop app can reach them through its "OpenAI-compatible endpoint" option,
  which it treats as a hosted model and asks consent for.

## Which model

Start with **[Qwen3-8B](https://huggingface.co/Qwen/Qwen3-8B-GGUF) at `Q4_K_M`**.
It takes about 5 GB on disk and about 6 GB of video memory or RAM, which fits an
8 GB graphics card or a 16 GB laptop. It is the smallest model tested here that
reliably returns well-formed facts.

Smaller models run, but invent fields or file facts under the wrong heading more
often. Larger models help most when accounts are matched against your anchors.

The model used is recorded with every extraction and shown by `sift-osint show`,
so a profile made with a model you no longer trust can be recognised. Run a scan
with `--ai --fresh` to read the pages again with a new model.

## Hosted models

If you have no suitable graphics card, or want a larger model, a hosted provider
can do the reading instead.

> [!WARNING]
> With a hosted model, the text of every profile page that was found is sent to
> that provider. These are other people's profiles. Some free plans allow the
> provider to use what you send to improve its products.

| | Desktop app | Command line |
| - | - | - |
| Providers | Google Gemini, OpenAI, Anthropic, OpenRouter, Groq, any OpenAI-compatible endpoint | Google Gemini |
| API key | kept in the operating system's credential store | read from an environment variable; only the variable's name is stored |
| Before anything is sent | asks for your consent, per provider and address | says so during setup |
| Anchors | not available with a hosted model yet | available |

**Desktop app:** open **Settings**, then the cloud provider page.

**Command line:**

```bash
export GEMINI_API_KEY=...        # from https://aistudio.google.com/apikey
sift-osint setup ai --provider gemini
sift-osint setup ai --provider llamacpp   # switch back to local
```

Requests are kept under the provider's per-minute limit
(`--requests-per-minute` changes it). When the day's quota runs out, the run stops
asking, says so, and leaves the remaining pages waiting. The next run picks them up.

Reading pages sends one request per page. On a free plan limited to 10 requests a
minute, 70 pages take about seven minutes.

### How anchors work with Gemini

A local model judges one account at a time, because a small model cannot hold many
at once. Gemini judges them together, in one to three requests:

1. Code settles what it can prove alone: an exact anchor match, a profile linked
   from one that already matched, or an email address shared with it.
2. One request covers every remaining account.
3. Another covers whatever is still undecided, including rejected accounts, if the
   previous one added evidence that could change them.

Every match must quote the facts it rests on. A match whose quotes cannot be found
is downgraded.
