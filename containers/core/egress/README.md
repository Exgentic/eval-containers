# egress

An offline run's one way out, to its model alone (#861). An HTTPS `CONNECT`
proxy that opens a tunnel only when the request carries a run's token as its
proxy credential and names a host that token allows. Everything else is
refused, with the reason in the answer and in the log: `407` without a valid
token, `403` for a host the token does not allow, `405` for anything but
`CONNECT`.

All containers of a pod share one address, so the gateway cannot tell the
edge from the agent beside it by where a call comes from. The token tells them
apart: only the edge's container holds it, as `HTTPS_PROXY=http://run:<token>@<gateway>:3128`.

Stdlib-only Go, one static binary, as the edge is. The image is
`ghcr.io/exgentic/core/egress`, with the binary at `/opt/egress/start`.

## Configuration

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `EGRESS_TOKENS` | yes | — | A file of `<token> <host>[:<port>]` lines, or a directory of such files: a Secret mounted whole, one key per run |
| `EGRESS_LISTEN` | no | `:3128` | Address the gateway listens on |

A host without a port means `:443`. Blank lines and `#` comments are ignored,
and a line that is not two fields grants nothing. The tokens are read again on
every `CONNECT`, so a launcher adds or ends a run by writing to them, and the
gateway never restarts. A token is the proxy credential's password; the user
name is ignored.

`start health` exits 0 when `/health` answers on `EGRESS_LISTEN`, for a
shell-free readiness probe.
