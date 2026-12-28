# Spec: market watch (F1 to F5 typed holdings, v0.0.3)

Plan: `plans/market-watch.md` (local, not committed). Owner's wish: news and prices of his own watchlist, classified, told at once or in
a digest, with the evidence kept. Optional, **off until the owner switches it on, on the screen**. Terms: `GLOSSARY.md`.
Code: `crates/kagentd/src/markets/`. F4 (the owner's rules, dip and exit context, the backtest) is section 13. F5 (holdings, exchange keys, the
economic calendar) is not in this spec.

## 1. The boundary (enforced in code, with tests)

| Rule | Where it is enforced | Test |
|---|---|---|
| No orders, no keys that can trade. The only keys are a price source's read-only data key (the stock source) and nothing else; there is no field for an exchange or broker key. | `settings.rs` has no such field and `deny_unknown_fields` refuses one; the key store holds one secret kind, `market-data` | `settings::tests::no_field_can_hold_a_trading_key`, `keys::tests` |
| No prediction. Texts are built from facts: a source and a time, a measured number, a rule's name. | `texts.rs` templates only; model output is read as enumerated fields, never as prose | `texts::tests::no_template_predicts` |
| The words "will", "should buy", "should sell", "safe", "guaranteed" never appear in text KAgent produces (alerts, digests, tool results, Telegram answers). A headline is the sources' text: it is always quoted between `“` and `”` and the check skips quoted spans. | `guard.rs`: `forbidden(text)` and `seal(text, basis)`, which every outgoing text passes; a hit drops the offending line | `guard::tests`, `texts::tests::generated_samples_are_clean` |
| Every message that touches a decision ends with what it is based on and "Not advice." | `guard::seal` adds `Based on: <basis>. Not advice.` | `guard::tests::seal_ends_with_basis_and_not_advice` |
| Nothing is fetched while the feature is off. | the runner checks `markets.enabled` before each step; no request is made by `Markets::start` when it is off | `run::tests::off_fetches_nothing` |
| A feed item is untrusted text. It cannot change instructions. | `classify::sanitize` (control characters out, capped, delimited); the answer is JSON read into enumerated fields | `classify::tests::ignore_instructions_changes_nothing` |
| The prompt never holds the watchlist as a whole, holdings or amounts. | `classify::prompt` takes the headline and a fixed list of allowed types only | `model::tests::prompts_hold_no_watchlist` (reads the fake provider's bodies) |
| A model's opinion never makes `now`. | `urgency::decide` takes facts counted by code (distinct sources, the severity type found by keywords or by the model with two sources, a price event); the model's confidence is not an input to `now` | `urgency::tests` |

## 2. Settings (`settings.markets`, config.md section 14)

The whole section is a protected key of the `settings` tool: the owner changes it on the screen only (it decides what is fetched, what may leave
the machine and which channel is used).

```json
{"enabled": false,
 "feeds": {"disabled": ["bbc-business"], "custom": [{"id": "my-1", "name": "Mine", "url": "https://example.org/feed.xml", "kind": "news"}]},
 "thresholds": {"crypto": {"pct": 7.0, "hours": 1}, "stock": {"pct": 4.0, "hours": 24}},
 "rules": [ ...the urgency table, section 7... ],
 "channels": {"now": {"telegram": true, "desktop": true}, "soon": {"telegram": true, "desktop": false}, "digest": {"telegram": true, "desktop": false}},
 "spokenAlerts": false, "quietHours": "23:00-07:00", "eveningAt": "18:00", "maxNowPerHour": 3,
 "localModel": true, "cloudHeadlines": false}
```

- `localModel`: classify with an installed local model. `cloudHeadlines`: when no local model is installed, a cloud model may classify the
  HEADLINE only (never the watchlist, never amounts). Off: no model, matching and types are done by code.
- The stock key is stored in Secret Service (`app=kagent, kind=market-data, id=alphavantage`), file fallback `<config>/market-data.secret` with
  `KAGENT_HOME`; the API never returns it, only `configured`.
- Quiet hours hold every market alert, `now` too (nothing wakes the owner by default); held alerts go into the morning digest.
- Ranges: `pct` 0.5..50, `hours` 1..168, `maxNowPerHour` 1..20, at most 200 assets, 20 custom feeds.

## 3. The watchlist (`<config>/markets.json`)

`{"schemaVersion": 1, "assets": [{"ticker": "BTC", "name": "Bitcoin", "aliases": ["bitcoin", "xbt"], "class": "crypto"}]}`; `class` is `crypto` or
`stock`; tickers are unique, 1 to 12 letters, digits, `.` or `-`. `deny_unknown_fields`. A shipped alias table (`markets/data/aliases.json`) adds the usual
names of common tickers (it is used for matching only; an owner's own aliases come first). Edited on the screen (`PUT /api/markets/watchlist`).

## 4. Feeds (F1)

- **Reader** (`feed_parse.rs`, `xml.rs`): RSS 2.0 and Atom 1.0 by a small tolerant tokenizer written for this (no dependency). Tolerates: a byte-order
  mark, CDATA, entities (named, decimal, hex), unclosed or mismatched tags, missing dates, relative links (resolved against the feed address or
  `xml:base`), a link in Atom's `href`, an item without a title (dropped), items over 4 kB of text (the summary is cut at 600 characters), more than
  200 items (the first 200). Dates: RFC 2822 and RFC 3339.
- **Fetch** (`fetch.rs`): through the web transport and its egress guard (`web.md` section 1), GET, redirects by hand (5), 15 s, body cap 2 MiB
  (`web::MAX_BODY`); `If-None-Match` and `If-Modified-Since` from the last answer, a 304 is "no change"; **at most one fetch per feed per 5 minutes**
  (a clock the tests drive); a failing feed backs off (5, 10, 20, 40 minutes, at most 2 hours) and the page shows why.
- **Starter list** (`markets/data/feeds.json`; the page lists them with switches; a feed that does not answer or forbids reading is left out). Each
  has `id, name, url, kind, note`. Checked once on 2026-11-29 with one plain unauthenticated GET each (`curl`, client name `feedcheck`):

  | id | Feed | Result | Terms note |
  |---|---|---|---|
  | `fed-press` | Federal Reserve press releases `https://www.federalreserve.gov/feeds/press_all.xml` | 200, RSS, ETag | published at federalreserve.gov/feeds; public information |
  | `ecb-press` | ECB press `https://www.ecb.europa.eu/rss/press.html` | 200, RSS | published by the ECB for syndication; source to be named |
  | `boe-news` | Bank of England news `https://www.bankofengland.co.uk/rss/news` | 200, RSS | published RSS of the Bank |
  | `sec-press` | SEC press releases `https://www.sec.gov/news/pressreleases.rss` | 200, RSS, ETag | the SEC's fair-access rule (at most 10 requests a second; we make one per 5 minutes) |
  | `cointelegraph` | Cointelegraph `https://cointelegraph.com/rss` | 200, RSS | published RSS; headlines and links only are kept |
  | `decrypt` | Decrypt `https://decrypt.co/feed` | 200, RSS | published RSS; headlines and links only |
  | `bbc-business` | BBC News business `https://feeds.bbci.co.uk/news/business/rss.xml` | 200, RSS | the BBC's feeds are for personal, non-commercial use |
  | `guardian-business` | The Guardian business `https://www.theguardian.com/uk/business/rss` | 200, RSS, ETag | published RSS; personal use, headlines and links |
  | `cnbc-markets` | CNBC `https://search.cnbc.com/rs/search/combinedcms/view.xml?partnerId=wrss01&id=10001147` | 200, RSS | published RSS; personal use |

  Left out: CoinDesk (`https://www.coindesk.com/arc/outboundfeeds/rss/` answered 308 to `/arc/outboundfeeds/rss`; the one allowed request was not
  repeated against the target, so it is not shipped). Only headline, link, a summary of at most 600 characters and the date are kept; no article
  body is stored.
- **Add and Test**: the owner adds an address (`POST /api/markets/feeds/test {url}` makes one fetch through the same transport and answers the
  feed's title, the number of items and the newest headline, or why not). The add is `PUT /api/settings {"markets": {"feeds": {"custom": [...]}}}`.
- **Dedupe and clusters** (`cluster.rs`, pure): a title is normalised (lower case, accents and punctuation out, stop words out, simple plural
  stemming, tokens of 2+ characters); two items are one story when the Jaccard similarity of their token sets is at least 0.6 (0.5 when one is a
  subset of the other with 4+ tokens) and their times are within 12 hours. The event keeps every source (feed name, link, title, time); `sources`
  counts distinct feeds (a feed repeating itself counts once).
- **Matching** (`matching.rs`, pure): tickers match as upper-case whole words (and `$TICKER`; a ticker of 1 or 2 letters only with `$`); names and
  aliases match case-insensitively on word boundaries. Macro tags by phrase lists: `rates`, `inflation`, `regulation`, `exchange_failure`, `hack`,
  `war`, `sanctions`; each tag touches classes (`rates` and `inflation`: all; `regulation`, `exchange_failure`, `hack`: crypto; `war`,
  `sanctions`: all). An event "touches the watchlist" when it names a watched asset, or has a tag that touches a class the watchlist holds.

## 5. Prices and history (F2)

- **Trait** `PriceSource` (`prices.rs`): `quotes(&[Asset])` and `daily(&Asset, days)`; each returns what the source said and when. A source has a
  budget (requests per minute, per day), checked by the poller before a call.
- **Crypto: Kraken public market data** (`kraken.rs`), no key. Chosen because its public REST endpoints need no key or account, are reachable from
  Europe and answer many pairs in one call (`Ticker?pair=XBTUSD,ETHUSD`), and give daily candles (`OHLC?interval=1440`, up to 720). Documentation read
  on 2026-11-29: `https://docs.kraken.com/api/docs/rest-api/get-ticker-information` and `.../get-ohlc-data`. **Terms and limits**: the documentation
  states no figure for unauthenticated calls (the call counter of its guide is for keyed calls); KAgent keeps to at most 20 requests a minute, one
  poll of all crypto in one call every 60 s, and backs off on `EAPI:Rate limit exceeded` or a 429/5xx. It uses market data only; Kraken's terms are
  not accepted by any account because none is used. Ticker to pair: `BTC` to `XBTUSD`, others `<TICKER>USD`; the answer keys are normalised
  (`XXBTZUSD` to `XBTUSD`). A pair Kraken does not know answers `EQuery:Unknown asset pair`; that asset shows "no quote".
  - Recorded on 2026-11-29 with three plain GETs (`curl`, client name `pricecheck`): `Ticker?pair=XBTUSD,ETHUSD`, `OHLC?pair=XBTUSD&interval=1440`
    (721 candles, the last one still open) and `Ticker?pair=NOSUCHPAIR`. Fixtures are in `markets/fixtures/` marked "recorded 2026-11-29".
- **Stocks: Alpha Vantage** (`alphavantage.rs`), needs the owner's free key (`https://www.alphavantage.co/support/#api-key`), disabled until it is set.
  Written from its documentation only (`https://www.alphavantage.co/documentation/`: `GLOBAL_QUOTE` and `TIME_SERIES_DAILY`, `outputsize=compact`
  gives 100 days); fixtures are "from documentation", not recorded. **Terms and limits** (support page, read 2026-11-29): 25 requests a day on
  the free key, the quote endpoint updates at the end of each trading day, real-time and 15-minute data are premium. So every stock quote is labelled
  "delayed" (end of day), the poller makes at most one request a minute and 25 a day (counted in the store and kept over a restart), one request per
  stock per day, and history is loaded once per stock (a request) and then extended from the daily quote. Error bodies (`Note`, `Information`, `Error
  Message`) are read as "limit reached" or "unknown symbol", never as data.
- **Poller** (`poll.rs`): nothing while `enabled` is off; crypto every 60 s, stocks once a day after the US close (22:30 local) and at start when the
  last quote is older than a day; per-source budget and backoff (60 s, doubling, at most 30 minutes); a quote older than 2x its interval is shown
  as stale. Quotes are kept 48 hours in `markets.sqlite` (`quotes`), daily candles forever (`daily`, one row per asset and day).
- **Sparkline**: the last 30 daily closes; the page draws them (`GET /api/markets/watchlist`).
- **Thresholds** (`thresholds.rs`, pure): per class `pct` and `hours` (defaults crypto 7 % in 1 h, stock 4 % in 1 day); a move beyond it on a watched
  asset raises a `price` event (urgency by rule `price-threshold`, section 7), at most one per asset and direction per 4 hours.

## 6. Classification (F3)

- **Decision model first** (`decision.rs`; `decision.md` section 6): with `decisionModel` set, and its provider allowed by the same local or
  cloud rule (`localModel` for a local one, `cloudHeadlines` for another), the headline is labelled by four pick-one questions and the opinion
  says `decision`. Empty, not allowed or any error: the chat path below, unchanged; the reason of an error is logged at most once per 10 minutes.
- **Model** (`classify.rs`, `model.rs`): a local model first. The installed Ollama model is chosen from the shipped local-models list (a `chat` model
  that is installed, the recommended one first, else any installed non-embedding model); call `POST /api/chat` with `format: "json"`, temperature 0,
  4096 context, 160 tokens; else a `chat` model of KAgent's llama.cpp router (the smallest first), asked through the provider layer with
  the classification as a JSON schema (`local-models.md` section 13C.3). No local model and `cloudHeadlines` on: the fast model of the settings when it is not local, as an OpenAI-compatible
  call. Neither: no model call (types and matching come from code).
- **Prompt**: instructions, then the headline between `<headline>` marks, nothing else: no watchlist, holdings, amounts or summary. The headline is
  sanitised (control characters out, the marks themselves out, 300 characters) and the prompt says the headline is data. Answer, JSON only:
  `{event_type, assets, direction: negative|positive|unclear, scope: asset|sector|market, novelty: new|follow-up, confidence: 0..1}`; read tolerantly
  (code fences, text around the object, a missing field is `unclear`/`new`/0, an unknown `event_type` is `other`, tickers are kept only when they are
  on the watchlist). A model that does not answer is a note "not classified" and the code's answer stands.
- **Types**: `exchange_failure`, `hack`, `emergency_rate`, `trading_halt`, `bankruptcy` (the severe ones), `rates`, `inflation`, `regulation`,
  `earnings`, `war`, `sanctions`, `other`, and the noise types `opinion`, `prediction`, `sponsored`. Code finds a type from phrases first
  (`type_hints`); the model's type is used when code found none, or to add a severe type.
- **Check against the tape** (`tape.rs`, pure): for each matched asset with stored quotes: the change over the last hour and the normal hourly range
  (the median absolute hourly change of the stored quotes); the note says `moved`, `quiet` or `no data` as it is ("BTC -0.4 % in the last hour; its
  normal hourly move is 0.6 %: no unusual move"). A scary headline with no move and a move with no headline are both said so. The tape never raises
  urgency by itself; it is evidence.

## 7. Urgency (F3), an editable table (`urgency.rs`, pure)

Facts the code counts: the event's `types` (code, plus the model's), `sources` (distinct feeds), `touches` (watchlist asset or a tag that touches a class
held), `scope_market` (a macro tag, or the model says market scope), `price` (a `price` event). Rules are evaluated in order, the first match wins:

| id | urgency | when |
|---|---|---|
| `noise` | `drop` | type `opinion`, `prediction` or `sponsored` |
| `severe` | `now` | a severe type, 2 or more sources, the first report at most 180 minutes old, and it touches the watchlist or is market-wide |
| `price-threshold` | `now` | a `price` event on a watched asset, at most 60 minutes old |
| `severe-single` | `soon` | a severe type with one source (waits for a second) |
| `relevant` | `soon` | touches the watchlist, novelty is not a follow-up |
| `other` | `digest` | anything else |

Rows are `{id, urgency, types[], minSources, touches, price}`; the owner edits and reorders them on the page. Validation refuses a `now` row that has
neither `price: true` nor both a non-empty `types` and `minSources >= 2` ("a model's opinion alone never makes now"). An event is re-evaluated when a
source is added. An event keeps its evidence: sources with links, the numbers (tape, threshold), the rule that gave its urgency (`why`).

## 8. Telling the owner (F3)

- **`now`**: the channels of `channels.now`: Telegram (a card with the headline, the sources with links, why, and the buttons **Details** and **Mute
  this for 4 h**), a desktop notification, and a spoken line only when `spokenAlerts` is on and a voice exists. At most `maxNowPerHour` (3) in any
  rolling hour; further ones fold into a single "N more market alerts" message sent when the window has room (it counts as one). Quiet hours: held,
  and shown in the morning digest. A muted topic (an asset or a tag, 4 hours, kept over a restart) lowers its events to `digest`.
- **`soon`**: one digest message every 2 hours between the end of the quiet hours and their start, only when there is something new (the first pass after the feature is switched on starts the clock).
  If the morning report of the calendar did not take the block, market watch sends its own morning summary 90 minutes after the quiet hours end.
- **Backlog**: an item older than 24 hours at first sight is dropped; an event whose first report was more than 6 hours old when first seen is listed but never told as `soon`. The rule table also bounds `now` by age
  (180 minutes for a severe event, 60 for a price move), so a story that resurfaces never wakes anyone.
- **`digest`**: a block in the morning report (`calendar.md` section 6: lines after the reminders, when the feature is on; also what was held
  overnight) and an evening summary at `eveningAt`, through the channels of `channels.digest`.
- Every text passes `guard::seal` (section 1). Event texts: `Market alert: “<headline>” (<n> sources). Why now: <rule note>. <tape note>`, then the
  links, then `Based on: <sources and numbers>. Not advice.`
- **Telegram** (`bots.md` section 11): `/markets` (the watchlist with last price and change) and `/events` (the latest events by urgency).
- **Tool** `market {action: watchlist | events | quote | history, asset?, hours?, days?, limit?}` (tools.md section 33, group `agent`, read-only): reads
  the store, never fetches; when the Brain is a cloud model it asks first (the answer goes to that provider). Off: says the feature is off.

## 9. API (api.md section 25)

`GET /api/markets` (state, counts, last fetch times, sources and their notes), `GET/PUT /api/markets/watchlist` (with
quotes and sparklines on GET), `GET /api/markets/events?urgency=&asset=&type=&limit=`, `GET /api/markets/events/{id}`, `POST /api/markets/events/{id}/mute`,
`POST /api/markets/feeds/test {url}` (an owner's click: it makes its one fetch even while the feature is off; the watcher itself never fetches while off), `PUT /api/markets/stocks-key {key}` and `DELETE`, `POST /api/markets/refresh` (a run now, still within the
per-feed 5 minute rule).

## 10. UI

The **Markets** view is a tab of the Alerts view (`Alerts | Markets`), not a tenth sidebar entry: the sidebar, shell, work, health, tracker and tickets
suites count the nine entries (`sidebar.md`, amendment of 2026-11-29). It shows: the watchlist with price, change, "delayed" and a sparkline; the event
stream with filters (urgency, asset, type); and each event's evidence (sources with links, numbers, why). Off: one line pointing to Settings ->
Markets. Settings -> Markets (`ui-settings.md` section 20) has three sub-pages. **Markets**: on or off, the watchlist, the currency of a total.
**News and prices**: feeds (the starter list with switches, add, Test), the stock key. **Alerts**: thresholds, the urgency table, channels per urgency,
quiet hours, the local-model switch. While market watch is off, a sub-page says so and links to the switch.

## 11. Tests (no network)

Feeds: recorded excerpts of the Fed, SEC and BBC feeds, an Atom fixture, malformed, CDATA, relative links, missing dates, a huge item; conditional
requests and the 5 minute rule against the loopback fake; the cluster table; matching by alias, ticker and tag; Kraken and Alpha Vantage fixtures;
budgets and backoff with a fake clock; thresholds; classification with a fake provider (the received bodies hold no watchlist); "ignore..." headlines;
urgency per rule with a fake clock; the alert cap, folding, quiet hours and mutes; the forbidden words over all templates and generated samples;
off fetches nothing. Web: `scripts/test-markets-web.py`, dark and light.

## 12. Not in scope

Orders of any kind; any key that can trade; scraping behind a login; price forecasts. From F5 (section 14) only holdings the owner types in exist; exchange or broker keys of any kind, imports, the economic calendar, tax reports and currency conversion are not built.

## 13. The owner's rules, context from history, the backtest (F4)

Plan: `plans/market-watch.md` sections 5 and 7. Code: `rules.rs` (the rule, its text, validation, the file), `measure.rs` (the conditions, pure), `evaluate.rs`
(when a rule is looked at, the gate, the alert), `backtest.rs` (the walk and its numbers, pure), `context.rs` (the lines of an alert), `rules_http.rs`.
These are the **owner's** rules about prices, not the urgency table of section 7 (which rates news). KAgent never says buy or sell here: an alert says
which rule of the owner fired and the numbers.

### 13.1 What history there is, and what a rule cannot express yet

Rules read the stored **daily** candles (`daily`, one row per asset and UTC day, kept for good; Kraken gives up to 720 days, Alpha Vantage 100) and the
latest quote (kept 48 hours). Nothing else: there is no new data source. So:

- The resolution is a day. A rule has no hour or minute windows (the thresholds of section 5 already watch the hour). A price is a **close**; "high" is
  the highest daily **close** in the window (not the intraday high), so live evaluation and the backtest read the same numbers.
- History is as long as the source gave and the daemon has been running: a crypto asset has up to about 2 years at first, a stock about 100 days
  (about 70 trading days), so "200-day average" on a stock cannot be evaluated yet and says so ("needs 200 days of history; has 98").
- Position gain or loss and the distance from the owner's stop are expressible since F5 (14.5). Not expressible yet: a trailing stop from the owner's own entry date (`drawdown` with a window is the
  nearest), intraday rules, rules on two assets, news in a rule.
- Prices are in the source's quote currency (USD for Kraken and Alpha Vantage); there is no conversion. Days are UTC days. No market hours: a stock has no
  candle on a weekend or a holiday and that is not a gap.

### 13.2 The rule

Stored in `<config>/market-rules.json` (`{"schemaVersion": 1, "rules": [...]}`, `deny_unknown_fields`, written by write-and-rename), **not** in
`settings.json`, so the `settings` tool cannot reach it at all. Its state (armed, last fired, last reading) is in the store (`meta`, key `rule:<id>`).

```json
{"id": "r1", "name": "ETH deep dip", "ticker": "ETH", "condition": "drawdown", "value": 20, "days": 90, "cooldownHours": 24, "enabled": false}
```

| condition | meaning (the value is `v`, the window `d` days) | `v` | `d` |
|---|---|---|---|
| `drawdown` | the price is at least `v` % below the highest close of the last `d` days | 0.5 to 95 | 2 to 400 |
| `fall` | the price is at least `v` % lower than the close `d` days ago | 0.5 to 95 | 1 to 400 |
| `rise` | the price is at least `v` % higher than the close `d` days ago | 0.5 to 1000 | 1 to 400 |
| `price_below` | the price is at or under `v` | above 0 | not used |
| `price_above` | the price is at or over `v` | above 0 | not used |
| `below_average` | the price is at least `v` % under the average close of the last `d` days (`v` 0 means just under) | 0 to 95 | 2 to 400 |
| `above_average` | the price is at least `v` % over that average | 0 to 1000 | 2 to 400 |
| `volatility_ratio` | the standard deviation of the daily changes of the last `d` days is at least `v` times that of the `d` days before | 1.1 to 20 | 5 to 200 |
| `volume_ratio` | the volume of the last closed day is at least `v` times the average daily volume of the `d` days before it | 1.1 to 100 | 2 to 200 |

- `name`: the owner's own words, 1 to 60 characters, no control characters. `ticker`: on the watchlist (upper-cased). `cooldownHours`: 1 to 720
  (default 24). At most 100 rules, 10 per asset.
- **Off until the owner switches it on.** A rule is created off (a `enabled` in the create body is ignored and said so); an edit of any field switches it off
  again (what was backtested is what runs); `PUT .../enabled` turns it on. Only the owner's API does any of this (13.8).
- **Text form** (the tool's ad-hoc backtest, and a line the page shows): `ETH drawdown 20% 90d`, `BTC price_below 50000`, `SOL below_average 0% 200d`,
  `BTC fall 15% 7d cooldown 48h`, `BTC volatility_ratio 2x 30d`. After the ticker and the condition: the number (`%`, `x` or plain), a window `<n>d`,
  `cooldown <n>h`, in any order. The text is **typed by the owner or composed by the model from the owner's words**; it is parsed, never executed, and
  no feed text can reach it (13.7).
- **Validation sentences** (each refused rule names the field): `give a name of 1 to 60 characters`; `the name has a control character`; `X is not on the
  watchlist`; `condition: one of drawdown, fall, ...`; `value for drawdown is 0.5 to 95 (percent)`; `days for drawdown is 2 to 400`; `price_below has no
  window: leave days out`; `cooldown is 1 to 720 hours`; `at most 10 rules for one asset` / `at most 100 rules`; `no rule r9`; and for the text form
  `read it as: TICKER condition value [Nd] [cooldown Nh]; for example ETH drawdown 20% 90d`.

### 13.3 Evaluation

- **When**: at the end of each price pass (`poll_prices`, section 5), for every enabled rule whose asset got a new quote in that pass. Nothing while the
  feature is off; the clock is the module's `Clock`, so the tests drive it. A rule on an asset with no quote or a stale one (a live quote older than 15
  minutes, a delayed one older than 4 days) is **not evaluated** and says why on the list.
- **Data**: the series is the closed daily candles before the quote's UTC day, then one point for that day with the live price in place of the open
  candle (so the live reading and the backtest, which uses each day's close, mean the same thing). Candles with a close that is not finite or is zero or
  negative are dropped before anything is computed.
- **Gaps, splits, missing days**: a window counts calendar days and needs at least 60 % of them present and history that reaches back to its start
  (within 3 days); else the reading is "not enough history" and the rule is neither true nor false. A reference close (`fall`, `rise`) is the last close at
  or before the target day and at most 4 days older than it; else no reading. A change between two neighbouring candles more than 4 days apart is not a
  daily change: volatility skips it. A hole in the data is therefore **never** read as a price move. A split that the source did not adjust shows as a
  drop and is not detected: the rule fires on it, and the numbers in the alert let the owner see it.
- **Gate**: a rule fires when its condition is true, it is **armed** and its cooldown is over; firing disarms it; it arms again when the condition is
  evaluated false (a "not evaluated" changes nothing). So a price that stays under the line gives one alert, then silence, not one per cooldown. Enabling
  a rule that is already true does not fire it: it waits to be armed. The cooldown is real time live and whole days (at least 1) in the backtest.
- **Alert**: a fired rule makes an event of kind `rule` (id `rl_<rule>_<ts>`), urgency `now` set by code (the owner wrote the rule; the table of section 7
  is for news), rule `owner-rule`, why `your rule “<name>” fired: <condition in words>`, `numbers` = the context block (13.4). It goes through the existing
  path (`announce`): the cap of `maxNowPerHour`, folding, quiet hours, mutes of the asset, the channels of `channels.now`, `guard::seal`
  with basis `your rule “<name>” and the daily history stored from <source>`. No new rate limit and no new channel.

### 13.4 The context block (dip and exit context)

`numbers` of the event, one line each, all from stored history, each number defined here. `P` is the live price, `D` the window.

1. **Reading**: the condition's own number, as a sentence: `drawdown`: `ETH 1,830 is 22.4 % below its highest close of the last 90 days (2,358 on 2026-09-02)`
   (`(high - P) / high * 100`); `fall`/`rise`: `ETH 1,790 is 5.3 % higher than its close 7 days ago (1,700 on 2026-11-23)`; `below_average`/`above_average`: `ETH 1,830 is 12.9 % under its
   average close of the last 200 days (2,100)`; `price_*`: `BTC is at 49,800; your line is 50,000`; `volatility_ratio`: `ETH: daily changes over the last 30
   days vary 2.3 times as much as in the 30 days before (1.4 % against 0.6 %)`; `volume_ratio`: `ETH: volume of 2026-11-29 was 3.1 times the average of the 30
   days before it`.
2. **History used**: `Stored history: 1,461 daily closes, 2022-11-30 to 2026-11-29.` (count of valid candles).
3. **Past cases**: the backtest (13.5) of this same rule over the stored history **ending yesterday** (today's firing is not a past case):
   `Same rule in that history: 9 times.` The sample size is always shown. Under 5 cases: `Only 3 past cases: too few to say anything.` and no outcome line.
4. **What followed**, for 5 and 20 days (1 day too in the backtest table, not in the alert): `After 5 days (9 cases): higher 5, lower 3, equal 1; median
   +2.1 %, worst -18.4 %.` Cases whose horizon was not complete or whose price at the horizon is missing are left out of that horizon's count and the line says
   `After 20 days (7 of 9 cases had data after them): ...`; under 5 such cases: `After 20 days: only 4 of 9 cases had a close 20 days later; too few to say anything.`
   Then, when there are 5 or more cases: `Deepest close below the price of the day it fired within 20 days: -18.4 % (worst of the cases that have 20 days after them).`
   Prices are written as the rest of the module writes them (`texts::price`: `1,830` from 1,000 up, two decimals from 1, four below).
5. **Closing line**: `Daily closes only, no fees or slippage. Past cases are not a forecast.` Then `guard::seal` adds the basis and `Not advice.`

For an exit rule (`rise`, `price_above`, `above_average`) the same lines apply: the reading says how far above, and "what followed" reads as what the
price did after past occasions. KAgent does not label a rule as dip or exit; the owner's name for it is the label.

### 13.5 The backtest

- **Input**: a rule (stored or ad hoc, enabled or not) and the stored candles of its asset (at most 5000 days; an ad-hoc rule is not saved and changes
  nothing). The asset must be on the watchlist.
- **The walk, without look-ahead**: for each candle `i`, oldest first, the reading is computed from `candles[..=i]` **only** (the function is given that
  slice, never the whole history), at the close of day `i`, with the same `measure` function and the same gate as live (cooldown in whole days). A fire
  at `i` is recorded with its day, close and reading text.
- **Outcomes**: for horizons 1, 5 and 20 days, the outcome of a fire at day `t` is the change from its close to the first stored close on or after
  `t + h` days and at most 4 days after that target; a fire with no such candle (too recent, or a hole) has **no outcome** for that horizon and is
  counted in `missing`. Per horizon: `n`, higher, lower, equal (|change| under 0.05 % is equal), and the distribution: min, p25, median, p75, max in
  percent (linear interpolation; with fewer than 5 cases `tooFew: true` and the numbers are still given as a list of the changes). **Worst case**: the
  deepest close below the fire's close within the next 20 days (`worstDrawdown20`, percent) over all fires, and the single worst 20-day outcome.
- **Result**: `{ok, rule (as text), asset, firstDay, lastDay, candles, skipped, fires: n, fireList [{day, close, reading}] (at most 200, newest last),
  horizons: [...], worstDrawdown20, series: [{day, close}] (at most 400 points, thinned evenly, for the chart), notes: [...], limits}`.
- **Edge cases, each a sentence, never a crash or an "infinite percent"**: no candles: `there is no stored daily history for X yet; it is read from the price
  source after market watch is switched on`; fewer candles than the window needs: `needs N days of history; has M` with 0 fires; a single point: the same;
  a constant price: drawdown 0, ratios with a zero denominator give no reading (`the price did not move in the window; a ratio needs movement`); a zero
  or negative reference or average: no reading; NaN or infinite candles: skipped and counted in `skipped` (`2 candles with an unusable price were left
  out`); no fires: `the rule would not have fired in N days` (a zero is a result).
- **Limits said on every result** (the page, the tool, the API `limits` field): `Past daily closes only. Fees and slippage are not modelled. A past
  result is not a forecast. Not advice.`

### 13.6 The `market` tool

`market {action: ... | rules | backtest}`, still read-only (section 8): `rules` lists the owner's rules (id, name quoted, the rule in words, on or off, last
fired, the current reading or why there is none), sealed; `backtest {rule_id}` or `backtest {rule_text}` runs 13.5 for a stored rule or an ad-hoc text
and **saves nothing**. There is no action that creates, edits, enables, disables or deletes a rule; the model that wants one tells the owner to use the page.
The rule name is shown between `“` and `”` like any quoted text. The tool is in `NEVER` for outside agents, so the agent API cannot reach it either.

### 13.7 Security and privacy

- Feed text, headlines, and an instrument's name or aliases from a provider are untrusted data: a rule is built only from the owner's fields; its words in
  alerts are made from the ticker, the condition, numbers and the owner's own name for it, never from a feed or a provider name. The context block holds
  numbers, the ticker, days and the owner's rule name (quoted). A test puts an instruction in an instrument's name and a headline and finds neither in
  any rule text, context block or tool result.
- The rule file holds no key, amount or holding: a rule on a position (14.5) holds a percent or an amount the owner chose as a threshold, never a quantity, a cost or a total. A cloud Brain gets rules and backtests only after the same ask-first as the rest of the
  tool (section 8).
- Rule texts and results pass `guard::seal`, so the forbidden words (section 1) never appear in KAgent's words; wording is `fired`, `is below`, `after 5
  days: higher 5, lower 3`, never `will`, `should`, `safe`, `buy the dip`.

### 13.8 API (api.md section 25) and the owner-only boundary

`GET /api/markets/rules`, `POST /api/markets/rules` (created off), `PUT /api/markets/rules/{id}` (an edit switches it off), `PUT /api/markets/rules/{id}/enabled
{enabled}`, `DELETE /api/markets/rules/{id}`, `POST /api/markets/rules/backtest {ruleId}` or `{rule: {...fields}}` (not saved). All are in the owner's
table of `server.rs`, so an agent token is refused with 403 by the walk of `agent_api/tests_walk.rs`; the `settings` tool has no key for them; the
`market` tool has the read actions only (`rules`, `backtest`, and since F5 `holdings`, 14.7). Tests: `rules::tests::only_the_owner_can_write_rules`.

### 13.9 UI

The Markets view gets a **Rules** card under the watchlist: the list (name, the rule in words, state switch, last fired, current reading), the form
(asset, condition, value, window, cooldown, name; inline validation with the sentences above; saved off), a **Backtest** button per rule and in the form (an
unsaved draft can be backtested), which shows a small table (fires, per horizon n, higher, lower, equal, median, worst; worst drawdown within 20 days),
the closes as a line with the fire points marked (the page's existing `Spark`, extended; no chart library), and the line "Fees and slippage are not
modelled. Past daily closes only. Not advice." Empty, loading and error states; the card stacks at narrow width.

### 13.10 Tests (no network)

Invented price series in a temporary home and a fake clock; each condition with a known answer; the gate (arming, cooldown, enabling while true); gaps and
holes; the no-look-ahead test (a history whose last day is a crash that changes the answer for every earlier day if the walk peeks); division by zero,
empty, a single point, constant, NaN and negative closes; context numbers on a known series (including "too few"); the alert text clean of the forbidden
words; the owner-only boundary (agent token, `settings` tool, `market` tool); the web suite `scripts/test-markets-web.py`.

## 14. Holdings the owner types in (F5, first half)

Plan: `plans/market-watch.md` F5. Code: `amount.rs` (the fixed-point number), `holdings.rs` (lots, the position, the sums), `store_holdings.rs`, `holdings_http.rs`,
`holdings_text.rs` (the tool), and the position conditions in `rules.rs` and `measure.rs`. **Not built, and not stubbed**: exchange or broker keys of any kind (read-only
too), an import from an exchange or a broker's file, the economic calendar (no data source is chosen), tax reports, any order. (Currency conversion: 14.11, off until the owner turns it on.) KAgent never
trades and never says buy or sell as its own advice: the section 1 words and `guard::seal` apply to every text here.

### 14.1 The holding record

The owner enters what he holds per watched asset as **lots**: a lot is `{quantity, price, date?, note?}` (what he bought, at what price, when). One lot with the
average price is the simple case; several lots are several buys. The **average buy price is computed** (total cost over total quantity) and shown; it is never typed
separately. The currency of a position is the asset's quote currency (today `USD` for both price sources, `texts.rs` names it in one place); there is no
field for a currency, and no conversion unless the owner turns on 14.11.

| Field | Rule | Refusal sentence |
|---|---|---|
| `ticker` | on the watchlist when a lot is added (upper-cased) | `X is not on the watchlist: add it in Settings -> Markets first` |
| `quantity` | a decimal above 0, at most 8 decimals, at most 1,000,000,000 | `quantity is a number above 0 with at most 8 decimals` / `quantity is at most 1000000000` |
| `price` | the price paid per unit: above 0, at most 8 decimals, at most 1,000,000,000 | `price is a number above 0 with at most 8 decimals` / `price is at most 1000000000` |
| `date` | optional `YYYY-MM-DD`, not after today (UTC) | `date is a day like 2026-11-30, not in the future` |
| `note` | optional, at most 120 characters, no control character | `the note is at most 120 characters without control characters` |
| `stop` | per position, optional: a price above 0, same limits as `price`; only while the position has a lot | `stop is a number above 0 with at most 8 decimals` / `set a stop on a position you hold` |

At most 50 lots per asset and 500 in all (`at most 50 lots for one asset`, `at most 500 lots`). Numbers are typed as **text** (`"0.00012345"`): a JSON number is read
through its own digits, and one in exponent form (`1e-7`) is refused with the same sentence; `NaN`, `Infinity`, a sign, a thousands comma, a unit and empty text are
refused. **Number type, and why**: a quantity or a price is an integer count of 10^-8 (`i64`, 8 decimals is a satoshi, the finest unit any listed coin trades in);
a cost, a value and a gain are `i128` in 10^-16, the exact product of two such numbers, so a lot of 0.00012345 BTC keeps every digit and sums have no rounding drift.
The f64 of the price sources is turned into that integer once (`round(price * 10^8)`) at the edge. Equality of money is integer equality; the **only** floats are
percents shown to one decimal and the rule thresholds the owner typed as floats (14.5 says how each is compared).

Stored in the market store `<data>/markets.sqlite` (tables `lots`, `stops`), the same file as quotes and events, never in `settings.json`, never in a rule, never in
`markets.json`. The file and its `-wal` and `-shm` are set to `0600` when the store opens (the store set no mode before; holdings are the most private data of the
module, so this is stricter, and a test pins it). `prune` never touches holdings; a holding stays when its asset leaves the watchlist (the row says `not on the
watchlist: no price`). Editing and deleting is the owner's: one lot, or a whole position with its stop.

### 14.2 What is computed, and how it is rounded

Per position, from its lots: `quantity` = sum; `cost` = sum of quantity x price per lot; `average price` = cost / quantity rounded half away from zero to 8
decimals. With the last quote `P` (turned to 10^-8 as above): `value` = quantity x `P`; `gain` = value - cost; `gain %` = gain / cost x 100 (one decimal); `day change`
= value - value at the row's reference price (the reference of the watchlist's change, section 5, so the percent is the row's own), and its percent is the row's.
**Money is shown rounded half away from zero to 2 decimals** (cents), computed from the exact integers, never summed from rounded parts: a total is rounded once.
Prices and the average price are shown with at least 2 and at most 8 decimals, trailing zeros trimmed down to 2.

**Totals are per quote currency**, never converted: for each currency `{positions, counted, notCounted, cost, value, gain, gainPct, dayChange}`. A position is
**counted** only when its price is current (14.3); `cost`, `value` and `gain` of the total cover the counted positions only, and `notCounted` says how many were left out, so a
stale price never enters a number that reads as now.

### 14.3 No price, a stale price

A price is **current** when its quote is at most 15 minutes old, or 4 days old when the source says it is delayed (the gate of rules, 13.3, one definition).
- No quote: the position shows its quantity, average price and cost, `no price yet`, and no value, gain or day change.
- A quote that is not current: value and gain are shown as **`as of <age> ago`** (`as of 3 days ago`), in a muted style with a `stale` mark, the day change is not shown, and the
  position is not in the totals. It is never worded as current.
- A delayed quote that is current says `delayed: close of <day>`, as the watchlist does.
- A quote that is not a finite price above 0 counts as no price.

### 14.4 The page, the API and who writes

All routes are in the owner's table of `server.rs` (an agent token gets 403 from the walk of `agent_api/tests_walk.rs`); the `settings` tool has no key for holdings
and the `market` tool has a read action only (14.7). The routes: `GET /api/markets/holdings` -> `{positions: [...], totals: [...], limits}`; `POST /api/markets/holdings
{ticker, quantity, price, date?, note?}` adds a lot (201, the position); `PUT /api/markets/holdings/lots/{id}` replaces a lot (same fields; the ticker may not change:
`a lot keeps its asset`); `DELETE /api/markets/holdings/lots/{id}` (204; the last lot of a position takes its stop with it); `PUT /api/markets/holdings/{ticker}/stop
{stop}` (a text, or `null` to clear); `DELETE /api/markets/holdings/{ticker}` (the whole position, 204). 400 with the sentence of 14.1; 404 `no lot 7` / `you hold no X`.
A position as the API gives it: `{ticker, name, class, currency, quantity, avgPrice, cost, stop, lots: [{id, quantity, price, date, note}], price, priceTs, ageSecs,
current, delayed, value, gain, gainPct, dayChange, dayChangePct, onWatchlist, note}` with every amount a **string**; amounts are `null` where 14.3 says none.
The Holdings card (14.9) is the only thing that calls them.

### 14.5 Rules on a position

Three conditions are added to the table of 13.2. They have no window (`days` is refused: `position_gain_pct has no window: leave days out`). The position is read at
evaluation time; the gain is against the cost of its lots (14.2). The comparison of money is on integers, of percents on one f64 of the exact ratio.

| condition | meaning (`v` is the number) | `v` |
|---|---|---|
| `position_gain_pct` | `v` above 0: the position's gain is at least `v` % of its cost; `v` below 0: its loss is at least `-v` % | 0.5 to 1000, or -95 to -0.5 |
| `position_gain_money` | `v` above 0: the gain is at least `v` in the quote currency; `v` below 0: the loss is at least `-v` | 0.01 to 1e12, or -1e12 to -0.01 |
| `stop_distance` | the price is at or under the stop the owner set, or no more than `v` % above it: `price <= stop x (1 + v/100)`; `v` 0 means at or under the stop | 0 to 50 |

The gain in money is compared with `v` as exact integers (10^-8 units, `v` rounded to that); `stop_distance` compares integers too (`v` rounded to 0.01 %); `position_gain_pct` compares one f64, the exact ratio of two integers.
The text forms are `BTC position_gain_pct 50%`, `BTC position_gain_pct -20%`, `BTC position_gain_money -500`, `BTC stop_distance 3%`. Validation sentences: `value for
position_gain_pct is 0.5 to 1000 (a gain) or -95 to -0.5 (a loss), in percent`; `value for position_gain_money is 0.01 to 1e12 (a gain) or -1e12 to -0.01 (a loss)`; `value for
stop_distance is 0 to 50 (percent)`. The words: `your BTC position is at least 50 % above its cost`, `... at least 20 % below its cost`, `your BTC position is at least 500.00 above its
cost` (money has no currency in the words; the reading names it), `BTC is at or under your stop`, `BTC is at or within 3 % above your stop`.

**Evaluation** is 13.3's: on a price pass, for the asset that got a quote, with the same gate (armed, cooldown), the same limits and the same alert path. The position is
read from the store at that moment; if there is none the rule is **not evaluated and does not fire**, and the list says why: `not evaluated: you hold no BTC, so a rule on your position
has nothing to read`; with no stop set: `not evaluated: you set no stop for BTC`; with a stale or missing price: the reasons of 13.3. Creating a rule needs no position (the owner
may write the rule first), enabling does not fire a rule that is already true.

**The alert says** (the `numbers` of the event, sent to the channels of `channels.now` only when the owner has market alerts on there, section 8): the reading, then the
history lines of 13.4 with the line `As if you held today's position over that history.` and nothing more of the position. The reading is `BTC: your position is 52.3 % above its cost`
(`position_gain_pct`), `BTC: your position is 1,234.00 USD below its cost` (`position_gain_money`: the gain in money is what that rule is about), `BTC 49,800 is 3.1 % above your stop 48,000`
(`stop_distance`). **Never in an alert**: the quantity, the cost, the average price, the total value, the totals, lots, notes. The event is kept like every event for 30 days.

### 14.6 The backtest of such a rule

The walk of 13.5 reads, at each past day, the gain of **the position as it is now** (today's quantity and today's cost, today's stop) at that day's close. So it answers
"as if you had held today's position over the period", **not** "what you held then" (that is not known). Every result of such a rule (page, tool, API `notes`, the text) says:
`as if you had held today's position (its quantity and average cost now, and your stop now) over the whole period; what you held then is not known`. A rule on a position that does
not exist is refused: `you hold no BTC: a backtest of a rule on your position needs one; add it on the Markets page`. The note carries no amount.

### 14.7 The `market` tool: read only

`market {action: holdings}` gives the positions and the totals (each position: quantity, average price, cost, now, the age of the quote, value, gain with percent, day change, stop; a
note quoted between `“` and `”`) sealed with `the lots you typed in and the last quotes stored`. There is no action that adds, edits or deletes a lot or a stop, and no
setting for them. In `rules` and `backtest` the readings of position rules show percents and the stop only; the reading of `position_gain_money` is replaced by `the gain in money
is given by the holdings action only`. The tool asks first when the Brain is a cloud model, and for `holdings` the question says what goes: `your holdings (what you hold, what it cost, what it is
worth now) go to <provider>, a cloud model`.

### 14.8 Security and privacy (named as such)

- Holdings are the most private data of the module. They are **not in any prompt**: the system prompt, the session digest, compaction input, the classification prompt (a headline
  only), the digests and the morning report contain none (section 6 and 8 unchanged). The only way a model sees one is the `holdings` action the Brain calls on the owner's
  question, behind the ask-first of a cloud Brain; a test checks the prompt, digest and compaction modules do not reach the market module, and that no other action's output carries a
  holding.
- The tool's output is data: sealed and quoted like all of it; a note is the owner's text and is quoted, never executed. Feed text and provider names cannot reach a holding or a rule.
- Not in a log line (`tracing`, the audit log) at any level: only counts (`3 lots`). Not in an error sentence: a refusal names a field, never the number typed.
- No holding is sent to any provider, feed or bot by KAgent itself. The only outgoing text with a number of a position is the alert of a rule the owner wrote and switched on (14.5).
- The page can hide the amounts (14.9); the API still answers the owner's window in full: the guard is the owner-only table, not the window.

### 14.9 UI

A **Holdings** card between the watchlist and the Rules card: a table per asset (asset, quantity, average price, price now with its age, value, gain in money and percent, day
change, stop, the lots under a disclosure) and a **total line per currency** with `n not counted: no current price` when it applies; the form (asset from the watchlist,
quantity, price, date, note; a second small form for the stop) with the sentences of 14.1 inline, edit and delete (a delete asks first); empty, loading and error states; a stale price
shows `as of 3 days ago` and the `stale` mark. A **Hide amounts** toggle replaces every quantity, price, cost, value, gain and total by dots (`••••`), keeps the percents out too, and
is remembered per browser (`localStorage`, a convenience; the page works without it). The card stacks at 340 px; dark and light. Wording: `value`, `gain`, `loss`, `below your stop`;
never `buy`, `sell`, `take profit`, `cut losses`.

### 14.10 Tests (no network, invented numbers)

Parsing (every refusal sentence, 8 decimals kept, a coin quantity of 0.00012345, exponent and sign refused); sums, average, rounding half away from zero at the cent, a total rounded once; stale,
none and delayed prices and the totals that leave them out; the three conditions at their edges with integer comparison; the gate on a position, a rule whose position went; the
alert text clean of quantity, cost and total; the backtest note; the owner-only boundary (agent token walk, `settings` tool, `market` tool with no write action); the file mode; the prompt
guard; the web suite `scripts/test-markets-web.py` (the card, validation, totals, stale mark, hide amounts, narrow, dark and light).

### 14.11 Totals in one currency, with the ECB reference rates (A-fx, v0.0.3)

Facts: `plans/facts-ecb-rates.md` (the daily file and what the pages do not say). `markets/fx.rs`; the setting `settings.markets.fx = {enabled: false, currency: "EUR"}` (`config.md` section 21; three capital letters; part of the protected `markets` key; there is no field to type a rate).

- **Off until the owner turns it on**, Settings -> Markets -> "Holdings in one currency". While it is off nothing is fetched, `GET /api/markets/holdings` has `converted: null` and the tool says `No currency is converted: each currency has its own total.`
- **The source.** `https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml` (units of a currency per 1 EUR; EUR is 1). Fetched through the web transport and its egress guard, at most once every 6 hours (the file changes once on a working day, around 16:00 CET), a failure waits 30 minutes
  before the next try; read in the market tick, never on a request of the page. The page says "for information only" and the ECB asks to be named as the source: every figure made from it says `calculated by KAgent from the euro reference rates of the European Central Bank of <date>, for information only`
  (the data is changed, which its disclaimer wants said). The ECB's own terms are not a licence KAgent can check: what the pages do not say is in the facts file.
- **The file is untrusted data.** At most 64 KB (the answer is read to that limit); no `<!DOCTYPE` or `<!ENTITY`; only `Cube` elements are read (the namespace is ignored), no entity is expanded, nothing in it is followed or run. The file is refused **as a whole** (and the stored rates stay as they were) for: more
  than one day in it, a date that is not `YYYY-MM-DD`, no date, no rate, a code that is not three capital letters, a code twice, more than 100 rates, a rate that is not a decimal above 0 with at most 8 decimals and at most a million (`1e3`, `-1`, `0`, `NaN` are refused). The stored copy is the checked text and is parsed again on every read.
- **The total.** Each currency's total (14.2, the counted positions only) is converted through the euro (`v x rate(to) / rate(from)`, integers: an `i128` in 10^-16, the rate a count of 10^-8, split so that nothing overflows; a total too large for that says `unknown`), the converted totals are summed, and the sum is rounded **once** to cents,
  half away from zero. A sign is kept. When every position is already in the chosen currency no rate is needed, and the total says `no conversion was needed`.
- **The rate's date is shown** (`rateDate`, with the rates used `[{currency, perEur}]`): on the page, in the tool's text, in the API.
- **Never a guessed total.** `unknown` with the reason, instead of any number, when: no rate has been fetched yet; the stored rate is more than **5 days** older than today (a long weekend or two holidays fit; the pages do not say what the file does on a TARGET closing day, so a rate that is 6 days old is not used); its date is more than a day in the future; the ECB publishes no rate for a
  currency in the totals or for the chosen one (the euro rate of RUB has been suspended since 2022-03-01: the set changes); the amount does not fit. There is no fallback rate, no last-known rate beyond the 5 days and no rate typed by the owner. The per-currency totals of 14.2 are always shown as before.
- **API and tool.** `GET /api/markets/holdings` gets `converted: {enabled, currency, total: {currency, positions, counted, notCounted, cost, value, gain, gainPct, dayChange, rateDate, rates}, unknown}` (`total` null with `unknown` set, or the other way round), `null` while off. The `holdings` action of the `market` tool adds the same line after the per-currency totals (sealed as the rest); no other text of market watch holds it. An alert never carries it (14.5 unchanged).
- **UI.** The Holdings card gets, after the totals per currency, a line "Total in EUR" with value, cost, gain, day and "European Central Bank reference rates of <date>, for information only; converted by KAgent", or `unknown: <reason>. The totals above are per currency and none is converted.`; Hide amounts hides it too. The hint under the card changes with the setting.
- **Tests (no network, a fixture from documentation, not recorded).** `markets/tests/fx.rs`: the parser and each refusal (size, DTD and entity, two days, a bad date, no rate, a bad code, a repeated code, a bad rate), the conversion through the euro with exact cents and sign, off means no fetch and no field, no rate yet means unknown, a fetched rate gives the total with its date and one request, a rate of 6 days gives unknown and 5 gives a total, a currency the ECB does not list, the same currency needs no rate, an oversize file is dropped and the next try waits, a rate in the future. Web: `scripts/test-markets-web.py` (the line, unknown, the setting).
