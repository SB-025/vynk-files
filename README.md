# VynK Files

A file manager for Windows. The aim: find anything, never lose anything.

## Run it

Needs [Rust](https://rustup.rs) and Visual Studio Build Tools with "Desktop development with C++". The tests of the window need Node.js, the installer also [NSIS](https://nsis.sourceforge.io).

```
cargo run -p vynk-files    # run while developing
npm run installer          # make the installer: target/installer/
cargo test -p vynk-core    # the engine
npm run build:test         # then `npm test` drives the real program in a practice home folder
```

## How it is built

| Folder | What it does |
|---|---|
| `crates/vynk-core` | The engine: reading folders, sorting, file operations, everything that talks to Windows |
| `app` | The program: a window of its own, drawn with the graphics card by [GPUI](https://www.gpui.rs) (no browser engine), and the languages |
| `installer` | The setup file |
| `tests` | Tests that press and type in the real program |

Rules that keep it fast and safe:

- The file list stays in the engine. The window asks only for the rows on screen.
- The window names files by id. An id that is no longer on show is refused, so a filtered-out or replaced file is never acted on.
- Move, rename and delete go through Windows' own engine, with its conflict questions and Recycle Bin. Copies are made several files at a time by our own (`fastcopy.rs`), which only ever makes new files: when a name is taken or anything else is out of the ordinary, Windows' engine does it.
- Disk work never runs on the window's thread.
- Folder rules never replace a file or delete one for good, wait until a file has stopped changing, and leave alone what the user puts back.
- Texts are written in English in the code and looked up in `app/languages`; `node tests/languages.mjs` finds what a language lacks. Searches such as "pdfs this month" are understood in English only.
- Undo works from Windows' own report of what happened. It never overwrites and never deletes for good.
- Smart search and file history are off until the user turns them on. What they store stays in `%LOCALAPPDATA%\com.vynk.files\library`.
- An archive is changed by making a new one beside it and reading that through; the old one goes to the Recycle Bin.
- Servers and cloud accounts go through [rclone](https://rclone.org) (MIT), fetched when it is first needed and checked against a fixed checksum. Passwords are encrypted with a key that Windows protects for this user.
- Documents are read in a helper process (the same program with `--helper`), so a broken file can't take the app down.

The window tests of servers, and the engine's, run only when `VYNK_RCLONE` names an rclone.exe. `cargo test -p vynk-core -- --ignored` tests the download of it.

To try things without touching your own files, set `VYNK_HOME` to a folder that holds `Desktop`, `Documents` and so on.

## What it does

Tabs, two panes, previews (Space), picture view, undo (Ctrl+Z), redo (Ctrl+Y), instant search in names on the whole PC, renaming many items at once, colour tags, comparing two folders, a details panel, tabs that come back and can be pinned, pasting copied text or pictures as files, search in the text and
meaning of documents, photos and scans, searches like "pdfs from last month", smart folders, previous versions, recent files in the search box, favourites, zip, 7z, rar and tar files that open like folders (with passwords) and, except for rar, can be changed, disc images as drives, SFTP and FTP servers, Google Drive, OneDrive and Dropbox accounts, phones on a cable, tabs that move into windows of their own, making zip, 7z and tar files, the Recycle Bin (restore, empty), groups by name, date, type and size, a view in columns, dropping files on the sidebar and on tabs, folder rules that sort files, keyboard shortcuts that can be changed, sending files to other PCs on the same network, pausing a copy, 49 languages, converting pictures, sound and films, OneDrive, Dropbox and other cloud folders in the sidebar, opening folders instead of File Explorer (once installed),
what takes up disk space (by folder, by file type and as a map), duplicate files, a black and orange look with animated headings (light too).
The headings use the Outfit font (SIL Open Font License 1.1).

## Next

1. Code signing, so Windows doesn't warn about the installer (needs a certificate)
2. Automatic updates (needs a place to host them)
3. File history while the app is closed
