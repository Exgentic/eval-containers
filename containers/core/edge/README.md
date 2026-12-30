# edge

A tool to record every LLM call your code makes — request, response, and
timing, verbatim — and optionally pin them all to one model, by running as a
proxy in front of your model provider. It forwards each call on whichever wire
(OpenAI/Anthropic/Gemini-shaped) it arrived on, changing the request only to
pin the model and to break
[DeepSeek's image placeholder](#deepseeks-image-placeholder), and appends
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
| `EDGE_MAX_RECORD_BYTES` | no | `EDGE_MAX_REQUEST_BYTES` | Per-exchange bytes kept in a record before truncating. The default follows the request limit, so every forwarded request is recorded whole |
| `EDGE_MAX_RETRIES` | no | 2 | Transport-failure retries before any byte reaches the caller |
| `EDGE_MAX_TOKENS` | no | 0 (none) | Tokens the run may spend, input + output, before calls are refused |
| `EDGE_MAX_COST_USD` | no | 0 (none) | Dollars the run may spend before calls are refused; needs the prices below |
| `EDGE_PRICE_IN` | for a cost cap | — | Fresh input price, USD per million tokens |
| `EDGE_PRICE_CACHE_READ` | no | `EDGE_PRICE_IN` | Cached input price, USD per million tokens |
| `EDGE_PRICE_CACHE_WRITE` | no | `EDGE_PRICE_IN` | Cache-write price, USD per million tokens |
| `EDGE_PRICE_OUT` | for a cost cap | — | Output price, USD per million tokens |
| `EDGE_COST_HEADER` | no | — | Response header carrying what the upstream charged for the call; its figure wins over the prices above |
| `EDGE_ON_LIMIT` | no | `refuse` | What crossing a cap does: `refuse` every later call, or `kill` the container |
| `EDGE_ACTIVITY` | no | — | File whose time the edge moves at each forwarded call and response chunk, the runner's idle clock; made at bring-up dated at the epoch. The runner sets `/run/edge/activity` |

`EDGE_API_KEY_HEADER=CUSTOM_API_KEY`, for example, sends
`CUSTOM_API_KEY: <EDGE_API_KEY>` on OpenAI-, Anthropic-, and Gemini-shaped calls.
It replaces rather than supplements the wire's default credential header. The
agent still calls the edge with its SDK's ordinary placeholder credential;
neither that placeholder nor the upstream credential is recorded.

## DeepSeek's image placeholder

An upstream serving DeepSeek refuses a request whose text holds DeepSeek's
image placeholder, `<｜deepseek_image｜>` (the bars are U+FF5C), even as plain
text. Source that implements or tests DeepSeek's image input spells it, so an
agent that reads such a file sends it back on its next call, and the run fails
for a reason that is not the model's. The edge therefore puts a zero-width
space (U+200B) after the placeholder's first bar wherever a request's text
holds it, on every wire and for every model, since it cannot tell which handle
is DeepSeek's (rule 3).

It decodes the body first, so it finds the placeholder however the agent's
encoder spelled it (raw, or with `\u` escapes). It also decodes a tool call's
`arguments`, which are JSON inside a string, because a DeepSeek prompt encoder
decodes them too, twice if they were encoded twice. Text that only spells the
escapes, such as source code a tool result shows, is not decoded by anything
and is left as it is. An Anthropic `thinking` block with a signature is left as
it is too: the signature covers its text, and the upstream refuses a block that
comes back changed. Gemini's `thoughtSignature` is checked for presence, not
against the part's content, so a Gemini part is broken like any other.

The cost: every model, not only DeepSeek, reads the placeholder with the
zero-width space in it. A model that copies it into an exact-match edit or into
new code can miss the text it meant to match or write the placeholder wrong.
That matters only to a task whose work is to write the placeholder itself.

A body without the placeholder goes out as the pin leaves it: byte for byte on
Gemini and when no model is pinned, and re-encoded by the pin otherwise. A body
that is not exactly one JSON value goes out as it came, as the pin sends it.
The record keeps the request as the agent sent it (rule 6), placeholder whole.
What went upstream is that request with the model pinned and the placeholder
broken, so the record and the configuration reproduce it. A replay serves the
recorded responses in order, whatever the requests hold, so it is unaffected.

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
`edge cat FILE` writes the records in `FILE` to stdout as JSON lines, decoding
a `.zst` one, so a reader with no zstd of its own, such as a grader in the eval
image, can read a record while the edge is still writing it.
