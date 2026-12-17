# Spec: market watch (F1 to F3, v0.0.3)

Plan: `plans/market-watch.md` (local, not committed). Owner's wish: news and prices of his own watchlist, classified, told at once or in
a digest, with the evidence kept. Optional, **off until the owner switches it on, on the screen**. Terms: `GLOSSARY.md`.
Code: `crates/kagentd/src/markets/`. Stages F4 (the owner's rules, dip and exit statistics, the backtest) and F5 (holdings, exchange keys, the
economic calendar) are not in this spec.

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

- **Model** (`classify.rs`, `model.rs`): a local model first. The installed Ollama model is chosen from the shipped local-models list (a `chat` model
  that is installed, the recommended one first, else any installed non-embedding model); call `POST /api/chat` with `format: "json"`, temperature 0,
  4096 context, 160 tokens. No local model and `cloudHeadlines` on: the fast model of the settings when it is not local, as an OpenAI-compatible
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
Markets. Settings -> Markets (`ui-settings.md`): on or off, the watchlist, feeds (the starter list with switches, add, Test), thresholds, the urgency
table, channels per urgency, quiet hours, the local-model switch, the stock key.

## 11. Tests (no network)

Feeds: recorded excerpts of the Fed, SEC and BBC feeds, an Atom fixture, malformed, CDATA, relative links, missing dates, a huge item; conditional
requests and the 5 minute rule against the loopback fake; the cluster table; matching by alias, ticker and tag; Kraken and Alpha Vantage fixtures;
budgets and backoff with a fake clock; thresholds; classification with a fake provider (the received bodies hold no watchlist); "ignore..." headlines;
urgency per rule with a fake clock; the alert cap, folding, quiet hours and mutes; the forbidden words over all templates and generated samples;
off fetches nothing. Web: `scripts/test-markets-web.py`, dark and light.

## 12. Not in scope

F4 and F5; orders of any kind; any key that can trade; scraping behind a login; price forecasts; holdings and amounts.
