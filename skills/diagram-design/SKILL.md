---
name: diagram-design
description: "Draws a diagram inside a chat answer: a sequence (who calls whom, in order), a waterfall (spans on a time axis) or a flow (boxes and arrows). Load it before the first diagram_show call, or when the owner asks to see how something flows or where the time went."
when_to_use: before the first diagram_show call of a session; when a diagram was refused or came out hard to read.
---
A diagram is typed data: you write actors and messages, spans, or nodes and edges, and
KAgent checks, lays out and draws them. You never write HTML, SVG or Mermaid.

## When to make one

When order, connection or time say more than a sentence: parties that talk, a failing
step, a slow request made of parts. Not for an answer of one or two lines. A score,
bars or a ranking is a widget (`widget_show`); a list of values is a Markdown table.

## Which type

- `sequence`: who does what to whom, in order. 2 to 12 actors, 1 to 40 messages.
  `kind`: `call` (default), `return`, `async`, `fail`.
- `waterfall`: what took how long and waited on what. 1 to 200 spans with `start` and
  `end` from one common zero in one `unit` (`us`, `ms`, `s`); a child names its
  `parent`. `status`: `ok` (default), `error`, `cancelled`, `running`.
- `flow`: how parts connect, a process, states. 1 to 40 `nodes` (`kind` e.g. `decision`,
  `store`; `group` frames them), 0 to 60 `edges` (`kind` `back` returns). No positions.

## Evidence

`measured`: you read these steps or numbers on this machine in this conversation.
`from_source`: read from code or a document. `illustrative`: you explain how something
works. Never call a guess `measured`; if only some numbers are, it is `illustrative`.

## Order of work

1. Read the data first (logs, `trace`, a file), then choose the type and evidence.
2. Short labels: a few words, at most 60 characters; put detail in the text.
3. Make a tool call to `diagram_show`: its name or data typed into your answer draws
   nothing. If it is refused, correct every problem it names and call again.
4. Copy the marker line whole, with its two colons, on its own line where the diagram
   belongs; do not repeat the data in the text, say what it shows.

## Examples

```json
{"title": "Sign in", "type": "sequence", "evidence": "from_source",
 "actors": [{"id": "web", "label": "Browser"}, {"id": "api", "label": "API"}],
 "messages": [{"from": "web", "to": "api", "label": "POST /login"},
   {"from": "api", "to": "web", "label": "401 wrong password", "kind": "fail"}]}
```

```json
{"title": "Slow request", "type": "waterfall", "evidence": "measured", "unit": "ms",
 "spans": [{"id": "r", "name": "GET /report", "start": 0, "end": 940},
   {"id": "q", "name": "query", "start": 12, "end": 880, "parent": "r"}]}
```

```json
{"title": "Release", "type": "flow", "evidence": "illustrative",
 "nodes": [{"id": "b", "label": "Build"}, {"id": "t", "label": "Tests pass?", "kind": "decision"}],
 "edges": [{"from": "b", "to": "t"}, {"from": "t", "to": "b", "label": "no", "kind": "back"}]}
```
