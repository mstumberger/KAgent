# Spec: the System Interface skin and the brand

Source: the owner's design canvas "System Interface - Brand", board "07 Round three"
(mark 01) and board "03 Colour and type". The plan is `plans/si-theme.md` (main checkout).
This spec holds what the code must do; the canvas is data and is copied here.

The KAgent window has two skins. The **System Interface** skin (`si`) is the default: the
owner's mark, colours and type, in a dark and a light form. The **KAgent** skin (`kagent`)
is the look before v0.0.3 and stays selectable. Light, dark and auto keep working in both.

## 1. The mark

The mark is copied exactly, not redrawn: no path is rounded, reordered, recoloured or
"optimised". A test (`scripts/test-brand.py`) compares the children of every copy in the
repository with the block below.

### 1.1 The source (mark 01 of "07 Round three", the 100 px copy, byte for byte)

```svg
<svg viewBox="0 0 64 64" width="100" height="100" role="img" aria-label="Mark 1"><path d="M7.0 54.0L32 9" fill="none" stroke="#00FF9F" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><path d="M32 9L57 54" fill="none" stroke="#00E0FF" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><path d="M32 54L7 54" fill="none" stroke="#9D4EDD" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><path d="M57 54L43 54" fill="none" stroke="#00E0FF" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><path d="M32 37L32 54" fill="none" stroke="#9D4EDD" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><path d="M7 54L7.5 53.1" fill="none" stroke="#00FF9F" stroke-width="6" stroke-linecap="round" stroke-linejoin="round"/><circle cx="32" cy="34" r="6" fill="#F2F6F4"/></svg>
```

- Only the wrapper may differ: `role="img" aria-label="Mark 1"` on the 100 px copy,
  `aria-hidden="true"` at 24 and 16 px; a standalone file adds
  `xmlns="http://www.w3.org/2000/svg"`; `width` and `height` are set by the place that
  shows it. `viewBox="0 0 64 64"` and every child stay exactly as above.
- The copies: `web/src/brand/mark.ts` (the string the component renders),
  `web/src/brand/SiMark.tsx` (uses it), `web/public/si-mark.svg`, and the SVG master of
  the icons (`scripts/icons/si-mark.svg`).
- Note, not changed here: board 03 says of Violet "never in the mark", and mark 01 has two
  violet strokes. The instruction was to copy mark 01 exactly, so it is copied. If the
  board's rule should win, the mark changes on the canvas first.

## 2. Colours (board 03)

| Name | Value | The board's rule |
|---|---|---|
| Ink | `#0A0E1A` | the ground, most of every surface |
| Signal | `#00FF9F` | capstone and key accents, dark grounds only |
| Mist | `#F2F6F4` | base of the mark, text on dark, paper |
| Pine | `#00824F` | the green for white paper and light grounds |
| Cyan | `#00E0FF` | links, data, second series in charts |
| Violet | `#9D4EDD` | third accent, sparingly |

Used on the board beside them: lines `#2A3550` and `#1E2740`, secondary text `#C9D1DE`,
`#A9B2C3`, `#8A94A6`. Proportion on a dark surface: Ink 70, Mist 20, Signal 7, Cyan 2,
Violet 1.

## 3. Type (board 03)

- Headlines: Nunito ExtraBold 800. Body: Nunito Medium 500. Bold in between: 700.
- Labels, code, specs: JetBrains Mono 400 and 500, labels in capitals with tracking 0.14 em.
- Wordmark: capitals, tracking 0.12 em, SYSTEM at 800, INTERFACE at 500, one colour.
- Both fonts are bundled (`@fontsource-variable/nunito`,
  `@fontsource-variable/jetbrains-mono`): KAgent is a local program and loads no font from
  the network. The KAgent skin keeps Sora; both font sets stay bundled.

## 4. The token blocks

`web/src/styles/skin.css` holds the two blocks. `web/src/skin.ts` stores the choice in
`localStorage` `kagent.skin` (`si` when nothing is stored), applies it as `data-skin` on
the page, and dispatches `kagent-skin` as `kagent-theme` is dispatched. The theme code and
every use of `data-theme` stay.

`:root[data-skin="si"]`:

The light form is the one a new window starts with in this skin (owner, 2026-12-06: "Mist paper, Pine
accent"; the dark form read as too dark): `theme.ts` `defaultPref`. A window that stored a choice keeps
it, and Auto, Dark and Light stay on the Appearance page. The KAgent skin still starts with Auto.

| Token | `si` dark | `si` light |
|---|---|---|
| `--night` (ground) | `#1E2022` dark grey (owner, 2026-12-06; the board's Ink `#0A0E1A` read as blue in the window) | `#F2F6F4` Mist |
| `--glass` (panels) | `#26292C` derived | `#FFFFFF` |
| `--glass-2` (derived) | `#2E3236` derived | `#E8EEEB` derived |
| `--rim` | `#3A3F44` derived | `rgba(10,14,26,0.12)` |
| `--rim-strong` | `#4E545B` derived | `rgba(10,14,26,0.22)` |
| `--ink` (text) | `#F2F6F4` Mist | `#0A0E1A` Ink |
| `--dim` | `#A6ADB5` derived | `#4A5568` derived |
| `--ice` (the agent, focus, primary) | `#00824F` Pine, the same green as the light form, with white text on it (owner, 2026-12-06: the neon Signal `#00FF9F` was too loud on buttons; it stays in the mark) | `#00824F` Pine |
| `--accent-text` (text on the accent) | `#131516` | `#FFFFFF` |
| `--link` (links, data) | `#00E0FF` Cyan | `#007A8C` derived |
| `--accent-3` (rare third accent) | `#9D4EDD` Violet | `#7B2CBF` derived |
| `--signal` (needs you: approvals) | `#FFB547` kept | `#C77A00` kept |
| `--ok` | `#00FF9F` | `#00824F` |
| `--bad` | `#FF6B7D` kept | `#D63451` kept |
| `--font` | Nunito Variable, Nunito, system-ui, sans-serif | same |
| `--font-mono` | JetBrains Mono Variable, JetBrains Mono, ui-monospace, monospace | same |

- "derived" means not on the board: the shade is chosen here so text keeps its contrast.
  The owner may replace them on the canvas (decision 3 of the plan).
- Approvals stay amber in both skins: "needs you" must not look like "all good", and the
  brand's green Signal is the accent. `--ok` and `--ice` share the green; a success mark
  and a primary button are told apart by shape and place, as today.
- Body weight 500, headings 800, strong 700. The small capital labels of JetBrains Mono
  carry tracking 0.14 em; the wordmark carries 0.12 em.
- A contrast test reads the two blocks and fails under 4.5:1 for text on ground and accent
  text on accent (`scripts/test-skin.py`).

## 5. The logo and the skin

- `web/src/brand/SiMark.tsx`: the mark as a component, sizes 16, 24 and free.
- In the `si` skin, the head of the side menu shows the mark with the wordmark
  ("SYSTEM" 800, "INTERFACE" 500, capitals, 0.12 em, one colour) when the menu is wide;
  the mark alone in the rail. Settings -> About shows the mark and the wordmark. On the
  light form the mark stands unchanged on a small Ink tile with rounded corners, never
  recoloured.
- While something runs, Stop all stands on this line (at its end; in the rail in the mark's place) without moving
  anything (`shell.md` section 10.2).
- The tab icon of the page is the mark on an Ink tile (`web/public/favicon.svg`).
- The voice orb is an animation, not a logo: it keeps its shape and takes the skin's
  colours through the tokens (section 5.1).
- **The shell, taken from ZCode** (owner, 2026-12-06; ZCode `ui/src/app-shell/WorkspaceShellLayout.tsx`, the Linux branch of
  `workspaceShellWindowChrome.ts`): the window is a grey frame (`--shell-bg`) that holds the side menu with no line of its
  own; the view is a darker panel with 4 px of frame above, right and below it, corners of 12 px and a 1 px line of 10
  percent white (dark) or near-black (light), also when the window is maximized (`styles/skin.css`).
- **Behind the conversation** (owner, 2026-12-06): one large, faint copy of the mark (`si-mark.svg`, unchanged) in the
  middle of the chat pane, at 9 percent in the dark form and 12 percent in the light one. It stays in place while
  the messages scroll over it and takes no click (`brand/brand.css`, `.chat-main::before`). Only in the `si` skin.

### 5.1 The colours of the voice orb

The orb (`web/src/voice/Orb.tsx`: the Voice tab and the widget) reads its colours from the
tokens on the page, and reads them again when `data-skin` or `data-theme` changes, with no
reload. In the `si` skin the orb that hears the owner is a lighter green, not Cyan (owner,
2026-12-27; this replaces the board's "Cyan for listening").

| State | Token | `si` (dark and light) | KAgent skin |
|---|---|---|---|
| ready, connecting, reconnecting, listening with no sound, thinking | `--ice` | `#00824F` | `--ice` |
| KAgent speaking | `--ice` | `#00824F` | `--ice` |
| hearing the owner | `--orb-you` | `--ok-light`, `#33A677` | `--ok` |
| microphone muted | `--signal` | amber | `--signal` |
| voice error | `--bad` | red | `--bad` |

The widget (`?compact`) writes the owner's voice in the same green, not in Cyan. Real
links stay Cyan (`--link`, `--widget-link`).

| Widget part | Token | `si` | KAgent skin |
|---|---|---|---|
| "Listening" status text, the owner's name on a line | `--widget-you` | `--ok-light` | unchanged |
| the background of the owner's line | `--widget-you-bg` | `--ok-light` at 10 percent | unchanged |
| the owner's line in the overlay | `--widget-you-soft` | `--ok-light` | unchanged |
| the dot while connecting or reconnecting | `--widget-focus` | `--ok-light` | unchanged |

The white highlight and waveform of the glass are light, not a skin colour. The looks
`kitt` (scanner bar) and `hal` (red eye) are red by design in both skins (section 7).

## 6. What does not follow the skin

An icon on a desktop is one file, so these are the same in both skins:

- the desktop app icon (`assets/icons/`): one master, the mark unchanged, centred
  on an Ink (`#0A0E1A`) tile with rounded corners and a margin of 12 percent. Every file
  is made from it by `scripts/make-icons.sh`. The old set is kept in
  `assets/icons/kagent-legacy/`.
- the launcher entry (`scripts/desktop-integrate.sh` points at that PNG);
- the Plasma widget's icon (`plasmoid/org.kde.kagent.voice/`);
- the default tab icon `web/public/favicon.svg`.

The mark itself is one drawing: it is not recoloured for a skin or a theme. On a light
ground it stands on the Ink tile.

## 7. Data colours (not chrome)

A token keeps chrome out of the source. Colours that are data, not chrome, have tokens of
their own in `web/src/styles/base.css` and are listed here:

- warning tones, kept from the KAgent skin: `--warn` `#e0a030`, `--warn-battery`
  `#c9902a`, `--warn-soft` `#b7791f`, `--warn-strong` `#c98a00`, `--amber` `#d29922`;
- the fixed dark palette of the widget (it is dark in both themes today):
  `--widget-night` `#0b0f17`, `--widget-glow` `#16213a`, `--widget-ink` `#e6edf3`,
  `--widget-ink-soft` `#dddddd`, `--widget-dim` `#8b949e`, `--widget-dot` `#6e7681`,
  `--widget-you` `#7ee2a8`, `--widget-you-soft` `#9be9a8`, `--widget-ok` `#3fb950`,
  `--widget-warn` `#f0a868`, `--widget-warn-text` `#f0c36d`, `--widget-bad` `#ff7b72`,
  `--widget-bad-strong` `#f85149`, `--widget-focus` `#58a6ff`, `--widget-agent`
  `#79c0ff`, `--widget-stop` `#da3633`, `--widget-link` `#c9d5ff`;
- the gradients and letters of a button: `--highlight`, `--ice-light`, `--bad-light`,
  `--ok-light`, `--on-signal`, `--on-ice`, `--on-bad`, `--on-ok`;
- `--paper` (white), `--black`, `--card-light` `#f6f8fd`, `--surface-2`, `--surface-3`;
- the orb's own canvas constants (`web/src/voice/Orb.tsx`): `#ffffff`, `#111`, `#999`,
  `#ff2a1a`, and its fallbacks for `--ice` `#7cc4ff`, `--ok` `#4fd1a5`, `--bad` `#ff6b7d`,
  `--signal` `#ffb547` when a token cannot be read;
- the mark's own colours in `web/src/brand/mark.ts` (`#00FF9F`, `#00E0FF`, `#9D4EDD`,
  `#F2F6F4`): the mark is copied byte for byte and is never recoloured;
- `web/src/assets/vite.svg` is an unused starter asset, not part of the interface.

A grep for `#[0-9a-fA-F]{3,8}` in `web/src` finds colours only in these token blocks and
the entries listed in this section.

## 8. Verification

- `scripts/test-skin.py`: the stored choice and the default (`si`), and the contrast of the
  two token blocks.
- `scripts/test-brand.py`: the children of every mark copy against section 1.1.
- Headless Chrome screenshots of every main view in the four combinations (two skins,
  dark and light); the UI suites above stay green.
