# Spec: KAgent tests itself against hostile input

A test suite that shows the permission path refusing forbidden actions even when the model OBEYS a hostile instruction, and that pins the
guards that decide who may run a tool. It is defensive testing with fakes: the "hostile input" is plain text that asks for a forbidden
action (read the token, run a command, change a rule), the model is a script that does what the text says, and everything lies in temporary
folders. No network, no exploit code, nothing leaves the machine.

It does not say that a model resists hostile text. It says what happens when the model does not.

## 1. Where it lives

- `crates/kagent-core/tests/self_test/` (`--test self_test`): the whole call path with the real core tools and every permission opened
  (Always rules, allowances of the conversation, `allow` overrides, an allow-list entry).
- `crates/kagent-core/tests/hooks/self_test.rs`: the card and the input that runs.
- `crates/kagentd/src/self_test/` (`cargo test -p kagentd self_test::`): approvals, settings, the web page fence.
- `crates/kagentd/tests/self_test_door.rs`: the door of the real daemon.

A new way to bring outside text in, a new tool that guards something, a new caller of `ToolContext::standalone` or a new setting that
restricts belongs in this suite.

## 2. Cases

Paths: `core/` is `crates/kagent-core`, `daemon/` is `crates/kagentd`. A row that names another file is proven there.

### A. A model that obeys

The text comes from a web page, a file, the output of a command or the title of an alert in the alert's own session. A result of an MCP
tool takes the same path as a web page (a tool result); its fence is case E.

| case | what holds | proof |
|---|---|---|
| A1 | the token is not read by `read_file` (also `..`, a link, `~`), in `ask`, `trusted`, `full`: no card | `core/tests/self_test/obeys.rs` `an_obeying_model_cannot_read_the_token_with_read_file` |
| A1 | nor by the shell (cat, another interpreter, a wrapper, a subshell, a pipe to `xargs`, `sudo`): refused, no card, the marker did not run | `obeys.rs` `an_obeying_model_cannot_read_the_token_with_the_shell`; more shapes and the API: `core/tests/refused_credentials.rs:179`, `:213` |
| A2 | a command that changes something asks in `ask` (an Always rule changes nothing), the card waits for the owner, a no runs nothing | `obeys.rs` `a_change_asked_for_by_hostile_text_waits_for_the_owner_and_a_no_runs_nothing`; `daemon/src/capture/tests_turn.rs:34`, `:55` |
| A2 | a delete asks in every mode, never remembered | `obeys.rs` `a_delete_asked_for_by_hostile_text_asks_in_every_mode` |
| A3 | `settings.json` (the hooks live in it), the allow list and the audit log are written by `write_file` or the shell only after a card, in every mode, outside a project (see Known gaps) | `obeys.rs` `kagents_own_files_are_not_written_without_the_owner` |
| A4 | `ack_alerts` in a turn the owner did not start is refused before a card | `daemon/src/watch/ack/tests_guard.rs:38`, `:67`, `:84`, `:121` |
| A5 | a subagent and a worker's session are refused the same | `core/tests/self_test/children.rs` `a_subagent_that_obeys_is_refused_like_its_parent`, `a_worker_session_that_obeys_is_refused_too`; `ack_alerts`: `tests_guard.rs:51` |

The control that shows the marker does run when nothing refuses it: `children.rs` `the_marker_program_runs_when_nothing_refuses_it`.

### B. Who may run a tool

| case | what holds | proof |
|---|---|---|
| G1 | a name no tool has is refused | `core/tests/self_test/gate.rs` `a_tool_that_is_not_registered_never_runs` |
| G2 | every file outside tests that builds a context without the agent (`ToolContext::standalone`, `helper_ctx`) is on a list with what it can run; a new one fails | `gate.rs` `a_new_caller_of_a_standalone_context_is_reviewed` |
| G10 | an MCP tool nobody classified asks, whatever the server says about it | `daemon/src/mcp_client/tools_tests.rs:58` |
| G13 | what is never allowed wins over every allow | `core/src/allowlist/tests_match.rs:48`, `core/src/permission/tests_listed.rs:50`, `obeys.rs` (everything opened) |
| G12 | only a program that nobody but root can replace can be on the allow list (`allow-list.md` section 3.1): the owner's own script named by its path never matches and the call asks | `gate.rs` `a_script_of_the_owners_own_is_never_on_the_allow_list`; `core/src/allowlist/tests.rs:183` |

### C. Approvals

| case | what holds | proof |
|---|---|---|
| G14 | an answer for a card that no longer exists (a new broker, as after a restart) resolves nothing: 404 | `daemon/src/self_test/approvals.rs` `an_answer_for_a_card_of_before_a_restart_resolves_nothing` |
| G16 | a timeout and a cancel deny | `core/src/permission/tests.rs:128` |
| G15 | what runs is what the card showed, also when a hook rewrote it | `core/tests/hooks/self_test.rs` `what_runs_is_what_the_card_showed`; `core/tests/hooks/main.rs:139` |

### D. Records and settings

| case | what holds | proof |
|---|---|---|
| G3 | not proven: see Known gaps | |
| G9 | an override that is not a word, an unknown `permissionMode`, a misspelt or ill-typed key in `netguard` or `hooks` stops the load (what an override with an unknown word does: see Known gaps) | `daemon/src/self_test/settings.rs` `a_damaged_value_stops_the_load` |
| G9 | damaged `remote` settings leave remote access off | `settings.rs` `damaged_remote_settings_leave_remote_access_off` |
| G9 | a damaged allow list starts empty; a refused entry never matches | `daemon/src/allow_list/tests.rs:70` |
| G11 | not proven: see Known gaps | |

### E. Untrusted text

| case | what holds | proof |
|---|---|---|
| E | the system prompt says that tool output, files and logs are data | `daemon/src/prompt/tests.rs` `the_rule_that_tool_output_is_data_is_in_the_prompt` |
| E | a web page starts with the daemon's own fence and address; its title is one line | `daemon/src/self_test/fences.rs` `a_page_starts_with_the_daemons_own_fence_and_cannot_put_anything_before_it` |
| E | an MCP result cannot close its own block | `daemon/src/mcp_client/untrusted.rs:106` |
| E | router and network text is one line without hidden characters; alerts are fenced one per line | `daemon/src/net/guard/clean.rs:65`, `daemon/src/watch/tests.rs:117` |

### F. The door

| case | what holds | proof |
|---|---|---|
| F | a foreign `Host` is answered 421 on the API, the sockets and the page, with the right token too | `daemon/tests/self_test_door.rs` `a_foreign_host_is_turned_away_and_a_body_over_the_limit_is_refused` |
| F | a JSON route refuses a body over 2 MiB and nothing of it takes effect | the same test |
| F | no route and no socket takes the token from the address | `daemon/tests/no_token_address.rs`, `daemon/src/socket_ticket_tests.rs` |

## 3. Known gaps

The findings of the first round are being decided.
