# Usage and limits of the model in use

Status: v0.0.3, stages U1 to U3 and P4. Plan: `plans/provider-usage.md` (local, not committed). A **limit** is one line: a name, a
bar, "used / total" or a percentage, and when it resets. A provider has zero or more.

## 1. What is built, and what is not

Built: the counters (U1); limits from response headers, from the body of a 429 and from a known limit the owner types (U2);
the ring, the card, the bar per provider, the Usage block, the 90 % line, the tool `usage`; skipping an entry that is out, the
reserve for unattended work and known limits editable in place (U3, section 12 and `routes.md` section 6); counters and limits per
credential (section 11); reports and the Usage page (P4, section 13). Not built: quota endpoints per template other than
OpenRouter's key (U4), cloud monitoring of Gemini (P6).

## 2. Counters (U1)

`<data>/usage.sqlite` (`config.md` section 15). Every response that ends well is counted: one request, its input and output
tokens (`ModelResponse.usage`, as the four adapters fill it). A failed request is not counted. The count is kept per provider,
model and **source** in three windows: a minute (`YYYY-MM-DDTHH:MM`), a day (`YYYY-MM-DD`) and a month (`YYYY-MM`), in the
machine's local time. Rows older than 13 months are deleted at start and once a day.

Source is the small enum `chat`, `voice`, `subagent`, `task`, `other`. The loop sets it from the turn's `Via` in a task-local
(`kagent_core::model::CALL_SOURCE`): text, Telegram, the screen watch and notes are `chat`, voice is `voice`, a subagent is
`subagent`, a scheduled task is `task`; a call outside a turn (the provider test, a title, a summary made outside a turn) is
`other`. The live voice socket does not go through the providers client, so a live model is not counted (stated in the UI as
"live voice is not counted"). Voice providers (`voice-providers.md` section 7) are counted too, apart from the models: every answered speech-to-text or text-to-speech request is one request of the provider `voice:<id>` and the model `stt:<model>` or `tts:<model>`, source `voice`, no tokens; `GET /api/usage` carries them as `speech`, and they have no limits.

`kagent_providers::usage::UsageSink` is the seam: the client calls `counted(provider, model, usage)` after a response and
`observed(provider, observation)` for every response, success or failure; the daemon's `usage` module implements it.

## 3. Limits (U2)

```
Limit {id, name, used, total, unit, resetsAt, source, level}
```

`used` and `total` are numbers, or `null` for a limit that is known to be out but whose size is not (a bare `retry-after`).
`unit` is `requests`, `tokens` or `usd` (`used` and `total` are whole cents: the credit of a key, section 10). `resetsAt` is an RFC 3339 time or `null`. `source` is `provider` (a header
or an error body) or `kagent` (KAgent's own count against a known limit). `level` is `fine` (under 70 %), `close` (70 to 90 %
inclusive), `nearlyOut` (over 90 %) or `out` (100 %, or a 429 that names a limit). `used / total` is capped at 1.

**A missing or malformed header yields no limit, never a wrong one**: a limit needs a limit and a remaining value that are
whole numbers with `0 < limit` and `remaining <= limit`; a reset that is present and cannot be read drops that family.
A limit carries when it was seen; it is dropped when its reset has passed, or, with no reset, 10 minutes after it was seen
without a newer answer replacing it. A newer answer replaces the limit with the same `id`; an answer that says no limit leaves the others alone, and a successful
answer does not clear a limit that came from an error (it ends at its reset, or after ten minutes).

### 3.1 Headers (`kagent-providers/src/usage/headers.rs`)

Parsed on every response, success or failure, whatever the API family; the names are lower case.

| Family | Headers | Limits (`id`, name) |
|---|---|---|
| Anthropic | `anthropic-ratelimit-{requests,tokens,input-tokens,output-tokens}-{limit,remaining,reset}`; reset is an RFC 3339 time | `requests` "Requests", `tokens` "Tokens", `input-tokens` "Input tokens", `output-tokens` "Output tokens" |
| OpenAI style (OpenAI, Groq, Mistral, many compatible servers) | `x-ratelimit-{limit,remaining,reset}-{requests,tokens}` | `requests`, `tokens` |

A reset is read as: a duration (`1s`, `6m0s`, `2m59.56s`, `20ms`, `1h2m3.5s`); a number (below 1e9 seconds from now, below
1e12 an epoch in seconds, else an epoch in milliseconds); an RFC 3339 time. Anything else is malformed. `retry-after`
(seconds, or an HTTP date) is read only on a 429 or 503.

### 3.2 The body of a 429 (`.../usage/errors.rs`)

| Shape | Read | Limit |
|---|---|---|
| Google (`error.details[]`, also in an array of one; Gemini) | `QuotaFailure.violations[]`: `quotaId`, `quotaMetric`, `quotaValue`; `RetryInfo.retryDelay` | one per violation: id `quotaId`, name from the id ("Requests per day (free tier)"), `total` = `quotaValue`, `used` = `total`, level `out`, `resetsAt` = now + retryDelay (a daily quota with no better time: null) |
| OpenAI style message (`error.message`: "... on requests per min (RPM): Limit 3, Used 3, Requested 1. Please try again in 20s.") | the limit name, `Limit`, `Used`, the wait | id from the name, level by the numbers |
| OpenAI `insufficient_quota`, Anthropic `rate_limit_error`, any other 429 | `retry-after` | id `rate`, name "Rate limit", `used` and `total` null, level `out`, `resetsAt` from `retry-after` or null |

A 429 never invents a number it was not given.

### 3.3 A known limit (the owner's)

`settings.usage.knownLimits` (`config.md` section 15): per provider id a list of `{window: "minute"|"day"|"month", unit:
"requests"|"tokens", total}`. KAgent shows each as a limit with `source: "kagent"`, `used` from its own counters of the current
window (all models of that provider, all sources), `resetsAt` the end of the window, id `known-<window>-<unit>`. The card and
the tool say "counted by KAgent: other apps using this key are not included". It is optional and never prefilled.

A local provider (`local` true) has no limits: headers, bodies and known limits are ignored; counters only.

## 4. The state (`kagentd/src/usage/`)

`store.rs` the sqlite counters; `limits.rs` the limits per provider in memory (not saved: they are what the last answers said,
a restart starts empty); `mod.rs` the sink, the view and the events; `http.rs` the routes; `tool.rs` the tool; `tests.rs`.
The tightest limit of a provider is the one with the highest `used / total` (a limit with a null total counts as 100 %).

Events: `usageChanged {provider}` at once when the level of any limit of that provider changed or a limit appeared or went
away, and otherwise at most every 30 seconds per provider while responses keep arriving.

## 5. API (`api.md` section 11)

- `GET /api/usage` -> `{providers: [{id, name, local, limits: [Limit], tightest: Limit | null, today: Totals, month: Totals,
  models: [{model, today: Totals, month: Totals}], knownLimits: [...], checkedAt: string | null}]}`, with `Totals =
  {requests, inputTokens, outputTokens}`. Every provider, also those without a limit. `checkedAt` is when the last answer
  that carried a limit was seen. No key, no token, no header value other than the numbers above is in any answer (tested with a key in the store).
- `GET /api/providers` rows gain `local` and `tightestLimit` (the tightest limit or null).
- The known limits are saved with `PUT /api/settings {usage: {knownLimits: {<provider>: [...]}}}`.

## 6. The tool

`usage {provider?}` (group `agent`, read-only): per provider, its limits and today's and this month's counts, as text worded per
`agent-loop.md` section B: "Gemini: Requests per day 47 of 50 (94 %, nearly out), resets 09:00." An unknown provider is
`not_done("no provider named <x>", "call usage without a provider to list them")`. A provider with no limit says "no limit
known" and why (local, or the provider reports none). Counts are marked "through KAgent".

## 7. The UI

- `UsageRing` (`web/src/components/UsageRing.tsx`): a thin SVG ring; filled by the tightest limit's fraction, green under 70 %,
  amber from 70 % to 90 %, red above, red and full at out; nothing when there is no limit. On the composer's picker trigger
  (the provider of the answering model), on each provider in the chooser, on the widget's model chip (ring only).
- `UsageCard`: a click or hover on a ring opens it: each limit as a bar with "used / total" or its percentage, "resets at
  HH:MM", and its source ("from the provider" or "counted by KAgent"). The widget has no card.
- Settings -> Models: a thin bar with the percentage on each provider row; the provider card has a "Usage" block: its limits,
  today's and this month's requests and tokens per model, "last checked", and the known-limit fields (window, unit, total, with
  Save and Remove).
- A line above the composer, once per limit and level crossing, when a limit passes 90 %: "Gemini is at 94 % of Requests per day,
  resets 09:00". Dismissed with a button; shown again only after the limit has dropped below 90 % and passed it again.
- The page reads `GET /api/usage` at start, when the chooser or a card opens, and on `usageChanged`.

## 8. Not verified

The header and error samples in the tests are written from the providers' documentation, not recorded from real answers; each
fixture is marked so. They must be checked against real responses.

## 9. Cost (v0.0.3, 2026-11-28)

An answer may say what it cost. KAgent counts only what an answer reports: a provider that reports no cost shows none
(never an estimate presented as a charge, and never a price from a list multiplied by tokens).

- Where it is read: `usage.cost` of an OpenAI-style answer (OpenCode, OpenRouter; USD, a number; OpenRouter sends it when the request
  asks for usage accounting, which is on for its models), and for OpenCode `usage.opencode.billing_source` (for example `allowance` or
  `balance`) and `allowance` (what the plan has left, when it says). A missing, negative or non-numeric `cost` is no cost.
  `kagent_core::protocol::Usage` gains `cost: Option<f64>`, `billing_source: Option<String>` (adapters that cannot report it leave `None`).
- Stored: `usage.sqlite` gets a column `cost_micro` (USD times one million, whole numbers) and `costed` (requests that reported a cost) in
  each row; an old file gets the columns at open (default 0). A request with no cost adds nothing to `cost_micro`.
- `Totals` gains `costUsd: number | null`: the sum of the costs reported in the window, `null` when no request of the window
  reported one. `GET /api/usage` rows and their models carry it; today and month as before. A provider whose `costed` is 0 for the
  window has `null`, so a card shows nothing, not "$0.00".
- The card and the block (7): "Spent today $0.42, this month $7.80" under the limits when `costUsd` is not null for today or the
  month; the amounts are the provider's report ("reported by the provider"), shown with two decimals (below a cent: `<$0.01`).
  The Settings block shows it per model too.
- The `usage` tool (6): after a provider's counts, "Spent today $0.42, this month $7.80 (as the provider reports it)."; nothing when null.
- The billing source is not stored per request; the latest one seen per provider is kept in memory and shown on the card as "billed from:
  <source>" when it is known. For OpenCode `allowance` is shown as a Limit (unit `usd`, id `allowance`, source `provider`) when the
  answer gives both a total and what is left; otherwise it is not shown.

## 10. A key's credit as a Limit (OpenRouter)

`GET https://openrouter.ai/api/v1/key` with the key (bearer) answers `{data: {limit, limit_remaining, usage, is_free_tier, ...}}`
(USD; `limit` is null for a key with no cap). When `limit` is a number above 0 and `limit_remaining` a number between 0 and `limit`:
a Limit `{id: "credit", name: "Credit", unit: "usd", used: limit - limit_remaining, total: limit, resetsAt: null, source: "provider"}` (`used` and `total` in whole cents, so $9.40 of $10 is 940 of 1000; the card shows dollars)
(level as in 3). A key with no limit gives no Limit, never an invented one.

- Fetched at most every 10 minutes per provider, and at once after an answer with status 402 or 429 from that provider (still not more often
  than every 30 seconds). Only for a provider whose template is `openrouter`; the request carries the key and nothing else of the
  owner's. A failed fetch leaves the Limit as it was and is logged without the key.
- A 402 at a turn is shown as "OpenRouter: out of credit" in the error text the model and the owner see.
- Fixtures are from the documentation, not recorded (the endpoint needs a key and none was used).

## 11. Accounts: one provider with several credentials (v0.0.3, 2026-11-29)

A provider with named credentials (`routes.md` section 4) is counted per **account**: `<providerId>` for its default key and
`<providerId>#<name>` for a named one. `UsageSink` is told the account where it was told the provider id (`counted`, `observed`), so the
counters, the limits, the headers and the 429 bodies of one credential never mix with another's: each has its own limits, as the plan
asks. A known limit typed for the provider (section 3.3) is counted against **each** account separately (the owner's two keys are
two quotas). `GET /api/usage` has the provider rows as before (the default account) and, after the provider's own row, one extra row
for each named credential that has a counter or a limit: `{id: "gemini#work", name: "Gemini (work)", account: true, ...}`, with the same
fields; no key, not even masked. `usage` the tool lists them the same way. `GET /api/providers` rows keep `tightestLimit` of the default
account. A provider the owner deletes keeps its counters (they are history) and loses its limits.

## 12. Skipping, the reserve, known limits in place (U3)

- An entry of a route that is out is skipped before a request, until its reset (`routes.md` section 6.1). For a plain `chatModel` with
  a `fallbackModel` the same: the turn starts on the fallback and says why in one notice. `usage` limits `out` from a 429 skip the entry
  at once; the first limit with level `out` names the reason.
- `settings.usage.reservePct` (`config.md` section 15): the share of each limit that unattended work (source `task` or `subagent`)
  does not use; default 10. The walk skips an entry for such a caller when a limit of the entry with a known total is at or above
  `100 - reservePct` percent. 0 switches it off; at most 50.
- A known limit is edited in place on the provider card: its fields save as the owner leaves them (one `PUT /api/settings` of the whole
  `usage.knownLimits` of that provider), and a value that is refused keeps the field and says why.

## 13. Reports and the Usage page (P4)

Plan: `plans/providers-and-quota.md` section 5. The counters of a day are the source (the table keeps a day row per provider, model
and source for 13 months, section 2).

### 13.1 `GET /api/usage/report?from=YYYY-MM-DD&to=YYYY-MM-DD`

Local days, both inclusive, `from <= to`, at most 366 days; anything else is a 400. The answer:
`{from, to, rows: [{day, provider, providerName, model, source, requests, inputTokens, outputTokens, costUsd}]}` with one row for each
day, account (`provider`, `<id>` or `<id>#<name>`), model and source that had a request; `costUsd` is a number or null as in section 9; no
row for a day that had none. `providerName` is the provider's name (and "(name)" for a named credential), or the id for a provider that
was deleted. Voice providers (`voice:<id>`) are not in it. No key, no prompt text, no header: numbers and names only.

### 13.2 The page

A settings section `usage` ("Usage", group Basics, after Local models; the address `/settings/usage`). Top to bottom:

1. **Range**: Today, 7 days, 30 days (the days up to and including today) and a month picker (the last 13 months, the current one first).
   A change reads the report again. A line says the range in words ("Nov 23 to Nov 29") and the machine's local time zone.
2. **Totals**: requests, input and output tokens, and the cost when any answer reported one ("as the providers report it"; nothing when none did).
3. **Chart**: one bar per day of the range, stacked by who used it (chat, voice, subagent, task, other), drawn with plain SVG (no
   chart library), a switch for Requests or Tokens, a title and a text alternative (`role="img"` with a summary), a legend, the day and the number in a
   tooltip, colours from the theme's tokens (dark and light).
4. **Table**: one row per provider and model of the range: provider, model, requests, input tokens, output tokens, cost, and the requests of
   each source. Sorted by requests, busiest first; a total row. A row of a named credential is the provider's name with "(name)".
5. **Limits now**: each provider that has a limit (`GET /api/usage`): its bars as the Usage card shows them (`UsageCard`), "counted by KAgent" where it is.
6. **Export**: "Export CSV" and "Export JSON" of the **table as shown** (the range and the rows). Written by the browser (a Blob and a
   download link; no request to the daemon). Columns, in this order: `provider, model, requests, inputTokens, outputTokens, costUsd, chat,
   voice, subagent, task, other` (`provider` is the provider's name; `costUsd` empty in CSV and `null` in JSON when no answer reported
   one; the source columns are request counts). The file name is `kagent-usage-<from>_<to>.csv` or `.json`. JSON is
   `{from, to, rows: [...]}` with the same fields. CSV: RFC 4180 (quotes doubled, a field with a comma, quote or newline quoted), a header row, `\n` ends.
   A cell that would start with `=`, `+`, `-` or `@` is prefixed with a quote character so a spreadsheet does not run it.
7. **States**: loading ("Reading the usage..."), an error with a Retry button, and empty ("Nothing used in this range yet."): the chart,
   table and export are not shown (the export buttons are disabled).

Reads: the report on open and when the range changes, `GET /api/usage` for the limits, and again on `usageChanged`.
Files: `web/src/settings/usage/` (`UsagePage`, `Chart`, `Table`, `report.ts` for the ranges, the grouping and the export, `usage-page.css`), the
section file `settings/sections/Usage.tsx`.

## 14. Tests of this stage

Rust: the report's rows from known counters (days, sources, cost null and not), the range checks (order, over 366 days, a bad date), the
accounts of a credential counted apart, the walk (`routes.md` section 10). Web (`scripts/test-usage-page-web.py`): the four ranges,
the chart's bars and their stacking, the export's columns and content for CSV and JSON (with a cell that starts with `=`), empty and
loading states, dark and light, no request to the daemon on export.
