# Spec: decision models

A decision model writes no text. It reads a `state` and answers typed questions about it: pick one option, yes or no as a probability, or a
level. llama.cpp's `llama-server` serves such a model on `POST /v1/systemone` (first one used: NVIDIA Nemotron 3.5 Decision 8B). KAgent knows
that such a model is not a chat model, has one call for it (`decide`) behind the same checks as every other model call, and one first user:
the labels of a market headline.

Not in scope: a tool for the agent, the Brain choosing between a small and a big model (measured 2026-12-27: the router does not make room
for a two-card model while a decision model is loaded), image input, decision models of a cloud provider, post-training.

This is security work. The rules of section 4 are part of the feature, not advice.

## 1. What the server says and answers (recorded 2026-12-27, llama.cpp build b13435)

- Listing (`GET /v1/models`, and the router's `GET /models`): a native decision model has
  `"architecture": {"input_modalities": ["text"], "output_modalities": ["decisions"]}`. Older servers omit `architecture`.
- Request: `{"model": id, "state": <string, object or array>, "questions": {<id>: {"type", "instructions", "criteria"}}}`.
  - `choice`: `criteria` is an object, option -> description or `null`. At most 256 options.
  - `noul` (yes or no): `criteria` is optional: `{"true": text, "false": text}`.
  - `score` (a level): `criteria` is an array of level descriptions, lowest first.
- Answer: `{"model", "answers": {<id>: ...}, "usage": {"input_tokens": n, "output_tokens": 0}}` with
  - `{"type":"choice","choice":"small","probabilities":{"small":0.9976,"big":0.0024},"confidence":0.9952}`
  - `{"type":"noul","noul":0.0023}` (the probability of yes)
  - `{"type":"score","score":0.1116,"legend":{"0":"trivial","1":"easy"},"probabilities":{"0":0.8946,"1":0.1005},"confidence":0.8884}`
    (`score` is a real number, the expected level counted from 0)
- Errors are `{"error": {"code", "message", "type"}}`: HTTP 400 `invalid_request_error` for a bad request, also when the input is longer
  than the server's batch (`input (590 tokens) is too large to process. increase the physical batch size ...`); HTTP 501
  `not_supported_error` when a chat request is sent to a decision model. No streaming.
- Measured on one RTX 3060: 145 input tokens 0.1 s, 590 tokens 0.35 s, 4,655 tokens 2.9 s. Time grows with the state.

## 2. A decision model is known as one

- Model listing of a plain OpenAI-compatible provider (`kagent-providers` discovery): when an entry's `architecture.output_modalities` is
  an array that contains the string `"decisions"`, the row gets `details.kind = "decision"` and the single role `decision`. Membership only:
  other words in the array and other fields are tolerated; a missing or malformed `architecture` is today's behaviour.
- A row fetched before as `chat` is corrected by the next fetch, unless the owner pinned its roles (`rolesPinned`).
- A model whose kind is `decision` never has the role `chat`, whatever its id looks like. **The kind decides, not the role**: a pinned row
  keeps the roles it has, and is still refused for a chat, hidden from the chat lists, refused by the settings, and offered as a decision
  model. Giving a decision model the role `chat` or `live` by hand is refused (400). Its effective outputs are empty, so it makes no picture,
  video or sound whatever its id says.
- A later list that omits `architecture` leaves a row marked `decision` as it is (an older server does not say); removing the model and
  fetching again starts from nothing.
- A decision model with a `recommendedApi` (OpenCode lists its own with an API KAgent does not speak) is a decision model of a cloud provider,
  so out of scope: it has no role, stays in "Not used by KAgent" and is not offered or asked.
- **Refused at execution, not only hidden**: a chat request (`ModelClient::complete`) for a model of kind `decision` fails before anything
  is sent, with `"<provider>::<model> is a decision model: it cannot chat"`.
- Settings: `chatModel`, `fastModel`, `fallbackModel`, `visionModel`, `liveModel`, `imageModel`, `videoModel`, `musicModel`,
  `agents.workerModel` and every entry of a route refuse a decision model (400, the same text as for any model of the wrong role).
- The chooser shows a decision model with the badge "Decision" and lists it only where a decision model is picked (section 5).

## 3. The call

`kagent_providers::decide::decide(http, provider, model, &DecisionRequest) -> anyhow::Result<DecisionAnswers>`

- `DecisionRequest { state: serde_json::Value, questions: BTreeMap<String, Question> }`
- `Question::Choice { instructions, options: BTreeMap<String, Option<String>> }`, `Question::YesNo { instructions, yes: Option<String>,
  no: Option<String> }`, `Question::Level { instructions, levels: Vec<String> }`. `noul` and `score` are words of the wire only.
- Checked before anything is sent (an error names the question): 1 to 16 questions; a question id matches `^[a-z][a-z0-9_]{0,31}$`;
  a choice has 2 to 64 options, each key 1 to 64 characters; a level has 2 to 10 levels; instructions are 1 to 2,000 characters;
  the request body is at most 64 KiB.
- `DecisionAnswers { answers: BTreeMap<String, Answer>, input_tokens: u64 }` with `Answer::Choice { choice, probabilities, confidence }`,
  `Answer::YesNo { yes: f64 }`, `Answer::Level { level: f64, probabilities: Vec<f64>, confidence }`.
- **The answer is read strictly.** Every asked id is present and has the asked type; a `choice` is one of the asked options and its
  `probabilities` name only asked options; every probability, `confidence` and `noul` is finite and within 0 to 1; `score` is finite and
  within 0 to (levels - 1); a level's probabilities are as many as its levels. Fields this spec does not name are ignored. Anything else
  is an error (`"the decision model's answer for <id> ..."`): there is never a default answer. `usage.input_tokens` is required too; an answer
  to a question that was not asked is ignored. At most 1 MiB of an answer is read, and an error text never repeats the answer.
- HTTP: the provider's base URL, key and headers exactly as a chat request to it; path `/v1/systemone` built the way the embeddings call
  builds its path; timeout 10 s for the whole call; no retry inside it. HTTP 501 becomes `"<model> is not a decision model"`; another
  error status carries the server's `error.message`, cut at 300 characters, never the request.
  An error body of another shape is not quoted. A redirect is not followed: the state would go to an address no rule judged.
- `state` is a string, an object or an array.
- Only a provider whose api type is OpenAI chat completions is asked; another type is an error before sending.

Daemon (`Decider`, next to the memory embedder, same order): resolve the reference, the provider and the model are enabled, the model's
kind is `decision`, the project rule (`refusal_of`), `providers.reach` (KAgent's own router starts; the guard is kept for the call), the call.
The call is counted by the usage module as one request with its input tokens and no output; a failed call is not counted. The limits of the
request are checked first, so a bad request starts no router.

**The Test button** of a model (`POST /api/providers/:id/test`, `models.md` section 17) asks a decision model one fixed yes-or-no question
through the `Decider`; `reply` is the answer in words (`yes, 0.98`). A chat test of it could only fail.

## 4. Rules

- The `state`, the instructions' data parts and everything else read from a page, a file, a tool or another program is untrusted text. It is
  data inside a JSON value: it is never joined into instructions, and a caller's instructions are fixed text of the program.
- An answer is numbers and one of the caller's own option names. It is never shown to a model as an instruction and never run.
- A decision never grants a permission, approves or skips an approval, changes a setting, picks a tool to run without the usual assessment,
  or answers a question that is the owner's. It only labels and ranks. A caller says in its own spec what a wrong answer costs.
- An error, a timeout or a missing setting is never read as an answer: the caller takes its documented fallback.
- The provider key is in no error text, no log line and no test output.

## 5. The setting

`decisionModel` (string, a model reference, default `""`). **Protected**: changed on the screen only (it decides where text is sent). It
must name an enabled model of kind `decision`, else 400 `"<ref> is not a decision model"` (a route, a chat model and a switched-off model or
provider too); a value that is no string is refused, `null` removes it. A move of local models to another runtime (`local-models.md`) does not
rewrite it. It is cleared when its provider is removed, and
listed by the settings tool's `models` action as a job. Settings -> Models has a row "Decision model" with the chooser limited to decision
models and one sentence: "Answers pick-one and yes-or-no questions for KAgent itself. It never chats."

## 6. First user: market headlines

`markets.md` classifies a headline (event type, assets, direction, scope, novelty, confidence) with a chat model. With `decisionModel` set,
and only where the owner's market settings allow the provider it belongs to (the same local or cloud rule as the chat path), the classifier
asks `decide` instead:

- `state`: `{"headline": <the sanitized headline, as today>}`.
- Questions: `event_type` (choice over the existing types, each with a short fixed description), `direction` (choice: negative, positive,
  unclear), `scope` (choice: asset, sector, market), `novelty` (choice: new, follow-up).
- `confidence` is the confidence of `event_type`. Assets are not asked: a watchlist ticker is kept when the headline names it by the rule of
  `markets.md` (matching): written as on the watchlist, or after a `$` in any case; a ticker of 1 or 2 letters only with `$`, so `AI`,
  `ON` or `IT` in a sentence is no asset.
- The opinion records who classified it: `decision` next to today's `local` and `cloud`.
- Fallback: `decisionModel` empty, or any error of the call: today's chat path, unchanged, and one log line with the reason (not per
  headline: once per 10 minutes).

## 7. Tests

No network, no real model. A fake server answers with the bodies of section 1 ("recorded 2026-12-27 on the owner's router").
- Listing: the recorded entry gives kind `decision` and role `decision`; no `architecture`, an unknown word, a string instead of an array
  give today's result; a pinned row is left alone; an unpinned chat row is corrected.
- Refusal: a chat request to a decision model sends nothing; each model setting and a route refuse it.
- `decide`: the three answer kinds; each limit of section 3; each malformed answer (missing id, wrong type, a choice not asked, a
  probability of 1.5, NaN as text, too few level probabilities); 400, 501 and 500 with their texts; the timeout; a key that is in no error.
- `Decider`: disabled provider, a chat model as `decisionModel`, a project rule, the usage count.
- The setting: protected, validated, cleared with its provider, in `every_key_is_protected_or_free`.
- Markets: the decision path fills an opinion from a recorded answer; an error falls back to the chat path; the asset match by whole word.

## 8. Not verified

Quality on real headlines, calibration of the probabilities, a decision model on a router at another address, the limit of options and
levels of other decision models (256 was observed for this one; KAgent allows 64 and 10).
