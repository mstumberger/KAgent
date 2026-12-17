# What is new: a list made from the history and answered from a file

Status: v0.0.3, part 9 of the factory flow (`factory.md` section 2, plan D.4). KAgent knows what is new in itself, and the owner has a
user guide (`docs/GUIDE.md`, section 6).

## 1. The wish

"What is new in KAgent?", "what can you do now?" and "kaj je novega?" are answered from a list that ships with KAgent, in chat and by
voice. Not from a web search and not from the model's memory, which is older than the build. The list says which version it speaks of, and
what it does not hold is "not in my list".

## 2. The file: `docs/WHATS-NEW.md`

- Made by `scripts/whats-new.py` from two sources between two refs (default `master` and `HEAD`): the commit subjects, and the "Built:"
  lines of `docs/TODO.md` that are new between the refs. It calls no model and no network and reads no clock: the same refs and the
  same corrections give the same bytes.
- Shape: a title, one line saying which version it is for and what "not tried for real yet" means, then one section per area in a fixed
  order (Voice, Chat and conversations, Models and providers, Tickets and the desk, Workflows and coding agents, Window and look,
  Settings and safety, The machine, Network, Time, calendar and markets, Other programs, More). An area starts with a summary of one or
  two sentences (hand-written, section 3), then its lines, newest first.
- One plain sentence per feature, for the owner and not for a programmer: no commit hash, file name, path, branch name, tool name in
  code form or stage code (S40, W2) in it. A subject about the tests, the documents or the repository is not a feature and is left out
  (the prefixes Docs, Spec, Tests, TODO, Milestone and the like). A subject or item whose words would carry such a name is not written
  as it stands: the script lists it and fails under `--strict` until the corrections give it plain words.
- What is not verified: a to-do item whose lines say "Not verified" is written with "(not tried for real yet)" at its end. That is the
  only wording for it; the lines of commits carry no such mark because a commit does not say.

## 3. The corrections: `docs/whats-new-corrections.json`

A small hand-written file. Keys: `version` (the text the list names, required), `summary` (area -> sentence), `skip` (subjects left
out), `words` (subject or item title -> the sentence to write), `area` (subject -> another area), `todo` (item title -> its area), and
`group` (several subjects -> one sentence in an area: `{"area", "subjects", "sentence"}`; the sentence stands where its newest subject
stands). The script fails, with the names that are gone, when the file names a subject, an item title or an area that does not exist
between the refs, or has an unknown key. So a correction cannot outlive the history it corrects.

## 4. Answered from the file

- The skill `whats-new` ships with the daemon in the bundled skills folder (`skills/whats-new/SKILL.md`, found the way the other bundled
  skills are: next to the binary, else `/usr/share/kagent/skills`). The script writes it with the same text as `docs/WHATS-NEW.md`
  under a few lines of instruction; a test keeps the two equal.
- Its description is its short index in the skills index of the prompt (`skills.md` section 4): the version, the trigger words in
  English and Slovenian and the list of areas. It stays far under `skills.indexBudgetChars`. `load_skill` with that name gives the
  whole list; a skill is data like any other, and the owner can switch it off in Settings -> Skills.
- The prompt names the skill in one working rule while `load_skill` is offered: these questions are answered from `load_skill
  whats-new`, the answer names the version, and what the list does not hold is "not in my list". It is guidance (a question cannot be
  told apart by code); what is enforced is that the text is the file's and that the web tools are not part of the skill.
- A scripted model that is asked "what is new" in English and in Slovenian, and loads the skill, receives the file's content and calls no
  web tool; the test asserts both.

## 5. Checks

`scripts/test-whats-new.py` (no network, no model): the order (newest first, areas in order), the areas, two runs give the same file, a
correction that names something gone fails, a sentence with a file name is not written, the skill holds the file's text, and every link and
image of `docs/GUIDE.md`, `docs/WHATS-NEW.md` and `README.md` exists. The command to keep the files current is in `AGENTS.md`; the owner
runs it after a merge, nothing runs at a merge by itself.

## 6. The user guide: `docs/GUIDE.md`

By task, short, for someone who does not program: "ask for work by voice", "give a job to Claude Code", "look at the plan and say go",
"see what runs", and so on, each step checked against the page or the code. What is off by default says so and how to turn it on. The
screenshots are the ones of `docs/images`, made by `scripts/take-screenshots.py` against the mock, never the owner's data. It is linked
from `README.md` and from Settings -> About.
