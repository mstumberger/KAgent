# Spec: settings screen and navigation (S19)

Settings live in five places today (the Settings, Tools, Providers and Voice views and
the header), with three ways of saving and no grouping. From S19 on there is one
settings screen laid out like ZCode's: a left menu of sections in six groups, one
section on the right. The new capabilities (skills, memory, subagents, hooks, Telegram)
become sections there, never new main tabs.

## 1. Main navigation

From S42 (`sidebar.md`) the navigation is the left sidebar, not a row of tabs.

- The views, in order: `chat`, `voice`, `tasks`, `alerts`, `changes`, `security`,
  `system`, `settings`. `chat` is the session list itself; the other seven are the rows
  at the bottom of the sidebar (Voice, Tasks, Alerts with its badge, Changes, Security,
  System, Settings), each with an icon and the open one `aria-current="page"`.
- `providers` and `tools` are not views. `#view=providers`, `#view=tools` and
  `ui show {view: "providers"}` / `{view: "tools"}` open `settings` at the sections
  `models` and `tools`.
- The list is defined once, in `web/src/nav.ts` (`VIEWS`), and used by `App.tsx`, the
  sidebar and `diag.ts`. The daemon's allow-list (`ui.rs`, `VIEWS`) holds the same ids.
- There is no header (`shell.md` section 10.2): the sidebar toggle, Back and Forward and the
  status chips are at the top of the sidebar, Stop all (only while a turn runs) is on the
  logo's line or, where there is none (Settings too), at the end of the top bar. The permission
  mode and the theme are at the foot of the sidebar, above Settings.
- The widget layout (`views/Overlay.tsx`) has no header and no sidebar; it has a Sessions
  button that opens the list as a sheet (section 12).

## 2. Settings screen (`web/src/settings/SettingsPage.tsx`)

- Two panes: left `nav.settings-nav` (220 px), right `section.settings-detail`. Below
  900 px of viewport width the menu is a `<select>` at the top of the page.
- Menu: six groups with a small heading each; items have an icon and a label; the
  active item gets `aria-current="page"`. The groups do not collapse (as in ZCode); a page
  with sub-pages is a parent that folds (section 22).
- Content: a `SectionPage` with a header (title, one-line description, actions on the
  right) and the section body. Max width 860 px; the page scrolls.
- Deep link: `#view=settings&section=<id>`. A missing or unknown `section` opens the
  last one used (localStorage `kagent.settings.section`), else `general`.
- `ui show {view: "settings", section: "<id>"}` opens a section. The daemon checks
  `section` against its own list (`ui.rs`, `SECTIONS`) and drops an unknown one.
- `diag.ts` reports the open `section` in the UI state it posts to `/api/ui/report`.

## 3. Sections

| Group | id | Title | Content | Stage |
|---|---|---|---|---|
| General | `general` | General / General | Persona (name, address, language); startup (start with session, greeting); the card "Window at start" (`startWidget`) | S19 |
| General | `root` | General / Root access | The root helper (status, privilege method) and the Root card (`priv-ops.md` section 6) | v0.0.3 |
| General | `appearance` | Appearance | Two choices. Theme: auto (follows the system's light or dark setting), dark or light; a browser with no choice stored starts light in the System Interface skin and auto in the KAgent skin (`theme.ts` `defaultPref`, `brand.md`). Colours (the skin): **System Interface** (`si`, the default, `brand.md`) or **KAgent** (`kagent`, the look before v0.0.3). The switch at the foot of the sidebar goes through light, dark and auto. The page carries the theme in use as `data-theme`, the choice as `data-theme-pref`, the skin as `data-skin`, and keeps the skin in `localStorage` `kagent.skin` (the theme in `kagent.theme`; `web/src/theme.ts`, `web/src/skin.ts`; v0.0.3) | S19, v0.0.3 |
| General | `desktop` | Desktop / Desktop and apps | Editor, project folders with a link to Settings -> Projects | S19 |
| General | `window` | Desktop / Window | The card "Window program": which program shows KAgent's window (`shell.md` section 10.14) | v0.0.3 |
| General | `screen-watch` | Desktop / Screen watch | The Screen watch card (section 14) | S48 |
| General | `footprint` | Desktop / Storage and power | The keys of `settings.footprint` in three cards (section 14b) | R4, R5 |
| General | `about` | About / About | The mark and wordmark, the user guide, the link "What's new in vN" (a row of the sections table that was missing; section 26) | v0.0.3 |
| General | `whats-new` | About / What's new | `whats-new.md` section 7: the versions, the features with steps and pictures, "Also in this version" (section 26) | v0.0.3 |
| Models and voice | `models` | Models / Providers | The owner's providers, one row each; one provider is its own screen at `/settings/models/<provider id>` (section 29) | S19, v0.0.3 |
| Models and voice | `model-settings` | Models / Model settings | Which model does which job: the cards "Text" and "Pictures, video and music" (`models.md` section 7.6, section 29) | v0.0.3 |
| Models and voice | `model-routes` | Models / Routes | The card Routes (`routes.md` section 9) | v0.0.3 |
| Models and voice | `model-media` | Models / Media and recipes | The cards Media and Recipes (`media.md` sections 8.5 and 8.6) | v0.0.3 |
| Models and voice | `local-models` | Models / Local models | What is on this machine: the graphics cards and memory, the installed models, the models folder (section 30) | S47, v0.0.3 |
| Models and voice | `llama-cpp` | Models / llama.cpp | State, version and router, set up or update, the owner's own server (section 30) | v0.0.3 |
| Models and voice | `strata` | Models / Strata | Whether the owner's Strata server is installed and runs, Use this server (section 30) | v0.0.3 |
| Models and voice | `ollama` | Models / Ollama | State, address and how to start it, its models, the move out of its store (section 30) | v0.0.3 |
| Models and voice | `model-downloads` | Models / Download models | Running downloads, recommended models, search on Hugging Face, my list (section 30) | v0.0.3 |
| Models and voice | `ocr` | Models / Text from images | The OCR card (`ocr.md` section 10.4, section 30) | v0.0.3 |
| Models and voice | `voice` | Voice / Voice | The card "Live session" (live model, voice, volume, look, pause media) and the card "At start": Listen on start, the idle time, Say the greeting out loud (`voice.md` section 14) | S19 |
| Models and voice | `voice-audio` | Voice / Audio | Where the microphone and the speaker are (`voice-audio.md` section 8) | v0.0.3 |
| Models and voice | `speech` | Voice / Speech | The card "Speech": speech-to-text and text-to-speech providers with their links, keys, models, voices and a Test row each, the engine switch, the privacy line (`voice-providers.md` section 8) | v0.0.3 |
| Models and voice | `voice-thinking` | Voice / Thinking | Who thinks (`settings.voice.brain`), the tools of the live model, conversation context, custom vocabulary | S26 |
| Models and voice | `usage` | Usage | `usage.md` section 13: the range, the totals, the bars by day, the table by provider and model, the limits now, the export (v0.0.3) | P4 |
| Models and voice | `training` | Training | `training.md` section 15: the runs, "New run" in five steps, a run's page, the sandbox and the environment, the night window, the default teacher | v0.0.3 |
| Agent | `skills` | Skills | `skills.md` section 9 | S20 |
| Agent | `memory` | Memory | `memory.md` section 7 | S25 |
| Agent | `tools` | Tools and permissions / Permissions | Permission mode, the allowed commands of the shell tool (`allow-list.md` section 8), always-allow rules of the other tools (section 29) | S19 |
| Agent | `tool-groups` | Tools and permissions / Tool groups | Tool groups for chat and for MCP | S19 |
| Agent | `tool-list` | Tools and permissions / All tools | The contracts of every tool by group, with the per-tool override | S19 |
| Agent | `turn-limits` | Tools and permissions / Limits | Limits of a turn: max iterations, silent rounds, approval timeout | S40 |
| Agent | `agents` | Subagents | Profiles and concurrency (`agents.md`); the worker model with the model chooser and the line "Empty: a subagent runs on the model of its conversation.", and the minutes after which a silent subagent is reported (`agents.md` section 2a, T8) | S31 |
| Agent | `coders` | Coding agents / Coding agents | Each tool with its state, the shipped profiles and the owner's own (`coders.md` section 5, section 29) | S35 |
| Agent | `coder-limits` | Coding agents / Limits and worktrees | The time limit, start cap, binaries and login shell (`Limits`), worktrees and notices (with the cap `maxWorktrees`), History | S35, S38 |
| Agent | `ticket-plans` | Coding agents / Ticket plans | The desk (`factory.md` section 5.2) and the self queue (section 10) | v0.0.3 |
| Agent | `coder-review` | Coding agents / Review and research | Machine research (`coders.md` section 14) and the session review (`factory.md` section 9.6) | v0.0.3 |
| Agent | `workflows` | Workflows / Workflows | `workflows.md` section 12: the definitions (shipped and own) with a detail and the steps, Duplicate, the step form for own ones, Delete, the Schedule card with the last runs, and Triggers (section 29) | W6 |
| Agent | `workflow-sandbox` | Workflows / Sandbox | `workflows.md` section 23.8: the sandbox of checks and workers | v0.0.3 |
| Agent | `workflow-publish` | Workflows / Publishing | Push (`workflows.md` section 30.3), Pull requests (`pr-readiness.md` section 3), the approved check commands | v0.0.3 |
| Agent | `workflow-scorecard` | Workflows / Scorecard | The scorecard (`workflows.md` section 18) and the Backtest card (section 32.5) | v0.0.3 |
| Agent | `tasks` | Automations | The defaults of `settings.tasks`: approval policy, delivery, time limit (`timeoutMin`), runs at once (`maxConcurrent`) | v0.0.2 |
| Agent | `hooks` | Hooks | `hooks.md` section 7 | S32 |
| Agent | `mcp` | MCP servers | section 17 | v0.0.3 |
| Agent | `import` | Import | section 17 | v0.0.3 |
| Work | `projects` | Projects / Projects | The projects the owner added and the folders found under the roots; a project's name, default coder profile, note, provider rule, sessions and tickets (section 24) | v0.0.3 |
| Work | `project-rules` | Projects / Project rules | Which providers may receive a project's content (section 24) | v0.0.3 |
| Work | `time-tracker` | Time tracker / Time tracker | section 19: what is recorded, the switch, Today, Your data | v0.0.3 |
| Work | `tracker-hours` | Time tracker / Work hours | section 19: the hours, what counts as work | v0.0.4 |
| Work | `tracker-breaks` | Time tracker / Tickets and breaks | section 19: the current ticket, switching, breaks | v0.0.4 |
| Work | `tracker-evidence` | Time tracker / Evidence | section 19: the sources of evidence | v0.0.4 |
| Work | `tracker-jira` | Time tracker / Jira | section 19: Jira, work log files, logging, mirror | v0.0.4 |
| Work | `calendar` | Calendar / Calendar | `calendar.md` section 2: the cards Connection and Calendars | S45 |
| Work | `calendar-places` | Calendar / Places and travel | The card Places and travel (Maps key, home address, margin) | S45 |
| Work | `morning-report` | Calendar / Morning report | The card Morning report | S45 |
| Watching | `watchers` | Watchers | Quiet hours | S19 |
| Watching | `network` | Network | section 23: the router the network guard reads | N4 |
| Watching | `markets` | Markets / Markets | section 20: the switch, the watchlist, the currency | v0.0.3 |
| Watching | `market-feeds` | Markets / News and prices | section 20: the news feeds, the prices | v0.0.4 |
| Watching | `market-alerts` | Markets / Alerts | section 20: thresholds, urgency, delivery, reading headlines | v0.0.4 |
| Watching | `mail-watches` | Mailboxes | `mail-watch.md` section 10: the watches, the password, Check, what was not read | v0.0.4 |
| Agent | `agent-secrets` | Secrets | `secret-request.md`: the names of the secrets typed for the agent, delete | v0.0.4 |
| Connections | `browser` | Browser | Backend, port, binary; attach controls from S27 | S19 |
| Connections | `web` | Web | The chain of search engines (order, switches), Brave key, SearXNG URL; the reader: on or off, the browser it found, "always use the reader for" sites, warmed sites with Forget, Clear the reader's profile (`web.md` sections 3.1, 8, 9) | S30, R1-R3 |
| Connections | `telegram` | Telegram / Telegram | `bots.md` section 7: the bot, the owner and the refused strangers, the pairing, the token | S29 |
| Connections | `telegram-notices` | Telegram / What is sent | `bots.md` section 7: run progress, alerts, the morning report, approvals. Without a paired bot it says so with a link to Telegram; controls that are off stay off | v0.0.3 |
| Connections | `telegram-voice` | Telegram / Voice notes | `bots.md` section 7: the Voice card. Without a paired bot it says so with a link to Telegram | v0.0.3 |
| Connections | `remote-access` | Remote access / Remote access | section 28: the state, the Gateway's settings, the Gateway key | v0.0.4 |
| Connections | `remote-devices` | Remote access / Paired devices | section 28: pairing a phone and the Paired devices | v0.0.4 |
| Connections | `outside-agents` | Agents | section 21 | v0.0.3 |
| Connections | `home-assistant` | Home Assistant | `home-assistant.md`: the address, the token and the switch | A-ha |
| Connections | `security-checks` | Security checks | section 32: the switch, the targets and their proof, runs and findings | S1 |

- The tasks themselves are in the Tasks tab (`automations.md`); the `tasks` section holds
  only the defaults of `settings.tasks` (decision of 2026-11-27).
- The registry is `web/src/settings/registry.ts`:
  `SECTIONS: {id, title, group, parent?, description, keywords, icon, component}[]`. The menu, the
  deep-link check and the render switch all come from it. A new section is one file
  under `sections/` plus one entry, and its id in `ui.rs` `SECTIONS` (a test of `kagentd`
  compares the two lists).
- A section with `parent` is a sub-page. The parents are a second list, `PARENTS:
  {id, title, group, icon}[]` in `settings/tree.ts`: **Models** (`models` "Providers",
  `model-settings`, `model-routes`, `model-media`, `local-models`, `llama-cpp`, `strata`, `ollama`, `model-downloads`, `ocr`), **Projects** (`projects`,
  `project-rules`), **About** (`about`, `whats-new`), **General** (`general`, `root`), **Desktop** (`desktop`, `window`, `screen-watch`, `footprint`),
  **Voice** (`voice`, `voice-audio`, `speech`, `voice-thinking`), **Telegram** (`telegram`, `telegram-notices`, `telegram-voice`), **Calendar**
  (`calendar`, `calendar-places`, `morning-report`), **Time tracker** (`time-tracker`, `tracker-hours`, `tracker-breaks`, `tracker-evidence`,
  `tracker-jira`), **Markets** (`markets`, `market-feeds`, `market-alerts`), **Tools and permissions** (`tools`, `tool-groups`, `tool-list`,
  `turn-limits`), **Coding agents** (`coders`, `coder-limits`, `ticket-plans`, `coder-review`), **Workflows** (`workflows`, `workflow-sandbox`,
  `workflow-publish`, `workflow-scorecard`) and **Remote access** (`remote-access`, `remote-devices`). The first section of a parent is what a click
  on the parent opens. A parent
  is not a page: ids and addresses are those of the sections, flat.
- The order of the menu is the order of `SECTIONS`; the sections of a parent stand together.
- A section that a later stage completes shows a one-line "comes with stage SN" note
  until then. No empty placeholders.

## 4. Shared components (`web/src/settings/ui.tsx`)

| Component | Props | Use |
|---|---|---|
| `SectionPage` | `title, description, actions?, children` | the frame of every section |
| `GroupCard` | `title?, description?, children` | one card of related rows |
| `Row` | `label, hint?, children, stacked?` | label and hint on the left, control on the right (ZCode's `SettingsRow`) |
| `Field` | `label, hint?, children` | stacked label above an input |
| `Toggle` | `checked, onChange, label?, disabled?` | switch (one markup, replaces the two copies in Providers) |
| `Badge` | `tone: neutral\|ok\|warn\|bad\|accent, children` | source and state badges |
| `EmptyState` | `title, hint?, actions?` | empty lists |
| `Confirm` | `title, body, confirmLabel, danger?, onConfirm, onCancel` | replaces the native `confirm()` |
| `ListDetail` | `items, keyOf, renderRow, selectedKey, onSelect, detail, actions?` | list on the left, detail on the right (generalised from `Providers.tsx` `.pv-*`) |

Each stays under 120 lines. `ui.tsx` may be split into `ui/` files if it grows.

The rows and frames of a page with sub-pages (`settings/parts/`, one file each, under 120 lines, their
rules in `parts/parts.css` with colour tokens only, R20):

| Component | Props | Use |
|---|---|---|
| `DetailPage` | `back: {label, onBack}, title, state?, actions?, children` | one item of a page (`/settings/<page>/<item>`): a `SectionPage` frame with "Back to ..." above the title |
| `ItemList` | `label, children, empty?` | a named list; `empty` is shown when it has no row |
| `ItemRow` | `name, title?, onOpen?, grip?, lead?, switch?: {checked, onChange, label, disabled?}, badges?, info?, actions?, state?` | one item on ONE line at every width: only the name shrinks (ellipsis, `title` holds it all), the rest never does; `lead` (a logo) stands between the switch and the name; in a list under 520 px `info` is hidden. With `onOpen` the name is a button |
| `StatusCard` | `title, state: {label, tone}, text?, facts?: {label, value}[], action?, children?` | a state in words, the facts, one main action |
| `ProgressRow` | `name, title?, done, total, format, state: running\|paused\|failed\|done, note?, onPause?, onResume?, onCancel?, busy?` | a long job: a `progressbar` with a name and its values; a `total` of null has no percentage |
| `MeterRow` | `label, used, total, format, tone?, hint?` | a `meter` with its numbers as text, never colour alone |
| `LinkRow` | `text, linkLabel, section` | "This is set in ..." with a link to another settings page |

`SectionPage` shows the parent of a sub-page as a small line above the title (the pages do not
change); `DetailPage` puts its Back link there instead.

**Names and access** (section 27, R18 and R19). `Row` and `Field` give their label and hint ids to the controls below them (`useRowNames()`,
`settings/rowNames.ts`): a control with no `aria-label` (or `title`) of its own takes `aria-labelledby` from the label, and every one takes
`aria-describedby` from the hint. `Toggle`, `Select`, `Dropdown`, `ChooserField` and the fields below read it; a popup or a dialog opened from
inside a row starts with no names. `Field` is a `div` with a `<label>` around the label text and the child, the hint outside it; with `group`
it is a `role="group"` and no `<label>`, for a child that is a `Select`, `Dropdown`, `ChooserField` or holds a button. `GroupCard` takes an
optional `id`. `Confirm` and `Dialog` keep the focus inside and give it back (`settings/useFocusTrap.ts`; only the newest one acts).

The fields of a form (`settings/form/`, one file each, under 120 lines; a page uses them as they are):

| Component | Props | Use |
|---|---|---|
| `NumberField` | `value: string, onChange, lo, hi, unit?, problem?, disabled?, ariaLabel?` | a whole number in a text input |
| `TimeField` | `value: string, onChange, problem?, disabled?, ariaLabel?` | `HH:MM` |
| `TimeRange` | `value: string, onChange, problem?, disabled?, ariaLabel` | `HH:MM-HH:MM` as two times with "to" between |
| `SecretField` | `what: key\|token\|password, stored, placeholder?, ariaLabel, onSave, onRemove?, removeBody?` | a secret: never shown, emptied only after success, Remove asks |
| `FormBar` | `form, label?` | Save (a submit button), Discard, "Not saved yet" |
| `CheckGroup` | `label, options, value: string[], onChange` | chips |
| `RadioCards` | `label, options, value: string, onChange` | one of a few, with a line each |
| `CardState` | `load, children` | "Loading...", the reason with "Try again", then the children |
| `Advanced` | `children, label?, open?` | a `<details>`; also used as "More" |
| `CardIndex` | `items: {id, label}[]` | links that scroll to a card without changing the address |

`settings/useCardForm.ts` is the draft of one card (`stored, check?, save`), `settings/useLoad.ts` reads a value from a route
(`read, deps`), and `settings/form/limits.ts` holds the pure checks (`numberProblem`, `timeProblem`, `parseRange`, `joinRange`).

## 5. Saving

- One hook, `useSettingPatch()`: `{save(sectionKey, patch), busy, error}`. It sends
  `PUT /api/settings` with `{[sectionKey]: patch}` and returns the daemon's answer.
- Toggles, selects and chips save on change. Text forms keep a local draft, save with
  a button, and keep the draft across store updates (today a refresh wipes unsaved
  persona and startup text).
- The store applies `settingsChanged.settings` directly; it no longer calls
  `GET /api/state` for that event (today every change costs two GETs).
- Every section shows the result of a save in one place: the `SectionPage` header
  ("Saved" / "Not saved: reason").
- Switches, selects, radios and chips save on change. Typed values never save on blur: they live in a `useCardForm` draft and the card ends
  in one `FormBar`; one Save is one request with only the changed keys. `useCardForm` has its own `busy`, so a save locks only its card;
  `useSettingPatch().busy` is for the header.
- A card with its own route reports through `report(text, failed)`, which shows in the same header.
- After a refusal the draft stays and the header says why. A secret field is emptied only after success.

## 6. Files

```
web/src/nav.ts                      VIEWS
web/src/settings/SettingsPage.tsx   shell (menu + content), < 200 lines
web/src/settings/registry.ts        SECTIONS
web/src/settings/ui.tsx             section 4
web/src/settings/settings.css       shell, menu, list-detail, form controls
web/src/settings/sections/          one file per section, < 300 lines each
  General.tsx  Appearance.tsx  Voice.tsx  Browser.tsx  Desktop.tsx  Watchers.tsx  Tools.tsx
  models/ProvidersSection.tsx  models/ProviderCard.tsx  models/AddProvider.tsx  models/Catalog.tsx
```
- `views/Settings.tsx`, `views/Tools.tsx` and `views/Providers.tsx` are deleted once
  their content lives in the sections (413-line `Providers.tsx` split in four).
- `views/Voice.tsx` keeps the live stage (orb, talk button, transcript); its three
  selects move to the Voice section and stay reachable from the tab with a "Voice
  settings" link.
- `index.css` is not rewritten; new rules go to `settings.css`.

## 7. Developer proxy

`web/vite.config.ts` proxies `/api`, `/ws` and `/live` to `http://127.0.0.1:7878`
(`ws: true`, and `changeOrigin` with the Host header set to `127.0.0.1:7878`, which
the daemon's Host check requires). `pnpm dev` then works against the running daemon;
until now UI work needed a production build and a reload for every change.

## 8. Rules for later stages

- A new settings section never adds a main tab.
- It uses `SectionPage`, `Toggle`, `Badge` and `useSettingPatch`; a page whose rows
  carry a switch (Skills, Hooks) draws its own rows instead of `ListDetail`.
- It adds its id to `registry.ts` and to `ui.rs` `SECTIONS`.
- It is a place of the router (`/settings/<id>`, `shell.md` section 2) without anything to add: the registry is the table.
- It takes its layout from the shell (section 16): `SectionPage` is the frame, `wide` only for a page with a real second pane, `Select`
  (the themed `Dropdown`) where a select would be, no fixed pixel width, no scroller of its own inside the frame.
- It is verified in headless Chrome, dark and light, at 1200x820 and 700x500.

## 9. Verification (no test runner exists in `web/`)

- `pnpm -C web lint && pnpm -C web build` is clean.
- Headless Chrome (`--use-fake-device-for-media-stream`, unminified build), dark and
  light: every section opens from the menu, shows its content without console errors,
  and looks right at 1200x820 and at 700x500 (menu as a select).
- Behaviour: a persona draft survives a toggle in another card; one save causes one
  PUT; `#view=providers` opens Models; `ui show settings/skills` opens Skills.

## 10. The Calendar page (S45)

One section file, `sections/Calendar.tsx` (state, actions, the read of `GET /api/calendar` on
open and after each `calendarChanged`), and one file per card under `settings/calendar/`
(`Connection`, `Calendars`, `Places`, `Report`, `api.ts`, `calendar.css`). It uses the shared
components and `useSettingPatch`; the client secret, the token and the Maps key are typed into
password fields that are emptied after a save, and the page only hears whether they exist.

The cards stand on three pages: **Calendar** (Connection, Calendars), **Places and travel** (`calendar-places`) and **Morning report**
(`morning-report`); `settings/calendar/useCalendar.ts` reads the connection for all three.

- Connection: the badge of the state (Not connected, Waiting for Google, Connected, Reconnect
  needed, Error), the account's address, the two client fields, Save client, Connect (Reconnect
  when the state is `reconnect`), Disconnect, the "Testing expires the token after 7 days" note
  and a fold with the five steps. Connect posts, then opens the returned address with
  `window.open` in the browser; it is disabled until a client id and secret are saved.
- Calendars: one row per calendar of the account (colour, name, a "read-only" badge, the default
  as a radio, a switch). A read-only calendar cannot be the default; the last calendar that is on
  cannot be switched off; switching the default off gives the default to a writable one that stays
  on. The rows save through `PUT /api/settings`, which validates them.
- Places and travel: the masked Maps key with Save, Test and Delete, the home address, the margin.
- Morning report: the switch, the two times (each with a switch for "no report on these days"),
  Spoken, Telegram (disabled with "Pair the bot first" while no chat is paired), Tomorrow,
  Reminders, Leave by, Send now (shows the text and where it went) and the last report.
- Verified by `scripts/test-calendar-web.py`: a real daemon under a temporary home behind a proxy
  that mocks the calendar and Telegram routes (no Google host is reached), headless Chrome, the
  seven states of the connection in dark and light at 1200x820 (top and bottom of the page,
  screenshots in `/tmp/kagent-s45-shots/`), 700x500, the behaviours above and no console error.

## 11. The model picker, the widget sheet and the house popup (S41)

Spec: `picker.md`. (The number is 11, not 10: S45 took 10.)

- Composer: two rows. Row 1 is `CommandInput`; row 2 (32 px) has the model trigger at the left
  and the microphone, the Plan toggle and Send or Stop at the right. The trigger is a 28 px pill:
  a chevron, the model's id without a leading `models/`, and the effort in the dim colour after a
  middle dot. Below 900 px it is a 28 x 28 px button with the text in its `title`. "No model" in
  the bad colour when nothing can answer (Send is then disabled); a chosen model that the list
  no longer has is in the signal colour with the reason in its title.
- Menu (`components/ModelMenu.tsx`): above the trigger. "Default" (names the default model),
  the chosen model if it cannot be used (disabled, with the reason), one group per provider
  with its enabled chat models (the image icon where the model reads images, a check on the
  current one), the Effort slider (hidden when the answering model offers no levels; stops are
  "Provider default" and the levels; one PUT per change) and "Manage models" (Settings at Models).
  Keys: the trigger opens on click, Enter, Space, ArrowDown or Ctrl+M; Up, Down, Home, End, Enter,
  Space and typed letters in the list; Tab goes to the slider and to "Manage models"; Escape closes
  and returns the focus. A click outside, a resize or a scroll of the page closes it.
- The `.dot` with the model left the header; Defaults has no reasoning-level row.
- Widget: a chip `.widget-model` in the status line opens the sheet "Model and effort"
  (`components/Sheet.tsx`, the widget's one sheet; `sheet` in the store). Ctrl+M opens it and never
  mutes; while a sheet is open the widget's keys do nothing and Escape closes it. The sheet keeps
  the night tokens in both themes; an approval card stays above it.
- House popup (`components/popup.css`): `.pop`, `.pop-head`, `.pop-item`, `.pop-text`, `.pop-hint`,
  `.pop-check`, `.pop-sep`; the settings `Dropdown` takes its look from the same file.
- Verified by `scripts/test-picker-web.py` (with `scripts/picker_web_lib.py`): a real daemon behind
  a proxy that mocks the model and session routes, headless Chrome, dark and light at 1200x820,
  700x500 and the widget size 340x460, screenshots in `/tmp/kagent-s41-shots/`.

## 12. The left sidebar (S42)

Spec: `sidebar.md` (its section 5 is this section; the amendment of 2026-11-27 wins where
they differ). The number is 12, not 11: S41 took 11.

- Frame: `App.tsx` has `header`, then `.shell` with `components/Sidebar.tsx` and `main`. The
  sidebar is 240 px expanded or a 48 px rail from 900 px of width (remembered:
  localStorage `kagent.sidebar` = `{view, collapsed, closed}`); below 900 px it is a
  drawer over `main` inside `.shell` (280 px at most, z-index 15, a scrim, Escape and a
  click on the scrim close it, the focus goes into it and back to the toggle). The toggle
  is the first control of the header (`aria-expanded`, `aria-controls="sidebar"`).
- From the top: New session; Search sessions (title or folder; Escape clears; the result
  is flat, each row with its folder's name first); Projects | Recent; the list; the views;
  and, above Settings, the foot. The list scrolls and the rest does not; in a window under
  620 px high the views tighten and the sidebar scrolls before the list shrinks away.
- Projects: Pinned, a section per folder (name, count, chevron; closed ones are
  remembered; a `+` on hover and focus starts a session in that folder), then This
  machine. Recent: Today, Yesterday, Previous 7 days, Previous 30 days, Older (calendar
  days, local time). A row is a 32 px button (pin, title, "N agents", a pulsing dot while
  a turn runs) with a `...` button (hover, focus, the open row) and a right click that
  open the same menu (`components/Menu.tsx`): Pin or Unpin, Attach or Change folder...,
  Detach folder, Delete. "Attach folder..." is a popup (`AttachMenu.tsx`): a path field and
  the projects of `GET /api/projects`; a refusal shows under the field.
- Keys: Up, Down, Home and End move among the headings of folders and the rows; Enter and
  Space act; the `+` and the `...` come after their heading or row in the tab order.
- `/project <path>` in the composer attaches a folder (`/project` alone detaches); the
  notice says the result or the daemon's refusal.
- Foot: the permission mode as a full-width row (dot, name, chevron) with its menu above it,
  and the theme as an icon button (light, dark, auto, in that order). In the rail: the dot
  (the mode in its title, its menu on the right) and the theme icon.
- Widget: the Sessions sheet holds New session, the search, the switch, the list and the
  seven views (no foot: the widget keeps its own permission select). A view expands the
  window and opens it.
- Files: `components/Sidebar.tsx`, `sidebar/` (`SessionList`, `SessionRow`, `AttachMenu`,
  `sections.ts`, `store.ts`, `prefs.ts`, `useNarrow.ts`), `sidebar.css`, `sidebar-foot.css`,
  `Menu.tsx`, `ThemeSwitch.tsx`; the session types moved to `sessionApi.ts`, and the daemon's
  events and the start of the window to `storeEvents.ts`.
- Verified by `scripts/test-sidebar-web.py` (with `scripts/picker_web_lib.py`): 162 checks in
  headless Chrome, dark and light at 1200x820, 700x500 and 340x460, screenshots in
  `/tmp/kagent-s42-shots/`.

## 13. The Local models page (S47)

From v0.0.3 the cards described here stand on five pages (section 30); what each card does is unchanged unless section 30 says otherwise.

Section `local-models`, group Models and voice, under Models after Providers (`sections/LocalModels.tsx`; one file per piece under
`settings/local-models/`: `Machine`, `Group`, `Row`, `jobs.ts`, `api.ts`, `local-models.css`). The menu has 17 pages; the
deep link is `#view=settings&section=local-models` (the link parser accepts a hyphen), and `ui show` takes the same id.
`GET /api/local-models` is read on open and after each `localModelsChanged` that removed a pull; the event itself only
replaces the pulls, so the bars move without a request.

- Ollama not reachable: one card, "Ollama is not running", with `systemctl start ollama` / `ollama serve`, a line that KAgent
  does not install Ollama, and Refresh. Nothing else is shown.
- Machine card: the card's name, a bar (used by other programs, free) with "9.3 GB free of 12.0 GB", RAM, and Ollama's
  state with its version. No card: "No graphics card found: models run on the processor and are slow."
- Four groups (Chat, Vision, Embedding, Speech to text), each a list of rows, the Recommended row first. A model with two
  jobs is a row in both groups with the same download and the same buttons. A row: name, badges (Recommended, Installed, and
  what it is used for), the id in mono, size and "needs about N GB", the note, the fit chip (Fits green, Tight amber, Too
  big grey, Slow amber), and one of: Download (disabled, with the reason in its title, when Ollama is down or the model is too
  big), a bar with "x of y" and Cancel (a waiting one says so and has Cancel), Retry and Dismiss under the error of a failed
  pull, or the installed actions: "Use for vision" (Vision), "Use as fallback" and, for a model with tool calls only, "Use as
  Brain" (Chat), "Add to Models" when Ollama has it and Settings -> Models does not, and Remove (confirmed; disabled while a
  setting names the model). A speech model shows "Not usable yet" and no button.
- "Use for ..." is `PUT /api/settings` with `visionModel`, `fallbackModel` or `chatModel`; the daemon's role check applies and its
  refusal goes to the header.
- Last card: "Other installed models" (in Ollama, not on the list): ids and sizes, no buttons.
- Verified by `scripts/test-local-models-web.py` (58 checks, a mocked API on `picker_web_lib.py`, `KAGENT_DIST` for a build of
  the current tree): each chip, the badge and its order, the 4 GB and no-card and no-Ollama states, a download with progress,
  Cancel, a queued and a failed row with Retry, "Use for vision" and "Use as fallback", Remove with its confirmation, dark and
  light at 1200x820 and 700x500, no console error; screenshots in `/tmp/kagent-s47-shots/`.

### 13.1 The model library on the page (v0.0.3)

Cards, in order, under the Machine card (`settings/local-models/`: `Machine`, `Picks`, `Find`, `Downloads`, `FolderCard`, `MoveCard`, `Library`, `ModelDialog`,
`library-api.ts`, `hub-api.ts`, `folder-api.ts`): the Machine card lists every graphics card with its own bar, "All cards together: N GB", free RAM,
the switch "Offload to RAM", Ollama and `llama-server` (installed, or what to install: KAgent installs nothing); **My list**
(the owner's file, with the note about models with their refusals removed once, dismissed in `localStorage`
`kagent.lm.refusalNote`, and "Add the verified suggestions" on an empty list); **Find models** (search box, sort, hits with
licence, downloads and likes, More results, the token field as a password input); **Download from Hugging Face** (a repository
and a file typed by name, and the downloads with bar, Pause, Resume, Cancel); **Models folder** (above the Library: the folder in use, its state in words, Change with a confirm, Check again, Use the folder that is there
now, and Move from the old folder with its plan, Start, progress and Cancel: `models-folder.md` section 9); **Library** (the files outside
the layout listed as not loaded, Add from disk, each file with its header, where it fits, Register with Ollama or Unregister, Start with llama-server or
Stop server, Measure speed, Forget or Delete); then the shipped groups of section 13.

**Set up llama.cpp** (`settings/local-models/Setup.tsx`, `setup-api.ts`; `local-models.md` section 13F.9): beside the llama.cpp models. Before
any click it says what will be downloaded (the tag, whether KAgent pinned it or "digest from GitHub, not pinned by KAgent", the backend and
why, each archive with its size, from github.com), where it goes, the disk needed and free, and that a llama-server that is not KAgent's is
left alone (each with its ports, unit, graphics memory and the command the owner runs to stop it: KAgent never stops it). A tick "Start the
router with KAgent" (off). Buttons: Set up llama.cpp, Check for a newer build (then Update), Roll back, Remove; each asks first and says what
it will do. Progress comes from the downloads of the group `llama`; the end shows the router and the load test. Text that comes from the
release or from a program is shown as text only. A row that needs llama-server says so
and its Start is disabled with the reason when it is not installed.

The dialog (`ModelDialog`, a wide `Dialog`): warnings first (non-commercial, licence not stated, gated), the facts, the files as a
table (file, quantisation, size, where it fits, Download) with one "Recommended for this machine", companion files named, the card
as text in a `<pre>` (never HTML; no image is loaded; a link in it is listed as text with its https address and opens on a press,
`target=_blank rel="noopener noreferrer"`), "Open on huggingface.co" and "Add to my list". Verified by
`scripts/test-local-models-web.py` (68 checks) and `scripts/test-library-web.py` (70 checks), dark and light, with
`KAGENT_DIST`; the mock routes are in `picker_web_lib.py`, the shared fixtures in `library_web_lib.py`.

## 14. The Screen watch card (S48)

The card of the page Desktop -> Screen watch (`settings/screen-watch/Card.tsx`, imported by `sections/ScreenWatch.tsx`). Rows: "Allow
screen watch" (`screenWatch.enabled`), "Model" (from `GET /api/screen-watch/model`: the model id in mono and where it runs, or the
refusal in red with a button "Open Download models"), "Default length" (a select, 5 minutes to 2 hours), "Look every" (a select, 5 to
60 seconds), "Confirm a hit with the cloud model" (`cloudConfirm`, with the words "one frame goes to your cloud vision model") and
"Also tell me on Telegram". Each control saves on change with `PUT /api/settings {"screenWatch": {...}}`; a missing field reads as its
default. The chip is `components/WatchChip.tsx` (`watch.css`): see `screen-watch.md` section 4. Verified by
`scripts/test-screen-watch-web.py` (62 checks, a mocked API on `picker_web_lib.py`, `KAGENT_DIST` for a build of the current tree):
the chip from the daemon at load and from the event, the countdown, the popover and its updates, paused, each end state, Stop, every
view, the widget, the card in both themes at 1200x820 and 340x460, each save, the refusal and its link; screenshots in
`/tmp/kagent-s48-shots/`.


## 14b. Storage and power: the cards of `settings.footprint` (R4, R5)

The page Desktop -> Storage and power (`settings/footprint/Card.tsx`, imported by `sections/Footprint.tsx`). Its cards edit every key of
`settings.footprint` (`config.md` section 22, `footprint.md` sections 7.1 and 8.2) in three cards:

- **Window**: "Keep a hidden window warm" (`windowKeepWarm`, a switch), "Close a hidden window after" (`windowCloseAfterSecs`, seconds, 0 to
  3600, 0 = at once), "Memory flags on the window" (`windowFlags`, a switch; the hint says to turn it off if the microphone or the orb breaks).
- **What is kept**: whole numbers `sweepHours` (1-168), `screenshotDays`, `imageDays`, `taskOutDays` (0-3650, 0 = no age limit), `logsMaxMb`
  (5-2000), `cacheMaxMb` (10-5000), `auditRotateMb` (1-1000).
- **Local models and power**: `keepAliveMinutes` (0-240), "Unload an idle local model" (`unloadIdle`), "Save power on battery" (`batterySaver`).

Switches save on change; the numbers of each card are one form with its own "Save" (one `PUT /api/settings {"footprint": {...}}` with the changed
keys of that card only, the daemon merges). The same ranges are checked before saving, with the server's wording ("must be between lo and hi") under the field, and Save
stays off while one is wrong; a refusal of the daemon shows in the page header as for every save. The cards fit from 360 px (one column, the
number fields full width) to full screen; `scripts/test-settings-layout-web.py` sweeps them with their page.

## 15. The model chooser and usage (v0.0.3)

Specs: `chooser.md`, `usage.md`. Settings -> Models -> Model settings: the four fields of the card "Text" and the model of the subagent profile
form are chooser fields (`components/chooser/ChooserField.tsx`); each provider row in the list has a thin bar with the
percentage of its tightest limit (none when it has no limit), and the provider card has a "Usage" block after its form
(`sections/models/UsageBlock.tsx`): its limits as bars, today's and this month's requests and tokens through KAgent, per model,
the time the last limit was seen, and the known-limit fields (a total, a unit and a window per row; Add limit, Remove, Save
limits: one `PUT /api/settings {"usage": ...}`). A local provider shows "no limits" and its counters only. Verified by
`scripts/test-chooser-web.py` (112 checks) and `scripts/test-usage-web.py` (105 checks); screenshots in
`/tmp/kagent-v003-chooser-shots/`.

A model's row on the Models page is one line: the name alone shrinks, cut with "..." (its title has the whole id). A list under 520 px hides the price,
under 340 px also the context size (both stand in the edit dialog); a badge that has no room beside 60 px of name is hidden, the last
ones first (a tag that warns comes first). Nothing starts a new line.

## 16. The shell: the address and the layout rules (v0.0.3)

Spec: `shell.md`. What this document says about the screen changes in three places:

- **Pages are addresses.** The open settings page is the path `/settings/<id>` (a plain `/settings` is the page used last, remembered in
  `localStorage` `kagent.settings.section`, and is filled in); the old `#view=settings&section=<id>` link is read and replaced. Back
  and Forward move between pages like between any two places.
- **One frame.** `SectionPage` is the frame of a page: a header (title, a line, the actions, the save result) over the one scrolling body
  (`data-scroll-root="page"`). Both sit in the same column, `min(100%, 960px)` (`--page-w`), or `min(100%, 1600px)` (`--page-w-wide`) with
  the `wide` prop for a page with a list and a detail (Models, Skills, Memory). Below 900 px the menu is the `Dropdown` `.settings-jump`.
- **No native select.** `settings/Select.tsx` takes the `<option>` children of a select and draws a `Dropdown`; the trigger carries `value`
  and the options `data-value`, which is what the headless suites read and click.

## 17. The MCP servers and Import pages (v0.0.3)

Specs: `mcp-client.md` section 7, `import.md` section 6. Both are pages of the group "Agent" (`/settings/mcp`,
`/settings/import`; ids in `ui.rs` `SECTIONS`). Suite: `scripts/test-mcp-import-web.py`.

- **MCP servers**: a warning that a server is a program with the owner's rights and that its text is untrusted; the master switch
  (`mcp.enabled`); Add a server (name, command, arguments one per line, variables as `NAME=value` lines, folder, the warning, a box
  "I trust this command"; checked in the form before anything is sent); per server a card with its state badge, its command in full,
  the variables' names, the last error line, Restart, Log, Remove (asks first), and per tool the two switches (Enabled, Read-only),
  the description, what the server says about itself ("KAgent does not rely on it") and, when it changed, the accepted text beside the
  new one. A tool never seen is off. The page reads the state again every 3 s.
- **Code graph** (`mcp-client.md` section 10.7, a card under the servers): the switch and the checkout folder (`codeGraph`, saved with
  `PUT /api/settings`), "uv not found" or "Checkout not valid: ..." when so, the owner's install commands as text, and per project its
  folder, a state badge, a note, and "Allow this folder" for a refused project (`codeGraph.allowLinks`). Read with the servers every 3 s.
- **Import**: four steps in a rail (Found, Choose, Preview, Import). Found counts per source (sessions, date range, size, folders) and
  reads no session; Choose has a tab per found source, a folder list (all chosen to begin with, Select all, Clear, nothing chosen is
  allowed and disables Preview), the period (7, 30, 90 days, all) and a switch that makes projects of folders that are not one; Preview
  is a dry run with the counts and a row per session with its reason; Import is the real run with a progress bar, the result list and
  "Open the first imported conversation". The chat shows a banner for an imported conversation (source, date, how many messages, that it
  is history and a new message is a normal turn).


## 18. Routes, credentials and the Usage page (v0.0.3, 2026-11-29)

Specs: `routes.md` section 9, `usage.md` section 13, `chooser.md` section 7.

- **Settings -> Models -> Routes** holds the card **Routes** (`sections/models/RoutesCard.tsx`): a block for each route (name, job, `route::<name>`, Delete
  route after a question) with its entries in order, each with the model and its provider (and the key's name), a state chip (ready, cooling, out, kept for you, no key,
  switched off) with the reason in the daemon's words, a key by name when its provider holds some (a select: "Default key" and the names), Up, Down and Remove,
  "Add a model..." (the chooser) and "New route" (a name, a job, a first model, Create route; a name that is held or has a bad character says so and Create stays
  off). Each change is one `PUT /api/settings {"routing": ...}`. The card says the rule: it is for reliability and for keys that are the owner's; KAgent does not create
  accounts or rotate identities to multiply a free quota. The menu has 21 pages.
- The provider card gets **Credentials** (`CredentialsBlock.tsx`) before the Usage block: the names with "key stored", Remove (a question; a refusal that a route
  names it is shown) and "Add credential", a dialog whose first line is the rule in one sentence, a name, a key (a password field) and Add credential. The key is sent once and
  is nowhere on the page afterwards.
- The known limits of the Usage block are editable in place: a total that is changed and left (or Enter) is saved with the rest of the provider's list when the list is valid;
  a new row, a unit and a window still go with Save limits.
- **Settings -> Usage** (`sections/Usage.tsx`, `settings/usage/`): the range (Today, 7 days, 30 days, Month with a picker of the last 13 months), the totals, the bars by day
  (Requests or Tokens, stacked by who used it, plain SVG), the table, the limits now, Export CSV and Export JSON, and the loading, empty and error states. Deep link
  `#view=settings&section=usage`, `/settings/usage`; `ui show` takes `usage`.
- Verified by `scripts/test-routes-web.py` (105 checks) and `scripts/test-usage-page-web.py` (139 checks); screenshots in `/tmp/kagent-v003-routes-shots/` and
  `/tmp/kagent-v003-usage-page-shots/`.
## 18. Browser: Pair an extension (v0.0.3, `extension.md` section 5.1)

`settings/sections/Browser.tsx` ends with the card `settings/extension/PairCard.tsx` (`GET /api/extension`, read again on `extensionChanged`): the switch
"Allow the extension" (`extension.enabled`, protected from the `settings` tool), the button **Show a code** (the six digits in large type with a
countdown "Good for N seconds, once"; it leaves the screen when the code runs out or is used), the extension's id, and the list of paired extensions (name,
id, created, last used, never a key or a hash) each with **Revoke**, which asks first. A paired extension that is revoked answers 401 from its next
request. Settings -> Memory shows a memory captured from a page with the badges "browser" and "not accepted" and the button **Accept** (`PUT
/api/memory/:name {reviewed: true}`); opening it does not accept it. Verified by `scripts/test-extension-web.py` (dark and light, 1200x820 and 700x500).

## 19. Time tracker (v0.0.3, `time-tracker.md` section 9; sub-pages v0.0.4)

Work group, after Projects, the parent **Time tracker** with five sub-pages (`ui.rs` `SECTIONS`; `show settings <id>` opens each). Cards, top to bottom:

- **Time tracker** (`time-tracker`): **What is recorded, and where** (first run, always shown); **Time tracker** (the switch "Record my time", the only
  place it can be turned on; the state line; Pause 30 min and Pause until resumed; Record now outside the hours; the session line, "not available on
  this session" where the focused window cannot be read); **Your data** (keep days, Forget the last 15 minutes, Delete everything behind a
  confirmation); **Today** (blocks, each opening to its activities, each with Delete).
- **Work hours** (`tracker-hours`): **Work hours** (days, start, end); **What counts as work** (four lists, one entry a line: work folders, included
  applications, excluded applications, excluded titles; the shipped exclusions are shown).
- **Tickets and breaks** (`tracker-breaks`): **Current ticket** (set, clear); **Switching tickets** (ask, after, every, notification only, speak: a
  disabled switch while notification only is on); **Breaks** (stretch, eyes, lunch and its time, end of day, speak them).
- **Evidence** (`tracker-evidence`): **Evidence** (one switch per source; Collect today, disabled while the tracker is off).
- **Jira** (`tracker-jira`): **Jira**, **Work log files**, **Logging to Jira**, **Mirror tickets to Jira**.

While the tracker is off, each sub-page starts with one line, "The time tracker is off: nothing is recorded.", with a link to the switch; its cards stay,
so the tracker can be set up before it is switched on. A card that reads a route shows "Loading..." and a failure with "Try again". The title bar chip
and the toasts of the questions are `notices.md` and `time-tracker.md` section 9. Checked by `scripts/test-tracker-web.py` (dark and light, 1200x820,
the widget, 700x500) and `scripts/test-settings-work-web.py`.


## 20. Markets (v0.0.3, `markets.md` section 10; sub-pages v0.0.4)

Watching group, after Network, the parent **Markets** with three sub-pages (`ui.rs` `SECTIONS`; `show settings <id>` opens each). Cards, top to bottom:

- **Markets** (`markets`): **Market watch** (the switch "Watch my markets", the only place it can be turned on, and the four lines of the boundary: no
  orders and no trading key, no forecast, every text ends with its basis and Not advice, nothing wakes you at night); **Watchlist** (add a ticker, name
  and class; aliases; Remove); **Holdings in one currency**.
- **News and prices** (`market-feeds`): **News feeds** (the starter list with a switch each, its terms note and what happened at its last read, the
  owner's own feeds, Add a feed with Test); **Prices** (Kraken, no key; Alpha Vantage with the password field "Stock data key", "disabled: no key yet",
  the day's requests used).
- **Alerts** (`market-alerts`): **Price thresholds** (percent and hours per class); **How urgent is it?** (the table: id, urgency, types, sources,
  watchlist, price, new only, max age, note; Up, Down, Remove, Add a rule, Use the shipped table, Save the table; a refusal of the daemon is shown in
  the header); **How you are told** (Telegram and Desktop per urgency, speak now alerts, quiet hours, the evening time, the cap an hour); **Reading
  headlines** (the local model, and a cloud model for headlines, off, the page says only the headline is sent).

While market watch is off, each sub-page starts with one line, "Market watch is off: nothing is read or fetched.", with a link to the switch; its cards
stay. A card that reads a route shows "Loading..." and a failure with "Try again". The view is the **Markets** tab of Alerts (`sidebar.md`, amendment
of 2026-11-29). Checked by `scripts/test-markets-web.py` (dark and light, 1200x820 and 700x500) and `scripts/test-settings-work-web.py`.

## 21. Agents (v0.0.3, `agent-integration.md`)

Page `outside-agents` (menu title "Agents", group Connections; `settings/sections/OutsideAgents.tsx`, `settings/agents/`), read again on `agentsChanged`. Cards: **Agent tokens** (a name and an
expiry, **Make a token**; the token is shown once with the file and the MCP line and **I saved it**; the list with created, last used, expiry, what each may call and propose,
**Groups** (check boxes over the groups that can be listed, **Use the defaults**) and **Revoke**, which asks first); **Waiting for you** (the agent's cards, and the proposals with state and
the agent's words as plain text marked "The agent says"); **What agents may do** (`settings.agents.allow`, the default of every token); **Recent requests**. The agent's approval card
(`components/Approvals.tsx`) says "<name> is an agent outside KAgent", lists what will run, puts the reason in a box marked "The agent says (its own words, not KAgent's)" (text only: no
markdown, no link) and has no "Always" and no "This session". Verified by `scripts/test-agents-web.py` (dark and light, 1200x820 and 700x500).

## 14. The Training page (v0.0.3, `training.md`)

Section `training`, group Models and voice, after Usage (`sections/Training.tsx`; one file per piece under `settings/training/`: `Machine`, `Runs`, `NewRun`, `RunPage`, `LossCurve`,
`presets.ts`, `api.ts`, `training.css`). The deep link is `#view=settings&section=training`; `ui show` takes the same id (24 sections). The page reads `GET /api/training` on open,
every 3 s while a run goes or the environment is being made, and a run's page every 2 s. List mode: the **Runs** card (New run, Try the pipeline, the rows with state and counts),
the **Default teacher** card (the chooser, saved in `settings.training`), **The machine** (sandbox mechanism or what is missing, the Rust toolchain and clippy, the training
environment with its one button), and **Night window** (two times and Save window). New run: five steps (area and sources; teacher with the terms sentence for a hosted one only,
and the budget; the students filtered by the card with their fit; the name; when; a summary with the estimate and the refusals) and Start. The teacher chooser sits in a `Row`,
not a `Field` (a `<label>` would forward a click inside the chooser to its button). A run's page: Pause, Resume (not for a `window` or `card` pause), Cancel and Remove (both ask),
the counts and the reasons, the loss curve (SVG), the before and after table, the files, and "Use this model for..." for an offered model. Verified by `scripts/test-training-web.py`
(95 checks, dark and light, 1200x820 and 700x500, a mocked API on `picker_web_lib.py`).


## 22. Settings take over the sidebar, pages fit every size, the close button (v0.0.3, 2026-12-05)

The owner's four requests of 2026-12-05.

1. **The settings menu replaces the sidebar.** Pressing Settings in the sidebar replaces the sidebar's content (not a second column) with a **Back** button at the top, under the
   sidebar's top bar and status row, and the menu of the sections (`settings/SettingsMenu.tsx`). The page no longer draws its own
   menu column. Back, and Escape when nothing else is open (no dialog, menu or Dropdown list, no focus in a field, the drawer shut), return to the normal sidebar and to the view the owner
   was on before Settings (`components/sidebar/settingsMode.ts` records the last view that is not Settings; a window opened on a Settings address goes back to the chat). A section is
   still a deep link (`#view=settings&section=...`) and a reload keeps the place. A collapsed sidebar (the rail) is opened to the menu while Settings is shown, from 900 px of width. Below
   900 px the inline sidebar stays the rail and the drawer (the toggle) shows the settings menu with Back; the page's own select (`.settings-jump`) stays at the top of the page.
   - **The menu is a tree.** A parent is a button with `aria-expanded` and a chevron, its sub-pages are indented under it. Only the parent of the open page is unfolded on entry; the owner
     can unfold another by hand. A click on a parent opens its first page and unfolds it; on the parent of the open page it folds or unfolds. The open page has `aria-current="page"`;
     a folded parent of the open page is marked as active. In the menu Up, Down, Home and End move, Right unfolds, Left folds or goes to the parent, and Tab goes on as everywhere.
     Opening a page scrolls its item into view inside the menu (nothing outside the menu scrolls).
   - **Search.** A field "Search settings" on top of the menu filters over title, parent title, description and keywords, ignoring case and accents (`settings/search.ts`; every
     word typed must be found). The results are a flat list, "Parent / Page", titles first; Enter opens the first. Escape clears the field, and with an empty field leaves Settings
     (in the drawer it closes the drawer). Nothing found: "No setting matches."
   - **Narrow window.** The drawer shows the same tree; the page's select names a sub-page "Parent / Page".
2. **Every page fits.** At 2560x1440, 1920x1080, 1200x820, 800x600 and 360x640, dark and light: no horizontal scroll of the page, no control outside the window that cannot be scrolled to, the
   body of a page scrolls when it is taller than the window, long text wraps or is cut with a title. The causes are fixed in the shared layout (`settings-shell.css`, `shell.css`, `controls.css`), not in a page.
   The header of a page is bounded (it scrolls inside itself in a short window) so a long description never takes the window. Checked by `scripts/test-settings-layout-web.py`.
3. **A warning never takes the window.** Cause found by reproducing at 360x640, 500x400 and 800x300: the amber notices (`toasts.css`, an `error` toast has the amber `--signal` edge) are
   `position: fixed` with no height limit and at 360 px as wide as the window, so one long warning covered the sidebar's toggle and New session and several covered everything. Now the stack has
   a bounded height (45 % of the window, it scrolls inside itself, "Dismiss all" stays at its top), leaves the 48 px rail free, and a toast's text is 2 lines in a short window. The amber bars in
   the flow (`.ul` the usage line, `.mcp-warning`, `.banner`, `.imported-banner`, `.agent-readonly`, `.root-banner`, `.hc-error`) share one rule: at most 30 % of the window high, they scroll inside
   themselves and wrap long words. The suite shows one, several and a very long warning at 360x640, 500x400 and 800x300 and checks the sidebar's controls stay reachable.
4. **The close button** (main window only, `?app` and not the widget): a button at the top right of the page (the window buttons group `.winbtns`, `shell.md` section 10.13: in the strip `.winbar`, or in the side pane's header while it is open; `aria-label` "Close window", title "Close the window; KAgent keeps running
   in the tray"). It posts `{mode: "hidden"}` to `/api/ui/window`, the call "Hide to tray" makes: the daemon's own path (`footprint.md` section 8.1), which ends the window's browser at once with the
   default `windowKeepWarm` off and `windowCloseAfterSecs` 0, and leaves it minimized when the owner chose to keep it warm. A plain browser tab and the widget do not show it.
   Since `shell.md` section 10.9 the main window has no system frame: the same strip is its bar. A drag on it moves the window, a double click maximizes or restores it, and a **Maximize**
   button (`aria-label` "Maximize", "Restore" while maximized) sits before Close. They post `/api/ui/frame {drag: "move"}` and `/api/ui/window {maximize: "toggle"}`.

## 23. The Network view and Settings -> Network (v0.0.3, `network-guard.md` section 14; stage N4, actions N6, lockdown N8)

- A top-level view `network` ("Network", sidebar icon `shield`), after `security` in `VIEWS` (`web/src/nav.ts`), the sidebar and the
  daemon's `ui.rs`, so `ui show {view: "network"}` opens it.
- Cards: Status, Threats, Devices, Live connections (refresh every 10 s only while the view is visible), Interfaces, Blocks, Lists, DNS
  (N9), Lockdown (N8). What each holds: `network-guard.md` section 14.
- Every string from the network (host names, DNS names, comments, log lines) is rendered as plain text, never markdown or a link.
- The router form ("Network (MikroTik)" card of Security) moves to a settings section `network` (group Watching, after `watchers`) with
  the blocking switch `netguard.blocking.enabled`, the caps and, from N9, the DNS sessions. Turning blocking on shows a confirm sheet
  with the setup lines the router needs (`kagent-rw` user and the raw rules).
- Remove-all, lockdown and list changes open a confirm sheet; no tool reaches them.
- **Lockdown (N8)**: a card after Blocks with a red "Lock down the house" button, the minutes (5, 10, 15, 30, 60; 10 chosen), the state of
  the `kagent:lockdown` rule, and while one is on a countdown from the router's remaining time and "End now". The sheet says what stops
  (the internet of every device, KAgent's cloud models and Telegram too), what keeps working (the LAN, the router, KAgent's window), that
  the router ends it by itself, and the daemon's refusal before the confirm (`network-guard.md` sections 22.5, 22.6).
- **DNS (N9)**: a card with a device picker, the minutes and "Watch DNS for N minutes"; the sheet says the cost (FastTrack off while it
  runs) and what it cannot see (DNS over HTTPS); while it runs a countdown, Stop and the names (read every 3 s while shown); off, the switch
  `netguard.dns.enabled` with its sheet (`network-guard.md` section 23.9).
- **Stage N4 (read-only) builds** (`web/src/views/Network.tsx`, `web/src/views/network/`, `web/src/settings/sections/Network.tsx`):
  - Sources: `GET /api/net` (configured, the router's error; read on open and on "Check again"), `GET /api/netguard`, `/devices`, `/rates`,
    `/blocks`, `/lists`, `GET /api/alerts` (rules `guard-`, `flow-`, `router-`, `lan-`: no route of its own), and `GET /api/netguard/connections`
    only when the owner presses "Read connections" (or has ticked "Refresh every 10 s", off by default).
  - **Three states are never mixed up.** *Not set up* (`configured` false): the Status card says so with a button to Settings -> Network, and the
    cards that need the router say "needs the router", never "no devices". *Unreachable* (configured, the router does not answer): Status says
    so with the router's own sentence as plain text; Devices are shown as "last known" with that note; Interfaces and Connections say "needs the
    router". *Reachable*: the real lists, where an empty list reads "none" with its meaning ("no threats in the last 7 days").
  - **A cut table says so**: `cut` shows "The router's table was cut: showing N of TOTAL connections"; `unreadable` shows how many entries were not
    read; a refusal (502) shows the sentence of the daemon.
  - **Refresh**: Status, Devices, Interfaces, Blocks and Threats are read every 15 s only while the view is mounted and the page is visible
    (`document.hidden` false); the interval is `window.setInterval`, so the idle page (`footprint.md` section 8.5) stops it and reads once on
    return. Leaving the view stops everything. A connection read never happens on its own.
  - **Windowing**: the connection rows have one height (30 px) and are drawn by a fixed-row window (the rows in view plus 10 each side, two spacers);
    5000 rows hold at most about 60 nodes. A cell is one line with an ellipsis, so a narrow window never scrolls sideways.
  - **Plain text**: every string is a React text node; no markdown, no HTML, no link, whatever the router or the DNS answered.
  - Not on the page until the stage that owns them: vendor, traffic now, quarantined and "rename" of a device, "ended today" and undo of blocks,
    editing a list, the buttons of Threats (N6), DNS of a device (N9), Lockdown (N8), "flow data fresh" (no field in the N3 overview).
  - **Settings -> Network** holds the router form (host, user, password, flow port, honeypot IP, trap user, HTTPS, the pinned fingerprint) with
    "Save and connect" and the result line. The password field is write-only: never filled from the daemon, empty after a save, never in the
    answer of `GET /api/net`. The blocking switch and the caps come with N6 (they need the confirm sheet). Security keeps the tripwires and the
    report and shows one line that points to Network; the old places of the form open the new page: `/security/network`, `/security/router` and
    the legacy `#view=security&section=network` (or `router`).
- Until N4 and N6 are built, the owner switches blocking on in `settings.json` (or `PUT /api/settings`); the refusal of
  `router_block_ip` says so.

## 24. Settings -> Projects (v0.0.3, Part 3 of projects-and-memory)

A section `projects` ("Projects", group Work, under the parent Projects; `ui.rs` SECTIONS and `registry.ts`; icon `folder`). One wide page of two
columns (`wide`; below 900 px one column, the list first), as Models and Skills. It writes only the registry routes (`api.md`, `/api/projects`),
the session routes that exist (`PUT .../archive`, `DELETE /api/sessions/{id}`) and `PUT /api/settings` for `desktop.projectRoots`. No new
route but the extended `PATCH /api/projects/{name}` (and `PUT /api/settings` for `desk.auto`, below). It reads `GET /api/projects`, the sessions the window already holds (`GET /api/sessions`, filtered by the folder: they stay in step with Open, Archive and Delete), `GET /api/tickets`
(the `count` of the project's entry) and `GET /api/coders` (the profiles). The page is read again after each change.

**Left column**

- **Added**: one row per entry of `added` in file order: the name (a hidden one has the badge "hidden"), the path in `--dim`, and "n sessions,
  n tickets" (sessions of the folder not archived; tickets from `GET /api/tickets`; no memory count is shown in the row). A click picks the project (`aria-pressed`); the first is picked at the start.
- **Available**: one row per entry of `available` (the folders under the roots that are not added), name and path, and **Add**
  (`POST /api/projects {path}`); the row moves to Added. A refusal shows under the list.
- **Project folders**: the field of `desktop.projectRoots` (one per line) with **Save folders** (`PUT /api/settings {desktop: {projectRoots}}`,
  as Desktop and apps); the lists are read again after it.
- **Add a folder**: a path field and **Add**; the daemon's check of `sidebar.md` section 3 decides (absolute or `~/`, a directory, not
  KAgent's own folder), and its refusal shows under the field. On success the folder is Added and picked.

**Right column, for the picked project** (a short line "Pick a project" while none)

- **Name** (a field, saved with **Save** with the other three): a name another project has (any case) is refused by the route (409) and the
  message shows under the field; nothing is changed.
- **Default coding agent profile**: a select of the profiles of `GET /api/coders` (their names) with "Global default" first, which sends `""`.
  A saved profile that is not listed (removed since) stays as a last option marked "(missing)".
- **Note**: free text (a textarea, at most 2000 characters).
- **Unhide**: a button, only while the project is hidden (`PATCH {hidden: false}`); a **Hide** button while it is not. **Remove from the list**
  (`DELETE /api/projects/{name}`, with a confirm that says sessions, tickets and memories stay) is on the page too.
- **Provider rule**: one line with the rule's mode of the project from `settings.projectRules` ("No rule", "Local providers only", "Only the
  providers: ...") and a link **Open the provider rule** to Settings -> Project rules (`setSection("project-rules")`). That page is not rebuilt
  here. It picks its project from a list; the link carries the folder in `store.ruleFolder`, which that page reads once to start on it.
- **Sessions**: the sessions of the folder, open ones then archived ones (a label "Archived"), newest first, with a search field (title,
  case-insensitive, over both). A row: title, date, and **Open** (the chat view with that session, `openSession`), **Archive** or
  **Unarchive** (`PUT /api/sessions/{id}/archive`), **Delete** (`DELETE /api/sessions/{id}` after a confirm). A refusal (409, a running
  conversation) shows on the page. Sessions of subagents are not listed (as the sidebar).
- **Start work** (`factory.md` section 12.11): the switch "Start work when I move a ticket to todo", off by default, writing
  `desk.auto[<folder>].on` through `PUT /api/settings` (a protected key: the window is the owner). Switching it on asks first and says what it
  means: which model plans, how many plans a day, that only the PLAN starts and the build waits for Go, and that Fable may be billed as usage
  credits. While it is off the hint says: "Off: moving a ticket to todo starts nothing. A new ticket that is ready is still planned at once
  while Ticket plans -> plan at once is on." The value shown is the daemon's `autoStart` of the entry.
- **Tickets**: "n tickets" and the link **Open tickets**, which opens the Tickets view with the project selected (`openTicketsFor`).
- **Memory** (Part 7): the project's memory folder, the SAME tree component as Settings -> Memory (section 25), holding only the memories
  that carry this project's folder (`project` equal to the entry's path), with the same detail under it. Nothing is read or written but the
  memory routes (`GET /api/memory`, and what the detail does). No memory of the project: one line says so.

Checked by `scripts/test-projects-settings-web.py` (headless Chrome against the mock API, dark and light at 1200x820).

## 25. Settings -> Memory as a tree (v0.0.3, Part 7 of projects-and-memory, `memory.md` section 13)

The page keeps its top (the switch, "Search by meaning", the stats line, the two core editors) and the two columns below it. UI only: the tree is
grouped client-side from `GET /api/memory`; no route is added or changed.

**Left: the tree** (`MemoryTree`, `web/src/settings/memory/MemoryTree.tsx`), under the search box and the type filter (both stay, and
narrow the tree: the counts are of what they leave).
- Pinned on top: **Needs review (n)** (the memories written by the agent or captured and not reviewed), then **All memories (n)**.
- Then the folders the store derives (`memory.md` 13.1): `core` (the two core files; a click on one goes to its editor above), `people` (type
  user), `feedback`, `machine`, `reference`, and `projects/<leaf>` for a memory that carries a project, whatever its type (a `project` type
  without a project is a `reference`). A folder with nothing in it is not shown; each shows its count.
- A click on a folder picks it (`aria-pressed`) and lists its memories under it; Needs review lists the ones that wait; All shows every
  folder with its memories. A click on a memory opens it on the right; the rows are the old ones (name, badges, description, updated).
  A picked folder the list no longer holds falls back to All.

**Right: the editor**, unchanged (`MemoryDetail`, `MemoryEditor`: view, edit, accept, mark reviewed by opening an agent's memory, forget,
delete). A `[[name]]` in a body that names a memory there is shown as a link; a click shows that memory (search, filter and folder are reset
so it is in the tree) and opens it. A `[[name]]` of no memory stays text. The body is text, never markup.

**On Settings -> Projects** the same `MemoryTree` shows the picked project's memories (`ProjectMemory`): its one folder `projects/<leaf>` and
Needs review, with `MemoryDetail` beside or under it. Both pages read the list again on `memoryChanged`.

Checked by `scripts/test-memory-web.py` (the tree, counts, folders, search and filter, links, reviewed, forget, delete) and
`scripts/test-projects-settings-web.py` (the project's folder), dark and light at 1200x820.

## 26. Settings -> What's new (v0.0.3, 2026-12-19, `whats-new.md` section 7)

A section under the parent About, after About, in General; no main tab. `registry.ts` has the entry `whats-new` (icon `star` or the nearest existing one) with the component
`sections/WhatsNew.tsx`; `ui.rs` `SECTIONS` holds `about` and `whats-new` (32 ids), and `test-whats-new-web.py` compares the registry with the
daemon's list. The page reads `GET /api/whats-new` once when it opens: a version header with the badge "Installed", one card per feature
(title, text, numbered steps, pictures that open larger on a click), then "Also in this version" by area. Text of the list is data: a string
that fails the page's `isPlain()` is shown as plain text, never through the markdown renderer. About gets the link "What's new in vN". A
one-time toast "KAgent vN is installed" with "See what's new" shows only when `kagent.whatsNew.seen` holds a different version (nothing stored:
save it, no toast). The CSS lives in `web/src/whats-new.css`; the page fits 700x500 and 1200x820 in both skins.

## 27. Rules for every settings form

Every rule can be checked by reading one file. A page is done when all hold.

**Layout**
- A page over about two screens with separate topics is split into sub-pages; a sub-page is a page with a flat id and a `parent`.
- R1. A page is `SectionPage` > `GroupCard`s. No `<section>` or `<h4>` of its own, except the detail side of a `ListDetail`.
- R2. One setting = one `Row`: label and hint left, control right. `Field` (label above) only for a textarea, for text wider than 380 px (paths,
  commands, addresses with a long value), and inside a grid of 3 or more short inputs (`.ui-form-grid`).
- R3. Order in a card: the master switch, the main settings, `Advanced`, actions (Test, Send now), destructive actions last.
- R4. Widths by component only: number 120 px, time 110 px (more where the locale writes AM and PM), text and select up to 380 px, textarea full width. No inline `style`, no page CSS for a width.
- R5. A page with 7 or more cards gets `CardIndex`.
- R21. A visually hidden input sits in a positioned parent (`position: relative`): if not, focusing it scrolls `main`, which has no scrollbar to come
  back with. `main` never scrolls on a settings page (`scripts/test-settings-layout-web.py`).

**Words**
- R6. A label is at most 5 words, sentence case, no colon, and never repeated by the control beside it (`Toggle` gets `title`, not `label`).
- R7. A hint is at most 140 characters: what it does, then the range or the default. Longer text goes to `More`. A text that states a SAFETY or COST
  fact is never shortened away: it may move, not vanish.
- R8. Buttons: "Save" in a `FormBar`; "Save key" / "Replace key" / "Remove key" (or token, password) in a `SecretField`; "Remove" for a list entry,
  "Delete" only when data is destroyed.

**Saving**
- R9. Switches, selects, radios and chips save on change.
- R10. Typed values never save on blur. They live in a `useCardForm` draft; the card ends in one `FormBar`. One Save = one PUT with only the changed keys.
- R11. The result shows in the page header (`useSettingPatch`), also when the card has its own route: then call `report(text, failed)`.
- R12. After a refusal the draft stays and the header says why. A secret field is emptied only after success.

**States**
- R13. A value from a GET uses `useLoad` + `CardState`: "Loading..." at once, on failure the reason and "Try again". A `catch` that does nothing is a bug.
- R14. A wrong value shows its reason under its own field, in the daemon's words ("must be between 1 and 240"), as `.ui-inline-bad` with `role="alert"`.
- R15. An empty list is `EmptyState`, or one `.hint` line inside a card.
- R16. A control that is off for a reason says the reason in its hint.

**Safety and access**
- R17. Destructive, or weakens protection: `Confirm danger`, naming what is lost.
- R18. Every control has a name. In a `Row` it comes from the row; `aria-label` stays only where a suite or a list needs a different one.
- R19. Never `display: none` on an input that carries a state.
- R20. Colours by token only: `--rim`, `--rim-strong`, `--ink`, `--dim`, `--ok`, `--amber`, `--bad`, `--ice`, `--glass-2`, `--paper`. No hex, no `rgba()`
  with numbers, no fallback inside `var()`. `--black` is allowed for a shadow or a backdrop (`color-mix`).

**Checked by** `scripts/test-settings-rules-web.py` (no browser): in `web/src/settings/` it fails on `var(--line`, `var(--ink-faint`, a hex colour
or a numeric `rgba(` in CSS, `style={{` in TSX (except the percentage width of a progress bar and a CSS custom property), `type="password"`,
`"number"` or `"time"` outside `form/`, and an `onBlur` that saves. The pages that still break a rule stand in
`scripts/settings-rules-known.txt`, one file and rule per line, in blocks `# S-A` to `# S-H`; an entry that is no longer needed fails too, so the
list only shrinks. The behaviour (keyboard, names, contrast, the shared fields) is checked by `scripts/test-settings-form-web.py`, which builds a
harness of every shared component (`web/form-harness/`, not part of the product build).

## 28. Settings -> Remote access (v0.0.4, `remote.md` sections 3 to 7)

A parent in Connections, after Telegram: the other way to reach KAgent from a phone. `registry.ts` has the entries `remote-access` (component
`sections/RemoteAccess.tsx`) and `remote-devices` (`sections/RemoteDevices.tsx`), parts in `web/src/settings/remote/`; `ui.rs` `SECTIONS` holds
both. Each page reads `GET /api/remote` when it opens and on every `remoteChanged`, and saves through its own routes, not `PUT /api/settings`.
The first page has the State, "How the phone reaches this machine" and the Gateway key, and one line with a link about the paired phones (and a
code in force, and that pairing was stopped after 5 wrong codes). The second page, **Paired devices**, has a line with the state and a link back (in mode `public` also the warning of
`remote.md` section 4.5), then Pair a phone and the list:

| Card | What is there |
|---|---|
| State | one sentence: off; on in a mode at `address:port`; else that the Gateway is starting, not connected or did not start, with the daemon's sentence. "There is no Gateway key yet." While the saved mode is `public`, the warning of `remote.md` section 4.5 |
| How the phone reaches this machine | mode, the acknowledgement (mode `public` only, with the warning, always empty at first), `address`, `port`, `advertise`, `pairingAddress`, `pairingPort`, `certFile`, `keyFile`, one Save button. A refusal stands, word for word, under the field it names, else above the button. `address` is filled in from the view's `candidates` (below). The `push` keys are not shown yet |
| Gateway key | "Issue a Gateway key", or its issue time and "Revoke the Gateway key" behind a question. The key is never shown |
| Pair a phone | "Pair a phone", the QR code (SVG, dark on white), the seconds left, the certificate fingerprint in groups of four, "Stop". A code that ends is gone at once and the card says how: used, expired, stopped, 5 wrong codes. The payload is nowhere as text. Leaving the page (another settings page or view, a close or a reload of the window) ends the code this page made; losing the focus ends nothing, and a code made in another window is left alone |
| Paired devices | name, paired at, last seen, connected or not, failures; the cap. Each device has "Revoke" (below). "No phone is paired." when there is none |

**Revoke a Paired device** (`remote.md` section 10.1). "Revoke" is a danger button on each device's row, named for a screen reader with the device (`Revoke Pixel`). It opens the dialog of section 4, "Revoke <name>?": the phone's sessions end at once, the work it started is stopped, and it has to be paired again. The dialog opens on Cancel; Cancel, Escape and a click outside send nothing. Confirm sends one `DELETE /api/remote/devices/:id`; that row's button is disabled until the answer is there, the other rows' are not. Then the view is read again, so the row goes without a reload, and the header says `Revoked <name>`, with the number of turns and runs that were stopped when there were any. A refusal stands in the card, word for word, until the next revoke; the row stays for as long as the daemon lists the device. A dialog whose device goes out meanwhile (revoked from a phone) closes. The focus goes to the next row's button (else the one before, else the sentence of the empty list); after a refusal back to the same button.

**The address before the first Save** (`remote.md` section 6.5). While no address is saved, the `address` field holds the `preferred` candidate of the chosen mode: of kind `lan` in mode `lan`, of kind `vpn` in mode `vpn`; empty in mode `public` and `off`, and where no candidate is preferred. `port` and `pairingPort` show their defaults and the other fields are empty, so one Save is enough. Under the field, in every mode but `off`, the candidates whose `modes` name the mode stand as buttons, `192.168.0.45 (enp5s0)`; a click puts the address into the field, which stays free text. They are left out when the only one is already in the field. What the owner typed, chose or cleared, and what is saved, is never replaced by a suggestion. Nothing is saved by opening the page, and the acknowledgement is never filled in. Names and addresses are shown as plain text.

## 29. The pages of Models (v0.0.3)

Under the parent **Models**, in this order: Providers (`models`), Model settings (`model-settings`), Routes (`model-routes`), Media and
recipes (`model-media`), Local models (`local-models`), then the pages of section 30. Each page reads only what it shows; a failed read says why, with "Try again".

- **Providers** (`/settings/models`), full width: a row per provider in an `ItemList`: the drag handle (reorders, only with two or more), the
  switch, logo and name (the name opens the provider), the state badge, "3 of 16 models on" (rows of the group "Not used by KAgent" are not
  counted) and the usage bar. The header has Refresh and "Add provider"; the add form takes the place of the list, with "Back to providers".
  With no provider the page shows an empty state.
- **One provider** (`/settings/models/<provider id>`), a `DetailPage` with "Back to providers": the logo and the editable name, the state
  badge, the switch and Test connection in the header; the last error and "Saved" or "Not saved: reason" under it; then the cards Models,
  Connection (API format, base URL, API key, Fetch models), Credentials, Usage, Delete. A provider id is `<template>` or `<template>-N`,
  which the address takes as it is. Back, Forward, a reload and a direct link work; an id that names nothing says "This provider does not
  exist any more." with the way back. Deleting returns to the list; adding opens the new provider.
- Switching a provider on or off changes its own row at once, sends one `PUT`, and reads nothing again. A refusal puts the switch back and is
  said in the page header. The templates are read once; the providers are read again only after an action that changes them.
- **Model settings**: the card "Text" (default chat model, fallback, fast, vision, decision model, temperature) and the card "Pictures, video
  and music". A line with a link says that the live voice model is set in Voice.

## 30. The pages of local models (v0.0.3)

Under the parent **Models**, after Media and recipes. Each page reads only what it shows, every card draws as soon as its own
read answers (a slow probe of the machine does not hold back the others), "Loading..." and a failed read with "Try again" per card.
The hooks are in `settings/local-models/` (`useMachine`, `useLibrary`, `useDownloads`, `useHub`). A page reads again on the events
that change what it shows; the one timer (the router's status while a model loads) runs only while the Library is shown.
No route and no request body changes.

- **Local models** (`local-models`): "This machine" (graphics cards, memory, Offload to RAM; the switch also counts on Download
  models), "Library" (the installed model files: Load or Unload, Measure speed, the speed, and in one "..." menu Register with
  Ollama or Unregister, Forget, Delete), "Models folder" with the Move. With nothing installed here or in Ollama: "No models yet"
  and a button to Download models. A model of the library has no "Usage": the daemon does not say its provider and model id.
- **llama.cpp** (`llama-cpp`): a status card (state, version, router, one line when options are missing or it is not installed),
  the owner's own server, "Set up llama.cpp".
- **Strata** (`strata`): a status card (state, version, address, what to do next) and "Use this server" (`local-models.md` section 13H).
- **Ollama** (`ollama`): a status card (state, address; when it does not answer, how to start it; "Check again"), its installed
  models (the actions in a "..." menu: Use for vision, Use as fallback, Use as Brain, Add to Models, Usage, Remove; a model that is
  not on the shipped list offers only Usage, when Settings -> Models has it), "Move Ollama's models to llama.cpp".
- **Download models** (`model-downloads`): "Downloading" (only when something is; pause, resume and cancel where the API has
  them; the shards of one llama.cpp entry are one row), "Recommended" (one list for both runtimes, what is installed or can be installed here first, and with a job picked the recommended one of that job first; filters: job, runtime, "Only what
  fits" which is off at first), "Find models", "Download from Hugging Face", "My list". A row is one line: name (the id and the
  note in its tooltip), badges, job, fit in words (why in its tooltip), size, runtime, one action; a failure is said under the row.
  "Too big" never offers a download. A model Ollama does not have says "Not from here" and the card says why
  (`models-folder.md` section 12).
- **Text from images** (`ocr`): the card of `ocr.md` section 10.4.

## 31. The sub-pages of the agent's settings (v0.0.3)

Tools and permissions, Coding agents and Workflows are parents (section 3). A card moves whole: the same controls, texts, warnings, confirmations,
defaults, ranges, routes and saved bodies; no settings key changes. The first page of each keeps the old id.

| Parent | Page | Cards, from the top |
|---|---|---|
| Tools and permissions | Permissions (`tools`) | Permission mode, Allowed commands, Always-allow rules |
| | Tool groups (`tool-groups`) | Tool groups for chat, Tool groups for MCP |
| | All tools (`tool-list`) | one card per group: the contracts and overrides |
| | Limits (`turn-limits`) | Limits of a turn |
| Coding agents | Coding agents (`coders`) | Tools, Profiles |
| | Limits and worktrees (`coder-limits`) | Limits, Worktrees and notices, History |
| | Ticket plans (`ticket-plans`) | Ticket plans, Self queue |
| | Review and research (`coder-review`) | Machine research, Session review |
| Workflows | Workflows (`workflows`) | the definitions with their Schedule, Triggers |
| | Sandbox (`workflow-sandbox`) | Sandbox for checks and workers |
| | Publishing (`workflow-publish`) | Push, Pull requests, Approved check commands |
| | Scorecard (`workflow-scorecard`) | Scorecard, Backtest |

**What is loosened stays in sight.** The first page of each parent keeps one line with a `LinkRow` for what moved away from it and widens what
runs: how many tools are set to `allow` (All tools), the tool groups (Tool groups); an edit run without its own worktree; Plan at once on or
off and the self queue on or off; machine research on or off and the session review allowed or off; checks and workers' commands that run
without a sandbox, workers with the network, sandboxed projects where a check may use the network or folders are granted, push on, pull
requests watched. A line reads what it needs itself and no page waits for it; the sandbox line says that it is being read, or that it could
not be read with the reason, and never shows its neutral text then. Tool groups says where its approvals are made (Permissions) and the
permission mode in use. The "Default profile" list of Limits and worktrees marks a profile that skips the tool's checks.

**Reads.** A page reads what it shows with `useLoad`: `GET /api/tools` (All tools, Tool groups), `GET /api/coders` (Coding agents, the profile
list of the Limits card), the sandbox and the approvals (Sandbox, Publishing). A failure shows the daemon's words with "Try again".

## 32. Settings -> Security checks (`security-checks.md`, stage S1)

Page `security-checks` (`settings/sections/SecurityChecks.tsx`, parts in `web/src/settings/seccheck/`; `ui.rs` `SECTIONS` holds it). It follows section 27.
It reads `GET /api/seccheck` and `GET /api/seccheck/findings` with `useLoad`, saves the two switches through `PUT /api/settings` and everything else through
its own routes. A refusal stands, word for word, on the card it belongs to. A change and a confirm name the revision the page shows; when it is no longer the daemon's, the card says so and the page reads the lists again
(`security-checks.md` section 4).

| Card | What is there |
|---|---|
| Changed outside | only when `changedOutside`: "The settings file was changed outside KAgent. Look at the list, then confirm." with a Confirm button |
| Security checks | the switch `enabled`; "Cloud models may read findings" (`cloudReports`, off; turning it on asks `Confirm danger`, naming that paths and findings go to the provider) |
| Targets | per target: label, kind, value, proof state (`unproven`, `proven` with when and how, `lapsed`, and why a last look failed); for a site the two places the line `kagent-check=<token>` can stand, with Copy and Verify (the DNS one only if built); for a server, while it is not proven, the file `~/.kagent-check` and its line with Copy, and Verify; one button per check of its kind (Run, or Stop while it runs); the last run with each check's outcome and reason; Remove (`Confirm danger`: its findings and evidence go too) |
| Deep audit (in a repository of the list) | what it does and its limits; the switch "This repository's code may be sent to a cloud model" (`cloudCode`, off; turning it on asks `Confirm danger`, which names the model the settings give now); the model that would read it, or why there is none; Start, or Stop with the area and the requests used; how the last one ended, "Ended early" for a partial one |
| Add target | kind, value (`Field`), label, one Add button; a refusal under the field |
| Findings | per finding: severity, state, title, where (as plain text), caveat, fix, the evidence, and of a deep audit the claim after "Written by a model, not checked:"; Accept (reason and end date, at most 180 days), Open again; Retest, the list of retests newest first; a project select with Make a ticket; Download as Markdown, JSON, CSV or zip (`security-checks.md` section 20) |
| Report download | per target in the list: Download the report as Markdown, JSON, CSV or zip |
| Hardening guide | a button opens it in place of the other cards: each point with why, the check that covers it or "by hand", how to check by hand, and per target the last result |
| Self test | a button (only while the checks are on) that runs the self test on built examples and lists its lines; a refusal stands under it |
| Not checked | always shown, also with no findings: what `notChecked` lists (the daemon's own plain sentences, naming a target by its label), then "No findings is not proof of safety." |

Severity and outcome are words, not colour alone. A skipped or failed check is never shown with the look of a passed one. Every string from a target is
shown as plain text.
