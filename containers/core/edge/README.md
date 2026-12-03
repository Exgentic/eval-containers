# edge

A tool to record every LLM call your code makes — request, response, and
timing, verbatim — and optionally pin them all to one model, by running as a
transparent proxy in front of your model provider. It forwards each call on
whichever wire (OpenAI/Anthropic/Gemini-shaped) it arrived on and appends
every exchange to `calls.jsonl`. Full spec:
[`.agents/edge/RULES.md`](../../../.agents/edge/RULES.md).

Stdlib-only Go — a single static binary with no runtime dependency — so it
installs anywhere the Go toolchain does, independent of this repo:

```bash
go install github.com/Exgentic/eval-containers/containers/core/edge@latest
```

That installs a binary named `edge`. (Inside this repo it's also built into
the `ghcr.io/exgentic/core/edge` image — see `Dockerfile` — where the
existing entrypoint contract names the same binary `start`; the two are
independent consumers of the same source.)

## Configuration

Environment variables only, all in the edge's own namespace (rule 17) — a
framework with an axis of its own translates into these once, at bring-up:

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `EDGE_API_BASE` | yes | — | Upstream URL to forward calls to |
| `EDGE_API_KEY` | for real calls | — | Upstream credential, attached per-wire and never recorded |
| `EDGE_API_KEY_HEADER` | no | — | Header that carries the raw upstream credential on every wire; unset uses Bearer / `x-api-key` / `x-goog-api-key`. Provider upstreams only |
| `EDGE_MODEL` | no | — | Model to pin every outbound call to; unset forwards the caller's own choice |
| `EDGE_UPSTREAM` | no | — | `gateway` when upstream serves the `/anthropic`, `/openai`, `/genai` namespaced paths; unset when upstream is a bare provider |
| `EDGE_LISTEN` | no | `:4100` | Address the edge listens on |
| `EDGE_OUT` | no | `/output/model/calls.jsonl` | Where call records are appended (JSON Lines) |
| `EDGE_MAX_REQUEST_BYTES` | no | 64MiB | Request size the edge will parse to pin the model; larger requests are refused |
| `EDGE_MAX_RECORD_BYTES` | no | 8MiB | Per-exchange bytes kept in a record before truncating |
| `EDGE_MAX_RETRIES` | no | 2 | Transport-failure retries before any byte reaches the caller |
| `EDGE_MAX_TOKENS` | no | 0 (none) | Tokens the run may spend, input + output, before calls are refused |
| `EDGE_MAX_COST_USD` | no | 0 (none) | Dollars the run may spend before calls are refused; needs the prices below |
| `EDGE_PRICE_IN` | for a cost cap | — | Fresh input price, USD per million tokens |
| `EDGE_PRICE_CACHE_READ` | no | `EDGE_PRICE_IN` | Cached input price, USD per million tokens |
| `EDGE_PRICE_CACHE_WRITE` | no | `EDGE_PRICE_IN` | Cache-write price, USD per million tokens |
| `EDGE_PRICE_OUT` | for a cost cap | — | Output price, USD per million tokens |
| `EDGE_COST_HEADER` | no | — | Response header carrying what the upstream charged for the call; its figure wins over the prices above |
| `EDGE_ON_LIMIT` | no | `refuse` | What crossing a cap does: `refuse` every later call, or `kill` the container |

`EDGE_API_KEY_HEADER=CUSTOM_API_KEY`, for example, sends
`CUSTOM_API_KEY: <EDGE_API_KEY>` on OpenAI-, Anthropic-, and Gemini-shaped calls.
It replaces rather than supplements the wire's default credential header. The
agent still calls the edge with its SDK's ordinary placeholder credential;
neither that placeholder nor the upstream credential is recorded.

## Images in the record

The record keeps every request, but not its images. Each inline base64 image is
replaced in the recorded copy by a placeholder:

```
edge-image:<media type>:<sha256 of the decoded bytes>:<decoded size>
```

The placeholder sits where the base64 was, in the wire's own shape:
- an openai chat `image_url.url` or responses `input_image.image_url` data URL;
- an anthropic `source.data` (inside a `tool_result` too);
- a gemini `inlineData.data`.

Each png, jpeg, gif, webp or bmp image is written once to `images/<sha>.<ext>`,
beside the record. Other media types get a placeholder and no file.

The upstream always gets the agent's original bytes: only the record changes.
A recorded request that carried an image is re-encoded, so beyond the images its
keys come out sorted and some characters escaped. A request with no image is
recorded byte for byte.
Before this, a request with many images (Video-MME-v2's 64 frames, ~9.8 MB) went
past `EDGE_MAX_RECORD_BYTES` and lost its text. An agent that resends earlier
screenshots on every turn had records that grew with the square of its turns.

## Caps

With `EDGE_MAX_TOKENS` or `EDGE_MAX_COST_USD` set, the edge counts what every
call reports, streamed or not, split into the four categories every wire bills
apart: fresh input, cached read, cache write, and output. Anthropic reports its
cache tokens on top of `input_tokens`; OpenAI and Gemini fold theirs into the
prompt count, so those are taken back out rather than counted twice. Once a cap is crossed, every later call is answered `402` with a
`budget_exceeded` body and never reaches the upstream; the call in flight is
not cut. Cost needs prices because the edge must not identify the model behind
the handle. `EDGE_ON_LIMIT=kill` additionally stops the container, which also
ends the grading that would have followed the agent — so it is opt-in.

A redirect from upstream is handed back, never followed: Go would re-send the
credential to wherever it points. One that points back at the upstream is made
relative first, so the address stays the edge's (rule 18) — as does the one an
unreachable upstream would otherwise quote in its error.

Serves `/anthropic`, `/openai`, `/genai` (namespaced per
[`gateways/RULES.md`](../../../.agents/gateways/RULES.md) rule 5) plus
`/health`; any other path forwards on the `openai` wire. `edge health` exits
0 when `/health` answers on `EDGE_LISTEN`, for a shell-free readiness probe.
