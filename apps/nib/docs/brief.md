# Nib: transcribe a handwritten bullet journal on the Mac

Brief for P-008. Status: approved by Leo on 2026-11-28 after the grilling session and the clickable mockup. All names and project terms in examples are invented; no journal content is committed.

## Problem Statement

I keep a daily bullet journal in messy English cursive (about 500 pages, about two new pages a week). I want a digital copy I can search. Scanning is a chore, and every model I tested misreads my handwriting without saying when it is unsure.

## Solution

A personal macOS app, Nib, with three panes (sidebar, list, editor), styled with GitHub Primer's visual language.

1. Photograph a spread with the iPhone straight into the app (Continuity Camera), or drop in a folder.
2. The app splits it into pages, and two models read each page.
3. Words the readers disagree on, or mark as unclear, are highlighted. I click one, pick a reading or type my own, and press Done.
4. Corrections feed a glossary of my recurring names, projects and acronyms, each with the misreadings it has had. Readers see it next time; known misreadings are caught or fixed after reading; glossary words link to every day that mentions them.
5. Pages become one note per journal day, searchable, with the page photo attached.

Everything stays on the Mac: a SQLite database plus the photos in the app's folder.

## User Stories

1. As the journal owner, I want to take a photo with my iPhone from inside the app, so that pages land in the app at full resolution.
2. As the journal owner, I want to drop a folder of photos onto the app, so that I can import the backlog in one go.
3. As the journal owner, I want spreads split into pages and straightened automatically, with a manual fix, so that each page is read on its own.
4. As the journal owner, I want a long import to keep running and resume after I quit, so that the backlog runs unattended.
5. As the journal owner, I want two readers per page, so that disagreements point at likely mistakes.
6. As the journal owner, I want to choose the readers from Ollama, OpenRouter, Codex and Claude, so that I can trade cost, privacy and quality.
7. As the journal owner, I want my signifiers and line breaks kept, so that task states are not lost.
8. As the journal owner, I want impossible dates flagged, so that "month 17" is caught.
9. As the journal owner, I want to fix a highlighted word with one click, or by typing, so that review is fast.
10. As the journal owner, I want to see the page photo beside the transcript, so that I can check against the ink.
11. As the journal owner, I want a "To review" list with counts, so that I can work through the backlog in sittings.
12. As the journal owner, I want glossary suggestions from my corrections that I approve or dismiss, so that the same misreads happen less often.
13. As the journal owner, I want one note per day, searchable, so that I can find anything I wrote.
14. As the journal owner, I want monthly review and undated pages kept as their own notes, so that nothing is dropped.
15. As the journal owner, I want to export a day or a notebook as PDF, so that I can keep a copy outside the app.
16. As someone who journals differently, I want to edit signifiers and the date format, so that the app follows my notation.
17. As the journal owner, I want the transcript to be plain text I click and type into, with no buttons on each line; a yellow word opens a small box where I click it, holding the word to edit, Accept (↵) and the other reader's version, and it moves straight on to the next yellow word; Accept all settles the rest, so that a clean page takes seconds.
18. As the journal owner, I want a small set of Mac-standard shortcuts, all listed in the app's menus, so that I never need the mouse:
    - ↩ accept, ⌥↩ the other reading, ⇥ / ⇧⇥ next or previous word, ⇧⌘↩ accept all;
    - ⌘1 To review, ⌘2 Days, ⌘3 Glossary;
    - ⌘↩ done and open the next page, ⌘] / ⌘[ next or previous page;
    - ⇧⌘K add a note, ⌥⌘I show or hide the photo, ⌥⌘P show or hide the page strip, ⌘Z undo;
    - esc closes whatever is open: the word box, a comment, or editing a line.
19. As the journal owner, I want to comment on a line (⇧⌘K, or the icon shown only on the line I am in; esc cancels, ⌘↩ saves) or on a day, so that I can add context or follow-ups without changing what I wrote.
20. As the journal owner, I want each day to show how many of its tasks are still open, and Days to filter to days with open tasks, so that I can see what keeps slipping.
21. As the journal owner, I want each glossary word to list every day that mentions it, so that I can follow a person or project through the journal.
22. As the journal owner, I want to choose per glossary word whether a known misreading is highlighted or fixed silently, so that unambiguous fixes cost no attention and ambiguous ones stay visible.
23. As the journal owner, I want every yellow word boxed on the page photo, and clicking a yellow word (or its box) to show a magnified view of that word, so that I can see the ink I'm judging without hunting for it.
24. As the journal owner, I want each page prepared before it is read (cut to the page, light evened, ink darkened), first by fixed tools and then by rounds in which a model looks at the result, so that the readers see the ink as clearly as possible; I can see each round, undo the last one, or use the photo as shot.
25. As the journal owner, I want a page that no adjustment can fix (a finger over it, out of focus) held for a retake instead of read, so that a bad photo does not cost a review.

## Implementation Decisions

- **New ADR first:** Apple-platform apps use SwiftUI and may use local SQLite. They have no Host, so P-006 and P-016 do not apply. They follow Primer through its design tokens, because P-026's "actual Primer" components exist only for React. Marrow is not touched.
- **Placement:** Nx project `nib` at `apps/nib`, tagged `platform:swift`. CI builds and tests on a macOS runner. No CD.
- **App:** macOS SwiftUI, run from my own build. Not sandboxed, because the Codex and Claude readers start their command-line tools.
- **Storage:** SQLite for pages, transcripts, corrections, glossary and profile. Original photos and page crops are files in the app's folder. No server and no sync. Before a schema migration the store backs itself up.
- **Capture:** Continuity Camera plus folder import. Stills only. Readers get metadata-free JPEG page crops of about 2000 px: the prepared copy when there is one.
- **Prepare:** every page cut from a photo is prepared before it is read; Import's steps are Prepare · Read · Place words, and no step names a model.
  - Tools first: the page outline from Vision's document segmentation, straightened. Then, with Import › Prepare › Prepare with AI (on by default), up to 6 rounds in which the main reader's model sees the page as prepared (about 2000 px) and the page crop it is made from, turned the same way, at 1200 px with the current outline drawn on it, and answers one tool (rotate, set_corners, even_light, ink_contrast, sharpen) or ends the rounds: done, or retake. Nothing is binarized. No reader available: the tools only.
  - The prepared copy is a new JPEG (quality 0.95, up to 3000 px) in the library; the crop is never changed. Readers, word boxes, Review and Days use the prepared copy. With no step applied, or after Use As Shot, there is no copy and the page is read as shot. A row's thumbnail and "Prepared in N rounds ›" (or "As shot ›") open a popover: Prepared or As shot, a one-line summary, each round behind Show steps, Undo Last Round and Use As Shot; a page read as shot shows its photo and Prepare Again. On a page already read these drop its reading, fixes and boxes and read it afresh, after a confirmation; reviewed pages are never prepared again.
  - A retake holds the page unread, its reason on the row, until Read Anyway or Retake with iPhone. The first photo of an iPhone delivery within 3 minutes of the click replaces the held page in place (same page, place, notebook and notes) and goes through Prepare; a two-page spread is added as new pages instead and the page stays held. Nothing deletes a held page on its own; any other import, Read Anyway or a prep change drops the pending retake. Whenever an unread page's image changes (a retake or a new prep), anything already read from the old image is dropped with it, so every reader reads the new one.
  - Adjust Split prepares both pages again; Undo Split renders their old steps on the re-cut crop, so the restored boxes still fit. Read Again keeps the prepared copy.
  - Import's Prepare menu: Prepare with AI, Prepare Last Import Again, and Prepare Earlier Pages… (pages never prepared, not reviewed and without fixes or line edits: no review work is dropped in bulk). Nothing is prepared on launch: a page cut just before quitting is read as shot until prepared from this menu. Preparing a page already read drops its readings and word boxes.
- **Readers:** one interface with four adapters (Ollama, OpenRouter with its key in the Keychain, Codex CLI, Claude CLI). Defaults: Claude main, Gemma 4 31B second. Output is plain text in the profile's conventions, parsed by the app.
- **Accounts (Settings › Readers):** the app never stores a subscription password or token itself.
  - **Claude, subscription:** "Sign in…" runs `claude auth login --claudeai`. The browser opens and Claude Code keeps the session. The app reads `claude auth status --json` for status and reads pages with `claude -p`.
  - **Claude, API key:** the key is pasted into the app and kept in the macOS Keychain.
  - **Codex:** uses the existing ChatGPT login (`codex login`, checked with `codex login status`) and reads pages with `codex exec -i`.
  - **OpenRouter:** API key, kept in the Keychain.
  - **Ollama:** found at localhost:11434; the app shows its version and lets you pick an installed model.
  - Each account shows Signed in / Not signed in / Waiting for browser / Running / No key.
  - With Prepare with AI on, the main reader also gets each page it prepares: on import (even with Read on import off), and when you prepare again or adjust a split: up to two images per round (the page as prepared, and its page crop at 1200 px with the outline drawn), up to 6 rounds. A cloud reader means those images go to its provider too; Import's destinations line says so.
  - A reader that loses its sign-in goes "offline" and its pages retry once it is back.
- **Settings tabs:**
  - Readers: accounts, main and second reader with their model, reading toggles, number of example pages.
  - Journal: signifiers (and which count as tasks), date format, page types, current notebook.
  - Storage: library location, size, keep originals, Time Machine warning, export to Markdown or PDF, archive.
- **Doubt:** reader disagreement, `[?]` marks and date rules. Self-reported confidence is not used.
- **Glossary:** an entry is a term, a kind (person, project, acronym, quirk), the misreadings collected from my fixes, a mode ("highlight", the default, or "fix silently"), and an optional note. It is used in four places:
  1. it goes in the reader prompt;
  2. known misreadings are matched after reading;
  3. a near-match (small edit distance) is flagged even when both readers agree;
  4. its mentions become links between days.
  Quirks (for example "11 looks like 77") become rules. A quirk fix on a date applies only when the fixed date is valid. The glossary only helps with recurring words. Ordinary one-off misreads are caught by reader disagreement and by what the readers are sent with each page: both get the 3 most corrected of the last 10 reviewed pages as worked examples; the main reader alone also gets up to 30 recent misreads (read → real, short phrases only), up to 60 names and terms from the last 14 journal days, and how many words it marked `[?]` against how many were fixed on the last 10 pages. Settings › Readers › "Learn from my fixes" (on by default) turns all of that off, examples then being the last pages reviewed; with the glossary off, its terms are not among the names. No fine-tuning.
- **Word boxes:**
  - A local grounding model, Qwen3-VL 8B (`qwen3-vl:8b-instruct`) on Ollama, places them; nothing leaves the Mac.
  - Lines: one call with the page at 1000 px and the main reading's numbered lines; the reply is a box per line number. A reply with the wrong lines, boxes outside the page, or the same left and right edges on more than 8 evenly spaced lines is refused (on dense pages the model fits an even grid that drifts a line every few lines: 6 of 16 real pages). Then each line is located with its own call (the page and transcript are reused, about 1.3 s a line), and a line boxed out of reading order gets no anchor. Every page is boxed this way, even one whose doubts need no box, so any word can be boxed later.
  - Line boxes are only crop anchors and are never shown: about a third sit half a line or more off their line.
  - Words and marks: doubtful ones after reading, and any word clicked in review on demand, one call each, in a crop of the line padded by one line height above and below, asking for the word (or the symbol at the start) of the middle line; the box nearest the crop's middle line wins. A box is either right or not shown: a word or mark the model cannot find, and an insertion, show no box and stay listed and reviewable.
  - Tested on six pages: 17 of 18 doubtful words on target; about 16-22 s per page plus 7-8 s per word, ~10 GB while running, one Ollama request at a time. (Apple Vision and measuring the ink were dropped: Vision reads little cursive, and matching it to the transcript put boxes on the wrong words.)
  - Located once, in the background after a page is read (or read again); the page is reviewable at once and its boxes appear when ready. Stored in SQLite: the line anchors plus a box per found word or mark. Opening a page uses stored boxes. Ollama down keeps what is stored and retries on its own 60 s timer; a model that is not installed waits for the setting to change or the next launch; a page that fails is skipped until the next launch.
  - Settings › Readers › Word boxes picks the model, or Off. Off hides the boxes at once and makes no calls; turning it on shows the stored boxes and locates the missing ones.
  - A signifier example crop is the mark's grounded box with a little paper around it; no mark box, no crop. The zoom view crops the full-resolution original.
- **Corrections:** every doubtful word is stored as one record:
  - each reader's reading, the final word and the word box;
  - how it was settled: accepted the main reading, chose the other reading, typed a new word, Accept All, fixed silently by the glossary, "Can't read" (⌘.: the word becomes `[?]`, a mark the unknown symbol), or a fix to a word nobody flagged (its word box, an inline line edit, or an inserted word);
  - when.
  An edit to a plain line is stored as a before/after diff, and each changed run of words in it is also a correction. Only corrections you actually looked at (accepted, chose, typed, fixed unflagged) feed worked examples. Glossary suggestions come only from typed or fixed words and chosen other readings. Accept All, silent fixes and "Can't read" are recorded but never teach. Corrections can be undone (⌘Z).
- **Mac conventions:**
  - every command is in the menu bar with its shortcut;
  - the toolbar holds the page title and its dates, with back/forward arrows at the leading edge;
  - the photo is an inspector you toggle;
  - the word box is a popover that points at its word: the handwriting cropped from the photo on top (the line's crop while the word is being found, never a guessed box), the reason and the other reading (⌥↩), the word to type, Accept ↩ and Can't read ⌘.;
  - Done opens the next page, the way Mail opens the next message.
  The app keeps Primer's colours and type.
- **Panes (Review and Days):** sidebar, list, main pane, and a trailing pane (the photo in Review, comments in Days), following Apple's split view guidance and W3C's window-splitter pattern:
  - 1-point hairline dividers with a 13-point invisible grab area. Hovering brightens the line and shows a small grip tab at the pointer's height; dragging turns both accent blue.
  - Minimum and maximum widths for each pane. Sidebar 180–320, list 200–380, photo 240–560, comments 220–440.
  - Dragging a pane below half its minimum snaps it shut. Dragging the divider back out reopens it.
  - Double-click a divider to collapse or restore its pane.
  - Dividers take keyboard focus: arrows resize, ⇧ for bigger steps, Enter collapses or restores, Home/End go to minimum/maximum.
  - Every pane can also be toggled from the toolbar and the View menu: ⌃⌘S sidebar, ⌃⌘L list, ⌥⌘I photo or comments, ⌥⌘P page strip.
  - Days adds a page strip along the bottom under the list, day and photo (112–260 points tall, the same divider turned on its side); it gives way first when the window gets short.
  - Opening and closing panes is animated (about 0.2 s); dragging is not.
  - Sizes and collapsed states are remembered per window. The sidebar collapses on its own when the window gets narrow, and is never hidden by default.
  - In SwiftUI: NavigationSplitView for the sidebar and list, with column visibility and widths stored in SceneStorage; .inspector for the trailing pane.
- **Signifiers:**
  - **Model:** a signifier is a symbol, a name, a meaning, and example crops of your handwritten mark. The meaning is one of four:
    - Task, with a state: open, done, moved, scheduled or cancelled. Days count a day's open tasks.
    - Note.
    - Modifier: it stacks before another mark, like a priority *.
    - Sub-item: the line belongs to the line above, like ↳.

    Readers get the symbol, its name and the example crops.
  - **Discovery first:** readers write `¿` for a line-start mark they don't recognise. Repeated unknown marks gather as one "Unknown mark" row in Settings › Journal, with crops and a count. "Name It…" opens the sheet with the crops attached and a guessed symbol and meaning (an indented hook guesses Sub-item). "Update 7 past lines" relabels the lines that already used it. A one-off unknown mark is also shown in review as a yellow `¿`, whose word box offers "New signifier…".
  - **Manual:** + opens the same sheet with no crops. "Choose on Page…" lets you draw a box round an example on any page. Symbols can be typed or picked from a palette (↳ → ○ • * ! ? ✓ < ~). A duplicate symbol is refused.
  - **Edit and delete:** clicking a chip opens the sheet. Deleting turns that mark's lines into notes; nothing is silently dropped.
  - **Evidence:** page 41 uses ↳ for sub-items seven times. Gemma wrote ">", which would have turned them into migrated tasks; OCRia wrote "1)".
- **Comments:** anchored to a line or a day, stored in SQLite, never part of the transcript.
- **Tasks:** counted per day from signifiers (Days shows "N open" and filters to open tasks). There is no separate Tasks view.
- **Style:** Primer's colours, type, buttons, labels and navigation list, built in SwiftUI. Primer has no SwiftUI library, so the app uses Primer's design tokens.
- **Days:** split at date headings across pages. Each day note links the photo of every page it touches.
  - Read one day at a time, or as Freeflow: every day as one document in the list's order, with the same month headers and day headings. The day at the top is the selected day: the list, the title, the photo pane and the strip follow the scroll.
  - Notes: hover or click a passage for + (or ⇧⌘K, Return on a focused passage) to add a note beside it; notes show under their passage and can be edited; ⌘Z undoes.
  - The page strip shows the notebook's reviewed pages in reading order. Click a page to read it; drag a page (or ⌥← ⌥→, or All Pages…) to fix the reading order. The new order is saved in one transaction with the days rebuilt from it, and ⌘Z puts it back.

## Testing Decisions

- One pure core module, tested with fixtures from the sample pages: profile and transcript parsing, the disagreement diff, date rules, glossary suggestions, day assembly.
- Reader adapters are tested against recorded responses and a stub CLI.
- No Swift test prior art in the repo, so this project sets the pattern.

## Testable outcomes

1. A Continuity Camera photo of a spread becomes two pages in "To review".
2. A word the readers disagree on is highlighted, and both readings are offered.
3. A heading read as `03/17/2026` is flagged.
4. A name I correct twice is suggested for the glossary, and once approved it is in the next main-reader prompt.
5. A day spanning two pages becomes one note linked to both photos.
6. With Ollama stopped, its pages show "offline" and retry when it is back.
6b. Clicking a yellow word shows its magnified box from the original photo; a word or mark the model could not find shows no box and is still reviewable.
7. Loading, empty, error and success states exist for every screen (P-009).

## Out of Scope

Paperless or any server, sync, video capture, fine-tuning, an iPhone app, multiple users, App Store distribution.

## Further Notes

- **Evidence (2026-11-28):**
  - OCRia-1 ignored instructions and dropped signifiers.
  - Gemma 4 31B follows the profile but still swaps words.
  - Claude read the full-resolution photo best.
- **Sample pages** stay on Leo's Mac and are never committed.
- **Risk:** with everything on the Mac, the journal copy is only as safe as the Mac's backup.
