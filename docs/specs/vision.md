# Spec: images in chat and "look at my screen" (S46)

Milestone: `docs/milestones/v0.0.2.md` section 0, item 7. Depends on: `tools.md`
section 15 (`screen`), `models.md` (the `visionModel` setting, `supportsImage`),
`voice.md` section 12.

Today a message is text only (`protocol.rs` `Message.content: String`), and the `screen`
tool sends a screenshot to the vision model and returns words. The owner cannot give
KAgent a picture, and in `live` voice the model that talks never sees the screen itself.

## 1. Images in a message

- `Message` gets `images: Vec<ImageRef>` (empty is left out of the file):
  `{id, mime: "image/png|jpeg|webp", width, height, bytes}`. The pixels are a file,
  `<data>/sessions/<sessionId>.images/<id>.<ext>`, not in the session's JSONL.
- Limits: 4 images per message, 8 MB each as uploaded. The daemon re-encodes: longest
  side at most 1568 px, PNG kept for screenshots (few colours), else JPEG 85; metadata
  (EXIF, location) is dropped. Other types are refused with 415.
- API: `POST /api/sessions/:id/images` (multipart, one file) answers the `ImageRef`;
  `POST /api/sessions/:id/messages` takes `images: [id]`; `GET
  /api/sessions/:id/images/:imageId` serves it (bearer token; `Cache-Control: private`).
  Deleting a session deletes its folder.
- Composer (`web/src/components/CommandInput.tsx`): paste (Ctrl+V of an image), drop on
  the conversation, and a paperclip button. Thumbnails (56 px) above the input with a
  remove button each; sending with only images is allowed. A message shows its images
  at up to 320 px, a click opens the full one.

## 2. Who reads them

For a turn whose message has images:

0. Local OCR first, when an engine is installed and `vision.images` is not `picture` (`ocr.md` section 10.6): `textFirst` gives the text read here
   to the Brain as `[image 1, text read locally by <engine>: ...]` (fenced as untrusted data) for an image with 5 or more lines, and still sends
   the pixels when the Brain reads images; `textOnly` gives only the text, the pixels are never sent to the Brain or to `visionModel`, and an
   image with no readable text becomes `[image 1: no text could be read locally; pictures are not uploaded (Settings -> Models -> Text from images)]`.
   The text is stored with the image (`description`, `readBy: "local:<engine>"`) so it is read once. With `picture` (the default) steps 1 to 3
   below are all that runs.
1. The Brain reads them itself when its resolved config has `supportsImage` (the
   adapters send image parts: `openai_chat` `image_url` data URLs, `anthropic` `image`
   blocks, `ollama` `images`).
2. Else the daemon asks `visionModel` once per image ("Describe this image for another
   model: every text in it word for word, the layout, what is selected or wrong.") and
   puts the answer in place of the image: `[image 1, read by <model id>: ...]`. The
   description is stored with the message so it is made once.
3. Else (no vision model): the turn is refused before it starts, with the notice "The
   Brain cannot read images: pick a vision model in Settings -> Models -> Model settings."

- Context: an image costs tokens. Compaction (`compaction.md`) replaces the images of
  summarised messages by their description (made then, if there is none) and keeps the
  files. Only the images of the last 6 messages are sent as pixels; older ones go as
  their description.
- Privacy: an image goes where the conversation goes (the Brain's provider, or the
  vision model's). The composer says so once per session when that provider is not
  local: "Images are sent to <provider>." The daemon remembers it in the session's meta
  (`imagesNoticeShown`, set by `PUT /api/sessions/:id/images-notice` when a message with
  images is sent while the line was shown), so a reload does not show it again.
- `visionModel`: only a model whose resolved config has `supportsImage`. `PUT /api/settings`
  (and the `settings` tool, which goes through the same check) refuses another with 400
  "<ref> cannot read images; switch on "Accepts images" in the model's dialog (Settings ->
  Models), or pick another".
- Subagents, tasks and Telegram: a Telegram photo sent to the bot becomes an image of
  that message (`bots.md` forward path, same limits). Tasks and subagents carry none.

## 3. "Look at my screen" in voice

- `live` and `auto`: the live model gets `screen` in its tool set whatever
  `voice.toolGroups` holds. For a live call the tool does not ask the vision model: it
  captures (active window by default; `target: "monitor"|"desktop"` when asked), and
  sends the image to the live session itself as a `realtimeInput` video frame (JPEG,
  longest side 1024), then answers the call with `{"status": "ok", "output": "the
  screenshot is in your view now"}`. Gemini Live then answers from what it sees.
- A frame leaves the machine, so the call needs approval as `screen` does today
  (rememberable for the session). From voice: asked out loud once per session ("I want
  to look at your active window. Say yes to go ahead, or no."); the yes covers later
  looks in the same voice session.
- A live look is refused while an approval card of the SAME session waits (another
  conversation's card is not on this screen's session), and while the screen is locked.
- The retry sentence of the live instruction says "look again with screen": the live
  `screen` has `target` only, no `window`.
- The test seams `KAGENT_FAKE_SCREENSHOT`, `KAGENT_FAKE_LOCKED` and `KAGENT_FAKE_WINDOW`
  (`kagentd/src/seams.rs`) are honoured in debug builds only; a release build ignores them
  with one warning in the log. The scripts that use them run `target/debug/kagentd`.
- `routed`: unchanged; the Brain calls `screen` and its answer is read aloud.
- The instruction of `live` and `auto` gets: "To see the screen call `screen`; never
  describe the screen without having looked in this turn."
- Never captured: KAgent's own approval cards and the lock screen (a locked session
  answers "the screen is locked"); the capture of the active window leaves other
  windows out.

## 4. Files

```
crates/kagent-core/src/protocol.rs          Message.images, ImageRef
crates/kagent-core/src/session/images.rs    store, re-encode, delete with the session
crates/kagent-core/src/agent/vision.rs      who reads: Brain, vision model, or refuse
crates/kagent-providers/src/adapters/*.rs   image parts per API format
crates/kagentd/src/api/images.rs            the three routes
crates/kagentd/src/screen.rs                the live path: frame to the session
crates/kagentd/src/live/mod.rs              realtimeInput video frame; screen declared
web/src/components/CommandInput.tsx, web/src/components/Attachments.tsx, MessageImages.tsx
```

## 5. Tests

- Core: an image round-trips through the session file and survives a restart; limits
  and the 415; re-encode size and no EXIF; delete with the session; the three readers
  (a Brain with `supportsImage` gets pixels, one without gets the description once, no
  vision model refuses); only the last 6 messages carry pixels.
- Adapters: the request body of each API format with one image (recorded fixtures).
- Live (`scripts/test-live.py`): a `screen` call sends one video frame and an ok
  response; the first asks, the second in the session does not.
- Web, headless: paste, drop, remove, send, the thumbnail and the full view; the
  provider line once.
- With the owner: paste a screenshot of an error and ask what it says; by voice, "look
  at my screen, what is this dialog?".

## 6. As built (2026-11-28)

The decisions are in `IMPLEMENTATION.md` section E, session 2026-11-28 (S46). What differs from the
text above: `ImageRef` also has `description` and `readBy`; the file folder holds an `<id>.json` for
each image; the re-encode keeps PNG up to 8192 distinct colours; the live `screen` has its own spec
(`target` only); a look is refused while an approval card of the same session waits (v0.0.3: it was any
session's), and while the screen is locked.


## 7. Artifacts beside images (v0.0.3; `media.md` section 2)

A file a model made is an Artifact and lives in `<data>/sessions/<id>.artifacts/`, beside `<id>.images/`, with the limits and the re-encoding of
section 1 for a picture (PNG, JPEG or WebP in; 8 MB as received; longest side 1568 px; PNG for few colours, else JPEG 85; no metadata) and a
24 MB cap for audio. It is served by an authenticated route with `Cache-Control: private` and is deleted with the conversation. An artifact is
never an image of a message: a model gets pixels back only when the owner attaches the picture to the next message, and then it is an image of
that message under section 2. `create_image.from` sends a picture of the conversation (an artifact or an image) to the image model's provider,
and so asks first.

## 8. A PDF on a message (v0.0.3)

Images are what a message carries as pictures. A PDF is not one: it is a document artifact whose first pages are read into the message as fenced text (`ocr.md` section 12.8).

## 9. Measurement D4: interface elements through the accessibility tree (v0.0.3; the owner runs it)

A measurement first, no feature (TODO item D4): how many buttons, fields, menu items, links, tabs and list items of the owner's programs does AT-SPI name,
and how many have a box on screen. `scripts/a11y-count.py` (with `a11y_count_test.py` beside it) walks the tree of each program through the Python module
`gi` (typelib `Atspi-2.0`) and prints counts per program and per role: elements, named, with a box (showing, width and height above 0), named and with a
box, errors and whether the walk was cut off (limits: 50,000 nodes, depth 60, 60 seconds per program).

Safety: it only reads. It calls nothing that clicks, types, focuses or changes (no action, no focus, no text, no value); a field's text and value are never
read; a password field is counted by its role and its name is not read; the output holds counts only, no name or text. It does not turn accessibility on in
any program. If `gi` or the typelib is missing it prints "module missing: install python3-gi and gir1.2-atspi-2.0 ..." and exits 2; it installs nothing.

The programs are the owner's list of 2026-12-04, taken as the default: Konsole, Brave, IntelliJ, Signal, Dolphin (matched by a lower case part of the
program's name: `konsole,brave,idea,signal,dolphin`; `--list` shows the names on the bus).

The owner's steps:

1. Open the programs with something in them. Accessibility is off by default in some: Qt programs (Konsole, Dolphin) start with
   `QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1`; Brave: `chrome://accessibility`, turn on native accessibility API support (or start with
   `--force-renderer-accessibility`); Signal (Electron): the same flag; IntelliJ follows the desktop setting. A program with fewer than 30 nodes is reported as
   probably "off".
2. If `gi` is missing, install it yourself (the script names the packages).
3. `python3 -I scripts/a11y-count.py --list` shows which programs are on the bus.
4. `python3 -I scripts/a11y-count.py --apps konsole,brave,idea,signal,dolphin --out plans/facts-a11y.md` writes the table (local, not committed). Other programs:
   change `--apps`.
5. The decision after the numbers (build an element tool or not) is the owner's; OCR and the vision model already cover text.

Tests: `python3 -I scripts/a11y-count.py --self-test` against a fake tree (the fake node refuses any call the walker may not make, and fails if a password field's
name is read); it needs no module and no bus. Not verified: a real run against the live bus (the real `Atspi` calls `get_role`, `get_name`, `get_state_set`,
`get_component_iface().get_extents`, `get_child_at_index` are written from the documentation), whether each of the five programs exposes a usable tree.
