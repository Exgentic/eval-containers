# Edge

**Status:** Draft
**Date:** August 2026

## Abstract

Every model call an agent makes crosses one component: the edge. It pins the
model to the handle the framework selected, forwards the call on the wire it
arrived on, and records the exchange verbatim — the request as the agent sent
it, tool schemas included. This document fixes what the edge must be. Wire
translation, provider routing and trace emission remain gateway concerns; the
edge sits in front of a gateway, it does not replace one.

## Terminology

The key words **MUST**, **MUST NOT**, **REQUIRED**, **SHALL**, **SHALL NOT**,
**SHOULD**, **SHOULD NOT**, **RECOMMENDED**, **MAY**, and **OPTIONAL** are to be
interpreted as described in BCP 14, RFC 2119 and RFC 8174.

The *edge* is the component every model call crosses on its way from an agent to
an upstream provider. A *call* is one request-response exchange. The *inbound
wire* is the protocol an agent used to reach the edge. A *record* is the edge's
written account of one call.

## Principles

### Model Authority

1. **Single crossing.** Every model call an agent makes **MUST** cross the edge.

2. **Model authority.** The edge **MUST** replace the model named by the agent
   with the handle it is configured with, whenever one is configured.

3. **Opaque handle.** The edge **MUST NOT** parse `EVAL_MODEL` to infer a
   provider or a wire protocol.

4. **Inbound wire preserved.** The edge **MUST** forward every call on the wire
   protocol it arrived on.

5. **No silent bridging.** A configuration that asks the edge to translate
   wires **MUST** fail at bring-up, since a gateway does that.

### Capture

6. **Verbatim capture.** The edge **MUST** record every call as the agent sent
   it, before the model is replaced. An inline base64 image **MAY** be recorded
   as an `edge-image:` placeholder, its bytes kept once beside the record under
   `images/`; the forwarded body **MUST NOT** change.

7. **Whole exchange.** Each record **MUST** contain the request body, the
   response body, and the response status.

8. **Chunk timing.** Each record **MUST** carry the arrival time of every
   response chunk.

9. **Credential exclusion.** A record **MUST NOT** contain the upstream
   credential.

10. **Capture is unconditional.** Recording **MUST NOT** be disabled by default.

### Transport

11. **Streaming preserved.** The edge **MUST** forward each response chunk to
    the agent before reading the next one.

12. **Provider-native auth.** The edge **MUST** present the upstream credential
    in the header its target wire expects.

13. **Uniform agent contract.** The edge **MUST** serve the protocol-namespaced
    prefixes fixed by [gateways 5](../gateways/RULES.md), on a port distinct
    from the gateway's.

### Form

14. **Credential isolation.** An agent **MUST NOT** be able to read the upstream
    credential the edge holds.

15. **No prerequisites.** The edge **MUST** be a single statically linked
    executable that runs with no runtime dependency.

16. **Shell-free readiness.** The edge **MUST** report its readiness through its
    own executable.

17. **Own-namespace configuration.** The edge **MUST** take its configuration
    from environment variables in its own namespace only.

18. **Upstream anonymity.** An agent **MUST NOT** be able to learn the upstream
    address from the edge.

### Budget

19. **Spend bounds.** The edge **MUST** refuse every call after a configured
    token or cost cap is crossed.

20. **Usage from the wire.** The edge **MUST** count a call's usage from the
    response of the wire it arrived on, whether streamed or whole.

21. **Stated prices.** The edge **MUST** price a cost cap only from its
    configuration.

22. **Opt-in bounds.** The edge **MUST NOT** refuse a call or end a run for
    spend that has no configured cap.

## References

- [Project rules](../RULES.md) — principle 5, independent observation: the
  general requirement this topic refines into one component.
- [Gateways](../gateways/RULES.md) — translation, routing and OTel emission,
  which remain gateway concerns; only model authority (2b) moves here.
- [Verification](../verification/RULES.md) — the gates a contribution passes,
  and the fixture format the records feed.
- [Meta rules](../meta/rules/RULES.md) — rule form and no-silent-drift.
- [Contributing](../contributing/RULES.md) — contribution shape.
- RFC 2119, RFC 8174 (BCP 14).

## Changelog

| Date | Change |
|------|--------|
| 2026-12-03 | Rule 6 revised: an inline image may be recorded as a placeholder whose bytes sit beside the record. Base64 images made multimodal records unreadable, and past the record cap: Video-MME-v2's 64 frames (~9.8 MB) cut its question off, and agents resending screenshots grow records with the square of their turns. The forwarded body is untouched. |
| 2026-09-23 | Rules 2, 5 and 17 revised: the edge is a component, not a part of this framework's vocabulary, and a launcher should not have to know its variables either. 2 no longer names `EVAL_MODEL` — it is the configured handle, whatever the surrounding system calls it; 17 now says the namespace is the edge's own, so translating an `EVAL_*` axis into it is the framework's job and not the component's. 5 now binds the configuration rather than the edge, so the refusal can live wherever that framework's own variable is in scope. None of the three changes what a run does; the names move, the obligations do not. |
| 2026-09-23 | Added rules 19-22 (Budget): the single crossing is where a run's spend can actually be bounded. litellm's `EVAL_MODEL_MAX_BUDGET` (models 16) needs that gateway and its price map, counts dollars only, and sees nothing when the edge fronts a provider directly. Prices are stated rather than inferred, since rule 3 forbids identifying the model. |
| 2026-09-23 | Added rule 18: the upstream address is as much the edge's to keep as the credential — an agent that has both can call the provider directly, off the record. Found by test: the 502 an unreachable upstream produced quoted the whole URL back to the caller. |
| 2026-08-18 | Scoped to what the component actually is: an addition in front of the gateway, not a replacement for it. Capture rules (6-10) stand on their own; gateways keep translation, routing and OTel emission, and only model authority moves. An earlier draft superseded those too, which turned a small fix into a fleet-wide migration. |
| 2026-08-12 | Pre-merge review, while Draft. Rule 5 now requires refusing to start rather than answering each call with an error, matching how the gateway `start` scripts reject bad env — and what the implementation does. Rule 13 binds to gateways 5 and 7 instead of restating the namespace and port, which mirrored a rule that already has a home (meta 4). |
| 2026-08-11 | Initial version. Lifts model authority out of the gateway (superseding `gateways/RULES.md` 2b), makes call capture a property of one component rather than a per-gateway obligation (superseding 10 and 11 there), and removes the need for the path-rewriting shim (6). Translation and its declaration (8, 9) stay with gateways, which remain OPTIONAL and are needed only for cross-wire work. Status is Draft until the component lands and the verification suite covers it. |
