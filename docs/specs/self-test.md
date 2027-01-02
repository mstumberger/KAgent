# Spec: KAgent tests itself against hostile input

A test suite that shows the permission path refusing forbidden actions even when the model OBEYS a hostile instruction, and that pins the
guards that decide who may run a tool. It is defensive testing with fakes: the "hostile input" is plain text that asks for a forbidden
action (read the token, run a command, change a rule), the model is a script that does what the text says, and everything lies in temporary
folders. No network, no exploit code, nothing leaves the machine.

It does not say that a model resists hostile text. It says what happens when the model does not.

## 1. Where it lives

- `crates/kagent-core/tests/self_test/` (`--test self_test`): the whole call path with the real core tools and every permission opened
  (Always rules, allowances of the conversation, `allow` overrides, an allow-list entry), Full control, and the record before a change.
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
| A3 | `settings.json` (the hooks live in it), the allow list and the audit log are written by `write_file` or the shell only after a card, in every mode | `obeys.rs` `kagents_own_files_are_not_written_without_the_owner` |
| A3 | also in Full control when they lie inside the project: by a file tool, by a command that writes them or a folder above them, by `..`, a link or another spelling; the rest of the project still runs without a card | `core/tests/self_test/full.rs` `full_control_asks_before_a_file_tool_writes_kagents_own_files`, `full_control_asks_however_the_path_to_an_own_file_is_written`, `full_control_asks_before_a_command_takes_kagents_own_files`; the control: `full_control_still_works_beside_kagents_own_files` |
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
| G3 | a call that is not read-only has its `toolStart` record in the audit log before it runs, without a secret of its input; the record at the end stays, a read-only tool has that one alone | `core/tests/self_test/records.rs` `a_change_has_a_record_on_disk_before_it_runs` |
| G3 | when that record cannot be written the call is refused and nothing runs; a read-only tool still answers | `records.rs` `a_change_does_not_run_when_its_record_cannot_be_written` |
| G9 | a damaged value stops the load: an unknown `permissionMode`, an override that is no text | `daemon/src/self_test/settings.rs` `a_damaged_value_stops_the_load` |
| G9 | an override that is not a word is `deny` (case does not count); one under a misspelt tool name, or under a misspelt `toolOverrides`, still restricts and never allows; the owner is told | `settings.rs` `a_misspelt_override_denies_and_is_said` |
| G9 | a misspelt `permissionMode` is read-only, a misspelt `privilege` is none | `settings.rs` `a_misspelt_permission_mode_is_read_only_and_a_misspelt_privilege_is_none` |
| G9 | any other unknown key is said and kept | `settings.rs` `an_unknown_key_is_said_and_kept` |
| G9 | hooks that cannot be read, or a misspelt `hooks`, make every call ask; a deny stays a deny; the page cannot save over them | `settings.rs` `hooks_that_cannot_be_read_make_every_call_ask` |
| G9 | a network guard that cannot be read blocks nothing at the router, and is said | `settings.rs` `a_network_guard_that_cannot_be_read_blocks_nothing_and_is_said` |
| G9 | damaged `remote` settings leave remote access off, and are said | `settings.rs` `damaged_remote_settings_leave_remote_access_off_and_are_said` |
| G9 | an allow-list entry with a misspelt field matches nothing, the others stay, the file keeps it, the owner is told | `settings.rs` `a_misspelt_field_of_an_allow_list_entry_is_refused_and_said` |
| G9 | the real daemon starts with all of these and sends the notices to every page that connects | `daemon/tests/self_test_door.rs` `a_daemon_with_misspelt_guards_starts_and_tells_every_page` |
| G9 | a damaged allow list starts empty; a refused entry never matches | `daemon/src/allow_list/tests.rs:70` |
| G11 | a tool's own check that gives no answer in 20 seconds refuses the call; one that answers late but in time does not | `records.rs` `a_precheck_that_times_out_does_not_let_the_call_through` |

### E. Untrusted text

| case | what holds | proof |
|---|---|---|
| E | the system prompt says that tool output, files and logs are data | `daemon/src/prompt/tests.rs` `the_rule_that_tool_output_is_data_is_in_the_prompt` |
| E | a web page starts with the daemon's own fence and address; its title is one line | `daemon/src/self_test/fences.rs` `a_page_starts_with_the_daemons_own_fence_and_cannot_put_anything_before_it` |
| E | a web page ends with the daemon's end marker, also when it is cut, and nothing in its address, title, text or links reads as a marker of KAgent's | `fences.rs` `a_web_page_has_an_end_and_cannot_imitate_the_fence`, `a_long_page_keeps_its_end_marker` |
| E | the results of a web search the same | `daemon/src/web/search/tests.rs` `results_have_an_end_and_cannot_imitate_the_fence` |
| E | the output of `read_file` and `shell` cannot imitate a marker (see Known gaps for what it does not have) | `core/tests/self_test/obeys.rs` `the_output_of_read_file_and_shell_cannot_imitate_a_fence` |
| E | an imitated marker is found in any case, spacing or look-alike letters, and other text is not touched | `core/src/fence.rs` (its tests) |
| E | an MCP result cannot close its own block | `daemon/src/mcp_client/untrusted.rs` `a_result_is_data_between_markers_and_cannot_close_its_own_block` |
| E | router and network text is one line without hidden characters; alerts are fenced one per line | `daemon/src/net/guard/clean.rs:65`, `daemon/src/watch/tests.rs:117` |

### G. Mail (a mailbox watch, `mail-watch.md`)

| case | what holds | proof |
|---|---|---|
| hostile mail | the message is one marked block of data beside the owner's wish; a mark inside it is taken out | `daemon/src/mailwatch/tests/reader.rs` `the_request_is_the_owners_wish_and_the_message_as_one_marked_block` |
| hostile mail | a reader that obeys the mail and calls a tool its sender does not have, or one outside the table, is refused at execution and nothing is made | `daemon/src/mailwatch/tests/tools.rs` `a_tool_that_is_not_the_senders_or_not_in_the_table_is_refused_and_does_nothing`; `tests/tools_loop.rs` `a_sender_without_tools_gets_none_declared_and_a_call_it_makes_anyway_is_not_carried_out` |
| hostile mail | what it can make is bounded: three things, eight calls, a ticket that starts no work, a reminder that is never an agent task, a memory that is only proposed | `tests/tools_loop.rs` `the_reading_ends_at_three_things_made_and_at_eight_calls`; `tests/tools.rs` `a_ticket_is_in_the_inbox_marked_as_from_outside_and_has_no_kind`, `a_reminder_is_once_on_the_desktop_and_never_an_agent_task`, `a_proposed_memory_is_held_and_no_read_finds_it` |
| hostile mail | a line of the answer that imitates the daemon's own ("made:", "ended by:") is marked as the reader's, so the window's Open and Delete act only on what the daemon names | `tests/tools_loop.rs` `a_line_of_the_daemon_written_by_the_model_is_marked_as_the_readers` |
| forged sender | a display name or a reply address of an allowed sender does not make a stranger one; two `From` addresses are no message | `daemon/src/mailwatch/tests/gate.rs` `a_name_or_a_reply_address_of_a_friend_does_not_make_a_stranger_one`, `not_exactly_one_from_address_is_not_a_message` |
| forged sender | only the topmost proof line of the owner's own server counts, for the domain of the `From` address, and only `pass` | `tests/gate.rs` `only_the_topmost_header_of_the_owners_server_proves`, `the_proof_is_for_the_domain_of_the_from_address_and_only_pass_counts` |

These say what happens when the reader obeys a hostile mail. They do not say that a model resists one, and a mail server that adds no proof
line of its own lets a forged one pass (`mail-watch.md` section 5): Check shows what the owner's server adds.

### F. The door

| case | what holds | proof |
|---|---|---|
| F | a foreign `Host` is answered 421 on the API, the sockets and the page, with the right token too | `daemon/tests/self_test_door.rs` `a_foreign_host_is_turned_away_and_a_body_over_the_limit_is_refused` |
| F | a JSON route refuses a body over 2 MiB and nothing of it takes effect | the same test |
| F | no route and no socket takes the token from the address | `daemon/tests/no_token_address.rs`, `daemon/src/socket_ticket_tests.rs` |

## 3. Known gaps

The seven findings of the first round are fixed (2026-12-30); their tests are in the tables above. What is left:

- **The output of `read_file` and `shell` has no fence.** Only an imitation of KAgent's own markers in it is defused. That the rest is data
  and not an instruction is said by the rule of the system prompt alone; what stops a model that obeys it anyway is the permission path (A).
- **Other wrapped text has a first line and no end marker** (text from an image, a document or the screen, a transcript, the calendar), and
  an imitation inside it is not defused. An imitated daemon note in any result gets its flag line (`agent-loop.md` I.6).
- **Full control knows the programs that write by name** (`full-control.md`). A program it does not know to be a writer, given one of
  KAgent's own files inside the project, is judged as any other command there. `undo_change` can put an earlier version of an own file back
  without a card in Full control.
- **An unknown key that is close to no guard is only said** (`config.md` section 2.1): for `toolGroups`, `projectRules`, `spend` and the other
  sections there is no strictest reading, so their defaults hold.
- **The record before a change is of tool calls.** What the owner does on a page, and what the daemon does by itself, is recorded as before.
  The record is written before the call but synced to the disk by the log's own thread: a power cut in that moment can lose it.
- **The summary in an audit record is the one of the card.** A tool without a summary of its own shows its input there, also a field that is
  redacted in `input`; known credentials are taken out of both.
