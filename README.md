<p align="center"><img src="app/res/icon.png" width="96" alt=""></p>
<h1 align="center">VynK Files</h1>
<p align="center"><b>A file manager for Windows that finds anything and never loses anything.</b></p>
<p align="center">
  <a href="https://github.com/SB-025/vynk-files/releases/latest"><img src="https://img.shields.io/github/v/release/SB-025/vynk-files?label=download&labelColor=1b1b1b&color=ff7a1a" alt="Download the latest version"></a>
  <img src="https://img.shields.io/badge/Windows-64--bit-ff7a1a?labelColor=1b1b1b" alt="For 64-bit Windows">
  <img src="https://img.shields.io/badge/languages-49-ff7a1a?labelColor=1b1b1b" alt="49 languages">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-ff7a1a?labelColor=1b1b1b" alt="MIT licence"></a>
</p>

<p align="center"><img src="docs/pictures/find.gif" width="100%" alt="Typing electricity bill finds a scan called scan_0042.png, and Space shows it"></p>
<p align="center"><sub>The file is called <code>scan_0042.png</code>. VynK Files finds it by what is written on the paper.</sub></p>

## Download

**[Get VynK Files for Windows](https://github.com/SB-025/vynk-files/releases/latest)**: download the setup file and open it. It needs 64-bit Windows and no administrator password.

Windows may warn about an unknown publisher, because the installer isn't signed yet. Choose **More info**, then **Run anyway**.

> [!NOTE]
> This is an early version. Keep a second copy of anything important.

## Find anything

- **By what it is about.** Search for "electricity bill" or "vacation plans" and get the right document, photo or scan, whatever its name is. You turn this on once; it reads your files on your own PC.
- **By name, on the whole PC,** while you type.
- **In plain words:** "pdfs from last month", "photos this month", "files over 500 MB". Save a search as a smart folder and it stays up to date.

## Never lose anything

<img src="docs/pictures/undo.gif" width="100%" alt="Five pictures are deleted and brought back with Undo">

- **Undo and redo** for deleting, moving, renaming, copying and changing archives.
- **Copies that are checked.** Each one is read back from the disk and compared with the original before it gets its name. After a crash, a power cut or a pulled-out drive, VynK Files offers to go on with the copy. (Where a name is already taken, Windows does the copying and asks its questions; those copies, and moves, aren't checked.)
- **Earlier versions** of your documents, kept while VynK Files is open (you turn this on).
- **Folder rules** that show what would happen first, and never replace a file or delete one for good.

## Look without opening

<img src="docs/pictures/preview.gif" width="100%" alt="Space opens a picture and the arrow keys go through the folder">

Press <kbd>Space</kbd> for pictures, films, music, PDFs and text. The arrow keys go on to the next file.

## See what fills your disk

<img src="docs/pictures/space.gif" width="100%" alt="Disk space by folder, by file type and as a map">

By folder, by file type, or as a map you can click through. Duplicate files are found too, and one of each always stays.

## More pictures

<table>
  <tr>
    <td width="50%"><img src="docs/pictures/home.png" alt="The start page"><br><sub>Home</sub></td>
    <td width="50%"><img src="docs/pictures/light.png" alt="Pictures in the light look"><br><sub>Light and orange</sub></td>
  </tr>
  <tr>
    <td><img src="docs/pictures/compare.png" alt="Two folders compared"><br><sub>Two panes, comparing two folders</sub></td>
    <td><img src="docs/pictures/columns.png" alt="Folders in columns"><br><sub>Columns</sub></td>
  </tr>
  <tr>
    <td><img src="docs/pictures/rules.png" alt="Folder rules show what would happen"><br><sub>Folder rules, before anything is moved</sub></td>
    <td><img src="docs/pictures/pictures.png" alt="A folder of pictures"><br><sub>Picture view</sub></td>
  </tr>
</table>

<sub>All files, names and the bill in these pictures are made up.</sub>

## Everything it does

| | |
|---|---|
| **Browse** | Tabs that can be pinned, come back and move into windows of their own; two panes; list, pictures and columns; groups; colour tags; favourites; a details panel |
| **Files** | Fast copying with pause, renaming many at once, comparing folders, pasting text or pictures as files, restoring from the Recycle Bin |
| **Archives** | zip, 7z, rar and tar open like folders, with passwords too. All but rar can be changed. Makes zip, 7z and tar. Disc images open as drives |
| **Convert** | Pictures, sound and films |
| **Connect** | SFTP and FTP servers, Google Drive, OneDrive, Dropbox, phones on a cable, and sending files to another PC on the same network |
| **Yours** | Black or light with orange, 49 languages, keyboard shortcuts you can change, and opening folders instead of File Explorer if you like |

## Good to know

- **Privacy:** there is no account, and what smart search and file history store stays on your PC. The program goes online only for what you ask of it: the 23 MB language model for smart search, a helper for servers and cloud accounts, and the connections you make.
- Signing in to cloud accounts, real phones and sending between two real PCs have had little testing.
- The translations haven't been checked by native speakers. [Corrections](app/languages) are welcome.
- Searches in plain words are understood in English only, and some rare error messages are still in English.

Something wrong? [Tell us](https://github.com/SB-025/vynk-files/issues) what you did and what happened.

## Build it yourself

You need [Rust](https://rustup.rs) and Visual Studio Build Tools with "Desktop development with C++". The tests of the window need Node.js, the installer also [NSIS](https://nsis.sourceforge.io).

```
cargo run -p vynk-files    # run while developing
npm run installer          # make the installer: target/installer/
cargo test -p vynk-core    # the engine
npm run build:test         # then `npm test` drives the real program in a practice home folder
```

| Folder | What it holds |
|---|---|
| `crates/vynk-core` | The engine: reading folders, sorting, file operations, everything that talks to Windows |
| `app` | The program: a window of its own, drawn with the graphics card by [GPUI](https://www.gpui.rs) (no browser engine), and the languages |
| `installer` | The setup file |
| `tests` | Tests that press and type in the real program |

<details>
<summary><b>How it is built, and the rules that keep it safe</b></summary>

Rules that keep it fast and safe:

- The file list stays in the engine. The window asks only for the rows on screen.
- The window names files by id. An id that is no longer on show is refused, so a filtered-out or replaced file is never acted on.
- Move, rename and delete go through Windows' own engine, with its conflict questions and Recycle Bin. Copies are made several files at a time by our own (`fastcopy.rs`), which only ever makes new files: when a name is taken or anything else is out of the ordinary, Windows' engine does it. A file is called `~vynk-….part` until it is complete and compared, and a note on the disk lets a copy go on that was cut short.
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

</details>

## Next

1. Coloured code and archive contents in the preview
2. File history while the app is closed
3. Automatic updates, and a signed installer

## Licence

[MIT](LICENSE). The headings use the Outfit font ([SIL Open Font License 1.1](app/res/OUTFIT-LICENSE)), the icons are from [Lucide](https://lucide.dev) ([ISC](app/res/icons/LICENSE-LUCIDE)).
