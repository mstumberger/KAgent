# Usage and limits of the model in use

Status: v0.0.3, stages U1 to U4 and P4. Plan: `plans/provider-usage.md` (local, not committed). A **limit** is one line: a name, a
bar, "used / total" or a percentage, and when it resets. A provider has zero or more.

## 1. What is built, and what is not

Built: the counters (U1); limits from response headers, from the body of a 429 and from a known limit the owner types (U2);
the ring, the card, the bar per provider, the Usage block, the 90 % line, the tool `usage`; skipping an entry that is out, the
reserve for unattended work and known limits editable in place (U3, section 12 and `routes.md` section 6); counters and limits per
credential (section 11); reports and the Usage page (P4, section 13). Quota endpoints per template (U4, section 15): OpenRouter's key. Not built: the quota endpoint of Copilot (its provider does not exist yet; the
template field is the hook), cloud monitoring of Gemini (P6).

## 2. Counters (U1)

`<data>/usage.sqlite` (`config.md` section 15). Every response that ends well is counted: one request, its input and output
tokens (`ModelResponse.usage`, as the four adapters fill it). `input_tokens` is the whole prompt: anthropic-messages counts the
cached part apart, so the adapter adds `cache_read_input_tokens` and `cache_creation_input_tokens` (context.md section 4.1; a
cached prompt is a prompt). `Usage` also carries `cacheReadTokens` (`cache_read_input_tokens`), `cacheWriteTokens`
(`cache_creation_input_tokens`, since 2026-12-12) and `reasoningTokens` for the view of a conversation's context
(`GET /api/sessions/:id/context`, `context.md` section 6.4). The counters store the two cache parts too (`cache_read_tokens`,
`cache_write_tokens` of `usage.sqlite`, `config.md` section 15; the day rows of the report carry them), so a price per part is applied
(section 9 and `spend.md` section 2); reasoning is not stored. A failed request is not counted. The count is kept per provider,
model and **source** in three windows: a minute (`YYYY-MM-DDTHH:MM`), a day (`YYYY-MM-DD`) and a month (`YYYY-MM`), in the
machine's local time. Rows older than 13 months are deleted at start and once a day.

Source is the small enum `chat`, `voice`, `subagent`, `task`, `other`. The loop sets it from the turn's `Via` in a task-local
(`kagent_core::model::CALL_SOURCE`): text, Telegram, the screen watch and notes are `chat`, voice is `voice`, a subagent is
`subagent`, a scheduled task is `task`; a call outside a turn (the provider test, a title, a summary made outside a turn) is
`other`. The live voice socket does not go through the providers client; its usage is kept by its own meter (section 17). Voice providers (`voice-providers.md` section 7) are counted too, apart from the models: every answered speech-to-text or text-to-speech request is one request of the provider `voice:<id>` and the model `stt:<model>` or `tts:<model>`, source `voice`, no tokens; `GET /api/usage` carries them as `speech`, and they have no limits.

`kagent_providers::usage::UsageSink` is the seam: the client calls `counted(provider, model, usage)` after a response and
`observed(provider, observation)` for every response, success or failure; the daemon's `usage` module implements it.

## 3. Limits (U2)

```
Limit {id, name, used, total, unit, resetsAt, source, level}
```

`used` and `total` are numbers, or `null` for a limit that is known to be out but whose size is not (a bare `retry-after`).
`unit` is `requests`, `tokens`, `usd` (`used` and `total` are whole cents: a budget or a plan's allowance) or `credits` (whole hundredths of a credit: the credit of a key, section 15). `resetsAt` is an RFC 3339 time or `null`. `source` is `provider` (a header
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

## 9. Cost (v0.0.3, 2026-11-28; estimates since 2026-12-12)

An answer may say what it cost. **Since 2026-12-12** (`spend.md` sections 1 and 2) a request whose answer reported no cost gets the
estimate from its model's price (the owner's, the provider's list, the template's: per million tokens, each part of the prompt at its
own price); a local model costs 0; a model with no price has an **unknown** cost, counted in `unpriced`, never 0. An estimate is never
presented as a charge: it is marked (`estimated`, "≈" on the pages). What follows was written for reported costs and still holds for
them; `cost_micro` now holds both, with its `currency`, and `Totals` gains `unpriced` and `estimated`.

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

**Replaced by section 15 (U4)**: the same endpoint is now asked on the schedule of 15.2, gives more than the credit, and the unit of the credit is `credits`, not `usd`. What follows is the history of the first version.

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

A settings section `usage` ("Usage", group Models and voice, after Voice; the address `/settings/usage`). Top to bottom:

1. **Range**: Today, 7 days, 30 days (the days up to and including today) and a month picker (the last 13 months, the current one first).
   A change reads the report again. A line says the range in words ("Nov 23 to Nov 29") and the machine's local time zone.
2. **Totals**: requests, input and output tokens, and the cost when any answer reported one ("as the providers report it"; nothing when none did).
3. **Chart**: one bar per day of the range, stacked by who used it (chat, voice, subagent, task, other), drawn with plain SVG (no
   chart library), a switch for Requests, Tokens or Cost, a title and a text alternative (`role="img"` with a summary), a legend, the day and the number in a
   tooltip, colours from the theme's tokens (dark and light).
   **Cost** is a row's `cost` in its `currency` (`costUsd` from a daemon of before), drawn only when the range has one currency; with two or
   more the chart is replaced by "Costs in more than one currency are not drawn" and the sum of each. A day with an estimate is marked "≈" in
   its title; a day with requests of unknown cost says so in its title and is never titled as $0.00; a range where no cost is known says
   "No cost is known in this range." and draws nothing.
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

## 15. Quota endpoints: the provider is asked how much is left (U4)

Plan: `plans/provider-usage.md` stage U4. Facts: read from OpenRouter's limits page on 2026-12-04 (`plans/openrouter-key-facts.md`); everything
below is built only from them. Sections 10 (the key's credit) is replaced by this one for OpenRouter: the `credit` limit is now one of
several that the same answer gives, and its unit is `credits` (the page says "credits used", never that a credit is a dollar).

### 15.1 The template names a kind

`Template` (`kagent-providers/src/config.rs`, `config/providers.builtin.json`) gains `quota`: optional, the name of a **kind**, never a URL.
One kind exists: `openrouter_key`. A kind is code (`kagent-providers/src/usage/quota/`): the fixed host it may ask (`openrouter.ai`), the
fixed path (`/api/v1/key`), the parser and the mapping. A provider has the kind of its template (`ProviderEntry.template_id`); a provider
added by hand with no template has none. The hook for Copilot is another kind added with its provider; nothing of it is built.

Guard of the request: it goes to the provider's own configured base URL **only when its host is the kind's host**, with that provider's own
key as a bearer, and nothing else of the owner's. The client follows **no redirect** (a key in a header must not travel to another host),
has a 15 s timeout and reads at most 64 KB of the body (more is refused: "answer too large"). Provider calls have no other address guard
(a local provider is allowed, `chooser.md` section 2), so the kind's host check is the guard; it is stricter than the provider calls. A
disabled provider, one with no key or one with no kind is never asked.

### 15.2 When it is asked, and how often

One ask is one HTTPS GET in the daemon's own process (no program is started: `footprint.md` section 1 budget "programs started" is untouched; the
body is under 64 KB). `Schedule` (pure, tested with an injected clock) decides, per provider (the default key only: a named credential is not asked):

| Reason | Asked when | Not before |
|---|---|---|
| Added or tested | the provider was added, enabled or its test ran | at once (but not within 30 s of the last ask) |
| Looked at | the card, the chooser or the Usage page read `GET /api/usage` | the last answer is older than **N = 5 minutes** |
| After a failure | an answer of the provider had status 402, 403 or 429 | 30 s since the last ask |
| In use | a timer, once a minute (stretched by `idle::stretch`: 4 x while idle, 10 minutes at most) | **M = 15 minutes** since the last ask, and the provider is in use |
| Refresh | the owner's button (`POST /api/usage/refresh`) | 30 s since the last ask |

In use: it had a counted answer today, or an answer in the last hour (kept in memory). A provider that is not configured (no key, disabled,
deleted) or not in use is never asked by the timer; "Looked at" and "Added" are the owner's own acts.
Why N and M: the page gives no limit of the key route except a burst limit per IP and asks for exponential back-off; 15 minutes in use is 4
requests an hour per provider, a few hundred bytes each and no process, which is far under the footprint budget (CPU and programs), and a
credit that moves slower than that is shown with its age (15.5). 5 minutes keeps a hovered card from asking again and again.

**Back-off.** Each failed ask (network, status, parse) doubles the wait before the next ask of any reason except the owner's refresh: 1, 2,
4, 8 ... minutes, at most 60; a good answer resets it. The wait and the sentence of the failure are kept (15.6). The agent cannot ask: the
`usage` tool reads the answer already held (15.7).

### 15.3 What is asked, field by field (OpenRouter, `GET /api/v1/key`)

The answer is `{data: {...}}`. Unknown fields are ignored. Every number is checked: it must be finite, not negative and at most 1e12 (money,
credits) or 1e9 (counts); a field that is not is **refused with a sentence** ("`limit_remaining` is negative: not shown") kept in `quota.refused`
and never displayed as a number. A missing `data`, or one that is not an object, is an error (15.6).

| Field(s) | Becomes | Notes |
|---|---|---|
| `limit` (number), `limit_remaining` (number) | Limit `credit` "Credit on this key", unit `credits`, `used = limit - remaining`, `total = limit`, whole hundredths | both needed; `remaining > limit` is refused; `limit_reset` `daily`, `weekly` or `monthly` gives the note "resets daily/weekly/monthly" (any other text: no note; it is never shown) |
| `limit` null (and `limit_remaining` null) | no Limit; `quota.noLimit = true`: the card says "no limit on this key" | never 0 and never 100 % |
| `limit` number and `limit_remaining` null or missing | refused with a sentence | a remainder is not guessed |
| `usage`, `usage_daily`, `usage_weekly`, `usage_monthly`, `byok_usage` (credits) | `quota.usage` `{total, today, week, month, byok}`, information only, no Limit | week is the UTC week from Monday, as the page says |
| `free_model_daily_requests` `{used, limit, remaining?}` | Limit `free-requests` "Free-model requests today", unit `requests`, scope `freeModels`, `total = limit`, `used = min(used, limit)`, `resetsAt` = the next 00:00 UTC | `remaining` is not used (it may be absent): `used` and `limit` decide; `used 1004, limit 1000` is `1000 of 1000`, out, never a negative remainder |
| `effective_budget` (object) | Limit `budget` "Budget", unit `usd` (whole cents), `total = limit_usd`, `used = limit_usd - left`, `left = remaining_usd` or `limit_usd - spend_usd`; `resetsAt` from `resets_at` when it is an RFC 3339 time | `null` or absent: none. `budgets` (the array) is not read. USD, as the page says |
| `label`, `is_free_tier`, `rate_limit`, the rest | not read | `label` never reaches the UI, a prompt or a log |

A **scoped** limit (`scope: freeModels`) applies only to models whose id ends in `:free` (any case). It is shown on the card and the row, it is
left out of the provider's `tightest` (so the ring of a paid model is not red because the free count is spent), and `Gate::blocked` takes the
model: a scoped limit blocks only a model of its scope.

**Out** from an answer: a limit whose `used >= total` has level `out` as in section 3 and feeds the skip-to-fallback (section 12) exactly as a
429-learned one does. It leaves the moment a later answer replaces it with room (the ids `credit`, `free-requests`, `budget` are replaced as a
set by each answer: one that no longer has the field removes the limit).

### 15.4 Errors of the model calls (402, 403, 429), the same page

`error.metadata.limit_source` of a 402 or 403 body becomes a Limit at level `out` (no total, no reset) and one sentence in the error the owner
and the fallback see (the word "out of credit" or "quota" keeps it a quota error for `notice.rs`):

| `limit_source` (status) | Limit id, name | Sentence |
|---|---|---|
| `openrouter_key_limit` (402, 403) | `credit`, "Credit on this key" | "OpenRouter: out of credit on this key, its spending limit is used up (raise it on openrouter.ai/keys)" |
| `openrouter_credits` (402) | `account-credits`, "Account credits" | "OpenRouter: the credits of the account are used up (out of credit; add credits)" |
| `openrouter_in_flight_budget` (402) | `in-flight`, "Budget of running requests" | "OpenRouter: requests that are still running use the whole budget; wait for them (out of quota for now)" |
| `openrouter_guardrail_budget` (403) | `guardrail`, "Guardrail budget" | "OpenRouter: a guardrail budget is spent (out of quota)" |
| `openrouter_workspace_budget` (403) | `workspace`, "Workspace budget" | "OpenRouter: the budget of the workspace is spent (out of quota)" |

Any other value, or none: no Limit from the body, and the old text ("out of credit (HTTP 402)" for a 402). The id `credit` is the same as the
asked one, so the next answer of the endpoint replaces it. A limit from a body ends as in section 3 (10 minutes with no reset).
**429 of OpenRouter**: its own 429 has `X-RateLimit-Limit`, `-Remaining`, `-Reset` with no `-requests` suffix. They are read as the limit
`requests` (section 3.1 reads only the suffixed families, so these were missed). The reset is read by `parse_reset` as before: a number of 1e12
or more is **milliseconds since the epoch** (`1795856400000` is 2026-11-28 09:00 UTC; read as seconds it would be the year 58000). The 429 limit
`rate` takes its reset from `retry-after`, else from that header.

### 15.5 Staleness

Each asked limit carries `askedAt`. Older than **45 minutes** (three asks) it is **stale**: still listed with its age ("asked 52 min ago"),
`stale: true`, never `out` for the gate, never in `tightest`, not red in the ring. A failed ask leaves the last answer in place (it ages).
The card says "asked from OpenRouter 3 min ago".

### 15.6 API and view

`GET /api/usage` rows of a provider with a kind gain `quota`: `{kind: "openrouter_key", askedAt: string | null, stale: bool, noLimit: bool, usage: {total,
today, week, month, byok} | null (credits, numbers or null), refused: [string], error: string | null, backoffSeconds: number | null}`; `error` is a
sentence ("OpenRouter did not answer: HTTP 500", "the key was refused (HTTP 401)", "answer too large"), never a body or a key. `Limit` gains
`scope: "freeModels" | null`, `note: string | null`, `askedAt: string | null`, `stale: bool`; `Unit` gains `credits` (whole hundredths of a credit).
`POST /api/usage/refresh {provider}` asks now: `{asked: true}` or `{asked: false, waitSeconds}` when within 30 s of the last ask; 404 for an unknown
provider, 400 for one with no kind, no key or disabled.

### 15.7 UI, tool

Ring and row bar: the tightest unscoped, non-stale limit. Card and Usage block: each limit as a bar (a credit as "9.40 credits", a budget as
dollars, free requests as "412 / 1000 today, free models (`:free`) only"), the line "asked from OpenRouter 3 min ago" (or "asked ... , old"), "no limit on
this key" for a null limit, the usage of the key as information, the refused sentences, the error with its back-off, and a **Refresh** button
(rate limited by the daemon: too soon, it says "try again in N s"). The `usage` tool reads the held answer, words the same lines, and never asks.

### 15.8 Security

The answer of a provider is untrusted data: strings of it are never rendered as HTML (React text only), never put in a prompt as instructions,
and `label` is not read; numbers are checked as in 15.3; the body is size-limited; no redirect. The key is in the bearer header only: not in a log
line, an error, a view or a test output (tested by searching all of them for a fake key).

### 15.9 Not verified, tests

Not verified: the real endpoint and a real key (no network was used); the kind of key the route needs; the 402 and 403 bodies and the unsuffixed
429 headers are written from the page, not recorded; the reset boundaries of `limit_reset` (only the words are shown). Fixtures are marked "from
documentation (limits page, 2026-12-04), not recorded".
Rust: the mapping of the documented example, null limit, absent fields, hostile numbers, `used 1004 limit 1000`, budget, each `limit_source`, the
millisecond reset, scope in `Gate::blocked`, staleness with an injected clock, the schedule and back-off (injected clock), a fake server on
loopback (host pinned, no redirect followed, size limit, no call when unused or unconfigured, key never in output). Web: the card and ring in dark
and light (`scripts/test-usage-web.py`). Built (2026-12-04): see `IMPLEMENTATION.md`.

## 16. Usage per run and task (H1)

The usage of a workflow run's workers is also kept per run, task, worker and attempt, in the run itself (`workflows.md` section 14). It is
a second count of the same answers: nothing here changes `usage.sqlite`, the counters, the limits or the Usage page. A number a tool does not
report is "not reported", never 0; a cost is only what an answer reported (section 9), never a price from a list (the estimates of
`spend.md` are kept in the counters and the ledger, not in a run).

## 17. Usage of the live voice model (2026-12-12)

The live socket (`kagentd/src/live/`) does not go through the providers client, so it keeps its own meter, `usage/live_meter.rs`.

1. **What is stored.** What the live API reported as used is counted by `UsageHub::count_live` as one request of the live model's
   provider and model, source `voice` (the existing source: the voice brain's turns share it), with input and output tokens and the cost
   of section 9 and `spend.md` section 2: a price on the live model gives an estimated cost, no price is "unknown" (counted in `unpriced`,
   never 0). It adds to the day and month windows, so it is in `day_spent`. The session id is kept in `live_sessions`
   (`usage/live_sessions.rs`), not on the usage row. The table has one row per day, session, provider and model with the seconds the
   session ran and `reported`. The meter flushes at the end of each upstream connection (a roll, a drop, a goAway) and at the end of the
   session: one request per connection that used something.
2. **No double counting.** The meter reads each report as the total of its connection so far (`Counting::Cumulative`) and adds only
   the difference to the last one; a total lower than the last means the counter started over and is new use; a new connection starts
   at 0. NOT VERIFIED: nothing in this repository (code, fixtures, specs) says whether the live API reports cumulative or per-turn
   counters, or whether a resumed connection continues them. Cumulative is the assumption that cannot over-count; `Counting::PerUpdate`
   exists for the day a recorded message shows the other.
3. **Blocked: the field names.** No file of this repository shows the live API's usage message (the Gemini request API's `usageMetadata`
   with `promptTokenCount` and `candidatesTokenCount`, `models.md` section on the Gemini adapter, is another API and is not assumed for
   the live one). `live/protocol.rs::usage_of` therefore reads nothing and returns none; the one place to fill in once a message is
   recorded. Until then every live session is "not reported", and the audio and text split is not stored.
4. **Not reported.** A session that connected and reported no usage is a `live_sessions` row with `reported=0`. `GET /api/usage/report`
   carries these as `liveNotReported: [{day, session, provider, providerName, model, seconds}]`, and the Usage page lists them in the card
   "Live voice: not reported" with the duration and the words "not reported". A session that never connected is not listed.
5. **The page.** Rows of source `voice` carry a small "voice" mark next to the model in the table.
6. **Known gap.** The spend guard does not stop a live session (`spend.md` section 9).
7. **Tests** (`usage/tests_live.rs`, the meter fed directly, amounts made up, not recorded): a cumulative counter once across updates
   and a reconnect; per-update counters; a priced and an unpriced model; live usage in the day's spend; a session without usage listed
   with its duration; a resumed session's seconds. Not tested: a fake live server over the socket (the Python fake `scripts/test-live.py`
   sends no usage message and the repository has no Rust fake).

## 18. Usage of one model

Opened by **Usage** in the menu of a model row (`models.md` section 7.4). A dialog "Usage of <model id>" with the provider's name under it.
No new route: it reads `GET /api/usage/report` (13.1) and keeps the rows of this provider (`<id>` or `<id>#<credential>`) and this model
(the report's `model` is the row's id; `models/x` and `x` are one model). Top to bottom:

1. **Range**: Today, 7 days, 30 days (the default) and the month picker, the same ranges as 13.2.
2. **Totals** of the range: requests, input and output tokens, and **Spent**: one sum per currency with two decimals (below a cent `<$0.01`),
   "≈" and "estimated from the price" when any of it is an estimate, else "reported by the provider"; "<n> requests have no price" ("1 request has no price") with
   **Set a price** (closes this dialog, opens Edit) when `unpriced > 0`; no sum at all when none is known (never "$0.00" for an unknown cost).
   A model of a local provider with no price of the owner's says "A local model costs nothing." instead.
3. **Chart**: the chart of 13.2 with this model's rows, its switch Requests, Tokens, Cost.
4. **By source**: a row for each source that had a request (Chat, Voice, Subagents, Tasks, Other): requests, tokens, cost.
5. **Price now**: from the row (`tokenPrice`, `spend.md` section 1): "Price: $in / $out per million tokens (yours, the provider's list or the
   template)", "Price: free, it runs on this machine or network", or "No price set" with **Set a price**.
6. A link "Open the Usage page" (`/settings/usage`).

States as 13.2: "Reading the usage...", an error with Retry, "Nothing used in this range yet." (the price and the link stay). The report is
read on open, on a change of the range, and again when the counters move (`usageChanged`). Everything from the report is shown as text.

