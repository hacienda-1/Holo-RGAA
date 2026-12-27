# LLM routes: measured settings

What it took to run a full audit (`audit analyze --audit-type complet`, 7 pages,
106 criteria, about 43 model batches of 5 criteria) on two routes to Mistral
Large 4, measured on 2026-11-30 against `https://lubliner.art`. Re-measure
before relying on a figure: provider throughput and prices move.

## Mistral API (paid key): the recommended route

| Setting | Value | Why |
|---|---|---|
| `RGAA_LLM_PROVIDER` / `RGAA_LLM_MODEL` | `mistral` / `mistral-large-4` | Hosted route: no `enable_thinking` keys sent (the API answers 422 to them). |
| `RGAA_LLM_REASONING_EFFORT` | `medium` | Same latency as `low` (~18 s on a probe) with more reasoning. `high` spent its whole 8 192-token budget thinking and returned no answer. `none` is refused (HTTP 400). |
| `RGAA_LLM_MAX_TOKENS` | `8192` | Reasoning tokens count against it; at 400 the answer came back empty (`finish_reason: length`). |
| `RGAA_LLM_TIMEOUT_SECS` | `240` | 55–100 tokens/s; the slowest batch took ~114 s. |
| `RGAA_TACTICAL_RPM` / `RGAA_REASONING_RPM` | `300` | The account allowed 1 000 req/min and 15 M tokens/min. |
| `RGAA_AGENT_CONCURRENCY` | `6` | Per page; pages already run in parallel. |

Result: 43/43 batches succeeded, 4 min 42 s for the whole audit, **0.45 €**
billed (194 k input tokens, 163 k output tokens at 0.7 $/M and 2.1 $/M, the
prices in `p0-et-mistral-large-4.md` (document interne)).

Large 4 always reasons, and the API then returns `message.content` as a list
of `thinking` and `text` blocks. The agent's rig client could not decode it and
failed every batch with `ProviderResponseError: status 200 OK` (strategy note
B.3). `rgaa_agent::http::LlmHttpClient` now keeps only the `text` blocks
before rig decodes the body; reasoning is never read as a verdict.

`ChatBackend::with_thinking_diagnostics()` opts a direct `rgaa-holo` caller
into a separate thinking artifact from `evaluate_with_diagnostics()`. Ordinary
evaluation does not return it. The `rig` agent path normalizes the response to
final `text` before decoding and does not expose the thinking artifact. Audit
verdicts and justifications use final text on both paths.

## Tracking the IA cost of an audit (#797)

Only the criteria judged by the model cost money; deterministic engines are
free. Two levers keep the bill down, both already in place: the model only
receives the criteria no engine settled (`RGAA_LLM_COVERAGE=owned`, the
default; targeting pattern #202), and criteria go in batches of 5.

Every figure comes from `tracing` events on the `rgaa_agent::metrics` target
(`RUST_LOG=rgaa_agent::metrics=info,rgaa_orchestrator=info`; the second
directive keeps the `page_estimates` span, whose target is `rgaa_orchestrator`).
The cost events and their `page_estimates` span record only counts, criterion
ids and opaque audit/page identifiers, never the audited URL, a prompt, page
content or reply.

| Event | Emitted | Fields |
|---|---|---|
| `model call cost` | once per model batch | `criteria` (ids in the batch), `tier`, `outcome`, `latency_ms`, `model_calls`, `tool_calls`, `input_tokens`, `output_tokens`, `total_tokens` |
| `page estimate cost` | once per audited page | `criteria_count`, `batches`, `failed_batches`, plus the same counters summed over the page's batches |

The tokens of an audit run are the sum of its `page estimate cost` events;
each one runs inside a `page_estimates` span carrying opaque `audit_id` and
`page_id` fields, so a JSON log layer that records spans can group events by
page when audits interleave without recording the audited URL. These sums
count only the usage the provider reported: a failed call adds zero tokens
even if it was billed, and a successful reply without usage also adds zero.
`failed_batches` counts batches with no usable verdicts, including prompt
errors, batches skipped by the circuit breaker, and replies that yield no
usable verdict; a partially usable batch is not counted. Multiply the
reported tokens by the provider's prices to get its cost, as a lower bound. A
batch is billed as one call, so tokens per criterion are the batch's tokens
shared across the ids in `criteria`, not an exact per-criterion figure.
`latency_ms` in the page summary is the sum of measured prompt durations.
Failed calls contribute their measured duration even though their events
report no usage or model-call count. It can exceed page wall time when calls
overlap, but sequential calls or time outside the prompt timer can make it
smaller.

Typical cost: the only measured figure is the run above (7 pages, complete
audit, 43 batches, 194 k input + 163 k output tokens, **0.45 €** on Mistral
Large 4). Measure again before quoting a range for another provider or another
site size.

Per page, that run gives about 6 batches, 51 k tokens and 0.06 €. An audit of
N pages on the same provider is therefore in the order of N × 0.06 €
(0.60 € for 10 pages, 6 € for 100): an extrapolation from one site, not a
measurement. Pages with fewer images, tables, forms or media cost less since
the change below.

### Which of the 32 criteria still reach the model

`engine_plan.json` makes Holo the primary engine of 32 criteria. A third lever
comes from `na_detection::detect_na`: in `owned` coverage, a criterion that
the page proves inapplicable is no longer sent to the model (it used to be
sent, then overwritten by `NotApplicable`, and a model `Fail` survived that
overwrite). `exhaustive` coverage keeps asking, as a second opinion.

| Group | Criteria | Skipped when the page has no |
|---|---|---|
| Images | 1.2, 1.3, 1.4, 1.5, 1.7, 1.8 | image or image carrier |
| Frames | 2.2 | frame |
| Media | 4.9 | media |
| Tables | 5.2, 5.3, 5.5, 5.6 | table |
| Forms | 11.2, 11.7, 11.9, 11.10, 11.11, 11.13 | form, field or button |
| Every page | 3.1, 6.1, 7.1, 7.2, 8.4, 8.6, 8.8, 9.1, 9.2, 10.3, 10.9, 10.10, 12.3, 13.6 | — |

None of the 32 can move entirely to a deterministic probe: each one keeps a
relevance or visual judgment (`engine_plan.json`, column `holo`; detail in
[sondes-partielles.md](sondes-partielles.md)). What a probe can still do is
narrow the candidates, as above. The next candidates, each needing its own
detector and fixtures: 7.2 (no script with an alternative), 8.8 (no `lang`
attribute below `<html>`), 12.3 (no site map page), 13.6 (no cryptic content),
10.9 and 10.10 (empty visual-cue inventory of `probe-10-9`).

## NVIDIA NIM (`integrate.api.nvidia.com`)

| Setting | Value | Why |
|---|---|---|
| `RGAA_LLM_PROVIDER` | `nvidia` | Model `mistralai/mistral-large-4-1t-a52b`. Through `custom`, the route counts as local and sends `enable_thinking`/`think`, which NIM rejects (HTTP 400). |
| `RGAA_LLM_REASONING_EFFORT` | `low` | `medium` took ~30 % longer for the same verdict; `none` and `minimal` are refused. |
| `RGAA_LLM_MAX_TOKENS` | `8192` | As above. |
| `RGAA_LLM_TIMEOUT_SECS` | `900` | ~17 tokens/s and 2 000–4 300 output tokens per batch: 120–260 s. At 180 s and 300 s most batches timed out. |
| RPM | defaults | A burst of ~12 requests passes, then 429. Four parallel generations each kept ~17 tokens/s. |

At that throughput a full audit takes 25–35 minutes. Use NIM for tests, not
for client audits.

## Building on a small machine

`install.sh --build` links four release binaries with fat LTO. Linked in
parallel they were OOM-killed on a 32 GB box with no swap. The installer now
defaults `CARGO_BUILD_JOBS` to one job per ~8 GB of available memory; set it
yourself to override.
