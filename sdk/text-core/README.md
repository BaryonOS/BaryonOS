# Text core

Reads and writes plain text files for an editor. A byte that the person did not
change stays the same.

- `detect` finds the encoding: UTF-8, UTF-16 in both byte orders, or Western
  (code page 1252). It says when the answer is a guess.
- `Document::open` reads the bytes. The text keeps its own line endings, also
  when they are mixed, and whether the file starts with a byte order mark.
- `Document::edit` changes one part. New line breaks take the most used ending
  of the file. `undo` puts the same bytes back.
- `Document::save` gives the bytes to write. It stops when bytes were
  unreadable or when a character does not exist in the encoding, and says which
  character. `Losses::Accept` writes a replacement instead.

An unchanged file gives the bytes it had, also when some were unreadable.

Not here: files, the version check before writing, find and replace, and layout.
UTF-32 is not recognised. No app uses this crate yet.
