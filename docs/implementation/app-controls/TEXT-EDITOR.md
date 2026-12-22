# Plain text editor

Use the [route table](routes.csv) and [choice IDs](choices.csv) for the controls
below. The initial states are design proposals. Keep the text area, tab strip,
menu and optional status bar visible without a writing assistant. Give Settings
a keyboard entry point and an accessible name. Show the scope of each change,
a preview where useful and a way to restore defaults for that group.

## Scope and recovery

- Profile preferences cover appearance, opening behaviour, typing and spelling.
  Changing presentation must leave the file bytes untouched.
- The document owns its encoding, line endings and language override. The
  status fields open the same controls as the menu. Preserve existing values
  on an ordinary save.
- The window owns zoom, search and navigation. Resetting zoom preserves the
  chosen font size.
- Recovery is local and per profile. Explain the effects of closing a window,
  discarding an unsaved tab and deleting a file separately. Exclude private
  text from history, persistent recovery, outside models and other apps.

## Working through the routes

All suffixes below belong to A38. Exercise each path by keyboard and verify
focus after cancellation.

| Routes | Controls and expected result |
|---|---|
| 01 | Follow the system theme. Preview font, style, size and line height. Closing an unchanged file after a font change produces no save prompt. |
| 02 | Open in a tab within the same profile by default. Allow a new window. Distinguish files with identical names in different folders, including in the accessible tab names. |
| 03 | Start empty. Offer local session recovery explicitly. Let the user save or return before losing text. Compare a recovered draft with a changed disk version before saving. |
| 04 | Keep recent files off initially. Removing one entry or clearing the list preserves the files. |
| 05–06 | Wrap long lines visually. Group line numbers, whitespace and status under View. Zoom and wrapping preserve logical line numbers. |
| 07–08 | Offer UTF-8 for new files. On uncertain detection, preview the result and allow reopening with another encoding. Warn before a lossy conversion. Round-trip accents and mixed line endings unchanged. |
| 09–10 | Preview indentation and margins. Put the map, grid and snippets under additional options. A tab width change preserves tab characters. |
| 11–12 | Show a search bar above the text. Expand it for replacement. Show scope and count before replacing all. One undo restores every replacement within a selection. |
| 13 | Separate spelling marks from autocorrection. Allow a file override over its file type. Avoid automatic changes to code and logs. A missing local dictionary is visible and disabling checking for one file leaves the next file unchanged. |
| 14–15, 20–21 | Start in plain text. Reveal formatting on request. Keep literal paste and source view available. Preview formatting or attachment loss and allow cancellation or a separate copy. |
| 16, 22 | Preview paper, margins, headers, footers and fields. Omit name and path unless selected. Right-aligning a page number updates the preview without editing the text. |
| 17, 23 | Keep writing assistance off initially. Process only a chosen selection on the device. Present a suggestion separately. Stopping and rejecting a partial result preserves the original and selection. |
| 18 | Suspend automatic overwrites on external modification. Offer comparison, reload and save as a copy. Retain both versions until an explicit decision. |
| 19, 24 | Make log mode visible and reversible. Offer a separate timestamp command. Opening a read-only file beginning with .LOG writes nothing. |

## Reference settings

The source table, which is not part of this repository, held 25 schema entries from one reference editor. These observed ranges and defaults describe that input
only. A technical setting may lack a visible control. Unspecified defaults
remain unknown.

| Route | Settings and observed values |
|---|---|
| 01 | Theme variant (follow system, light, dark), use system font (on), custom font, color scheme, recolor window (on), line height (0.5–10) |
| 03 | Restore session (on) |
| 05 | Line numbers (off), wrap text (on), show whitespace |
| 09 | Indent style (tabs or spaces), automatic indentation (on), tab width (1–32), indent width (−1–32), detect settings (on) |
| 10 | Show right margin (off), margin column (1–1000), document map (off), grid (off), highlight current line (off), snippets (off), highlight matching brackets (on) |
| 13 | Spelling (on) |
| 18 | Automatic save delay (1–300) |
| 24 | Key bindings (default or modal) |
