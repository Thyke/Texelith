# Autosave and crash recovery

Texelith keeps recovery copies of the Material and Mix documents while you
work, so a crash or power cut costs minutes, not the session. Your own
`.texelith` files are never written by autosave; only **Save** writes them.

## When copies are written

A copy of a document is written when it has unsaved changes and has changed
since its last copy:

- every few minutes (default 3; **File › Autosave**: Off, every 1, 3, 5 or
  10 minutes), for the document on screen;
- when you switch between Material and Mix, for the document you leave.

Nothing is written while a document is clean, and an unchanged document is
skipped. Copies are written on a background thread from the same document
**Save As** writes, but they are not projects: see the file format below.

## Where they live

`<app data>/Texelith/recovery/` (on Windows `%APPDATA%\Texelith\recovery`, on
macOS `~/Library/Application Support/Texelith/recovery`, elsewhere
`$XDG_CONFIG_HOME/Texelith/recovery`). The `TEXELITH_RECOVERY_DIR` environment
variable moves it.

Each document has a key: a hash of its saved path, or for a document never
saved, the run and document it belongs to. Its copies are
`<key>-<milliseconds>.texelith-recovery`, and only the newest three are kept.
A sidecar `<key>.recovery.json` names the original file (if any), the title
and whether it is a Material or Mix document. The interval is stored beside
the folder in `autosave-v1.json`.

### Recovery file format

A copy is a JSON wrapper, never a `.texelith` project:

```json
{
  "format": "texelith.recovery",
  "version": 1,
  "base": "C:/Projects/wall.texelith",
  "project": { "format": "texelith.project", "...": "..." }
}
```

`project` is the document as Save would write it, with one difference: its
links (source images, the model and its maps, layer provenance) are relative
to `base`, the original project's location, and where no relative path exists
(another drive, or a document never saved, whose `base` is the copy itself)
they are absolute paths of this machine. That is why copies stay in the
recovery folder, carry their own extension and only open through the recovery
dialog: they are not meant to be shared or moved. On recovery, relative links
are resolved against `base` and absolute ones are used as they are; the next
**Save** writes ordinary relative links next to the file it saves.

## Recovering

On start, Texelith looks at the recovery folder. Copies older than their
saved project (it was saved after them) are removed silently. If any newer
copies remain, **Recover unsaved work?** lists each document with its kind,
how old the copy is and its original file:

- **Recover** opens the newest copy as that document: titled with the
  original name, unsaved (dirty), and **Save** writes to the original file
  when there is one, or asks for a name when there is not. The copy itself is
  never adopted as the document's file.
- **Discard** deletes that document's copies.
- **Later** closes the dialog and keeps the copies; **File › Recover unsaved
  work…** brings it back during the session, and the next start offers them
  again.

## When copies are removed

- A document that becomes clean (saved, or undone back to its saved state)
  loses its copies at the next frame; a document replaced by another loses
  the old document's copies.
- On a normal exit, after the close prompt (each document saved or its changes
  discarded), every copy of the session is removed. If the app ends any other
  way, copies of documents with unsaved changes stay for the next start.
- Discard in the recovery dialog.

Autosave and recovery are off for snapshot, smoke and performance runs, which
never touch the person's recovery folder.
