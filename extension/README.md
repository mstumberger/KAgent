# KAgent browser extension (Brave and Chrome)

Sends what you select on a page to KAgent on this machine: as a ticket (the default), as the start of a conversation, or as a memory to review.
It talks to `http://127.0.0.1:7878` only. Spec: `docs/specs/extension.md`.

## Build

From the repository root (it uses the Vite and tsc of `web/node_modules`; nothing is installed):

    node extension/build.mjs            # writes extension/dist
    node extension/build.mjs --check    # only the strict type check

## Load it unpacked

Brave: open `brave://extensions`, switch on "Developer mode", press "Load unpacked", choose the folder `extension/dist`.
Chrome: the same at `chrome://extensions`. (Chrome 137 and later cannot be started with `--load-extension`; use the page above.)
The extension id is always `fgpnachakbdlgiicefchelmchkodhplg` (a fixed `key` in the manifest), so pairing survives updates and reloads.
Private windows: off unless you allow the extension there in the browser's own extension settings.

## Pair it

1. In KAgent open Settings, Browser, "Pair an extension" and press "Show a code" (six digits, good for two minutes, once).
2. Open the extension's options (right click the toolbar button, "Options") and type the code, then "Pair".
3. Revoke it any time on the same page in KAgent: the key stops working at once.

## Use it

- Select text, right click, "Send to KAgent" (opens a small panel to edit the title, the text, your note, the project, labels and what to make of it)
  or "Quick ticket" (a ticket at once, in your default project). Links, images and the page have the same two entries.
- "Pick a part of the page for KAgent" (or "Pick a part of the page" in the panel) draws boxes under the mouse: click a block, Up and Down widen or narrow
  it, click more blocks, Enter or "Done" ends it, Escape leaves. The toolbar button and Alt+Shift+K open the panel for the page.
- "Ask now" and "A ticket, and start on it" send the text to KAgent's Brain; with a cloud Brain the panel names the provider and asks you to confirm.
- KAgent not running: up to 50 captures are kept and sent when it answers; the toolbar button shows how many wait.

## What it can reach

Permissions: `contextMenus`, `activeTab`, `scripting`, `storage`, and the host `http://127.0.0.1:7878/*`. No content script is declared for any site: the
script is put into the tab you are using it in, when you use it. The key lives in the extension's storage and is used by its background worker only.

## The private key

`key.pem` (the private half of the manifest's `key`) is not in the repository: it was made with `openssl genrsa 2048` and is kept at
`~/.local/state/kagent-extension/key.pem` (mode 0600; back it up). It is only needed to sign a `.crx` of your own. The Chrome Web Store signs with its own key
and gives the extension another id: remove `key` from the manifest for that build and pair again. Publishing is your step, not part of this repository.

## Tests

    node extension/tests/manifest.test.mjs
    KAGENT_TEST_PORT=18902 KAGENT_TEST_CDP=9434 python3 scripts/test-extension.py     # needs Brave (or a Chromium) with --load-extension
