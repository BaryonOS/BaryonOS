# Text core

Reads and writes plain text files for an editor, without silent changes. Lines
that the person did not change keep their bytes. There is one exception: after a
change in a file with unreadable bytes, those bytes are replaced, and saving
asks first.

- `detect` finds the encoding: UTF-8, UTF-16 in both byte orders, or Western
  (code page 1252). It says when the answer is a guess.
- `Document::open` reads the bytes. The text keeps its own line endings, also
  when they are mixed, and whether the file starts with a byte order mark.
- `Document::edit` changes one part. New line breaks take the most used ending
  of the file. Where CR and LF would come together and read as one break, one of
  them becomes CR LF. `undo` puts the same bytes back. It takes back the
  last change only and refuses another one, also from another document.
- `Document::save` gives the bytes to write. It stops when bytes were unreadable
  or characters do not exist in the encoding. It counts them and names the first
  character. `Losses::Accept` writes replacements instead.

An unchanged file gives the bytes it had, also when some were unreadable.

Not here: files, the version check before writing, find and replace, and layout.
UTF-32 is not read; with a mark it looks like UTF-16 and is reported as a guess.
A U+FEFF typed at the start of a file without a mark is read back as the mark.
No app uses this crate yet.
