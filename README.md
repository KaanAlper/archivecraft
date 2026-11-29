# ArchiveCraft

An open-source archive manager written in Rust, part of the Craft app suite (egui with the
craft-libs UI, menu, dialog, settings and translation crates). Licensed **MIT OR Apache-2.0**.

- Create and unpack **ZIP, JAR, 7z, tar, tar.gz, tar.xz, tar.zst**; split into parts (`name.zip.001`…).
- **ISO** image inspection and unpacking, plus **RAR** unpacking (enabled by default via the `rar`
  cargo feature, backed by the Apache-2.0 `rars` crate's reading API; ArchiveCraft never writes RAR).
- **AES-256** passwords for ZIP and 7z (7z can also hide file names); optional weak legacy ZIP
  locking for very old tools.
- Check (test) archives, look inside files without unpacking (single or multi-window viewer,
  auto-encoding, optional full-archive unpack for HTML/linked files), remove items, edit the ZIP
  note, convert between formats, search names and contents (also inside archives), speed test.
- **Recovery data** in the open PAR2 format, and Repair that uses it (or saves every readable
  item when there is none).
- Safe unpacking: absolute paths and `..` that would leave the destination are refused, links
  are never created or followed, prohibited file types can be excluded, and temporary files can
  be securely zero-wiped on exit (`Never`, `Always`, or `Encrypted only`).
- Drag-and-drop from both archives and disk folders, plus box (marquee) selection in empty list space.
- File-manager right-click actions on Linux (Nautilus, Dolphin, Nemo, Thunar, app menu and desktop
  shortcut), with customizable context-menu items, cascaded submenus and menu icons under
  **Preferences ▸ Integration**.
- Optional error logging to file with configurable size limits, and low-priority background jobs
  under **Preferences ▸ System**.

## Install (Linux one-liner)

```sh
curl -fsSL https://raw.githubusercontent.com/KaanAlper/archivecraft/main/scripts/install.sh | sh
```

This downloads the latest Linux release, verifies its `SHA256SUMS.txt` checksum, installs
`archivecraft` and `archivecraft-cli` into `~/.local/bin`, and automatically installs the
`.desktop` app menu entry, icon, and right-click context menus for detected file managers.

To uninstall:

```sh
curl -fsSL https://raw.githubusercontent.com/KaanAlper/archivecraft/main/scripts/install.sh | sh -s -- --uninstall
```

## Install on Windows

From the [latest release](https://github.com/KaanAlper/archivecraft/releases/latest):

- `archivecraft-<version>-windows-x64.msi`: the installer. It needs no administrator rights,
  installs into `%LOCALAPPDATA%\Programs\ArtCraft\ArchiveCraft`, adds a Start menu entry and
  "Open with ArchiveCraft" for archives, and replaces an older version when you update. Remove it
  under Settings ▸ Apps.
- `archivecraft-<version>-windows-x64-portable.zip`: the same programs to unzip and run anywhere.

The installer adds an **ArchiveCraft** submenu to Explorer's right-click menu: pack into an
archive or a ZIP right away on files and folders, and extract, extract here, extract into its own
folder or test on archives. On Windows 11 it is under **Show more options**. To pack several
selected items into one archive, use **Send to ▸ ArchiveCraft (pack into an archive)**.

The files are not code-signed yet, so Windows SmartScreen may warn the first time; choose
"More info" ▸ "Run anyway". Check a download against `SHA256SUMS.txt` with
`Get-FileHash <file> -Algorithm SHA256`.

## Updates

**Help ▸ Check for updates…** looks for a newer release. When there is one it offers to download
it in the background (with a progress bar), checks it against the release's `SHA256SUMS.txt`,
installs it and starts ArchiveCraft again. This works for the Windows installer and portable zip,
the AppImage and the tar.gz install from `scripts/install.sh`; a `.deb` installed system-wide is
updated by the package manager, so ArchiveCraft opens the release page instead. From a terminal:
`archivecraft-cli update` (or `update --check`).

## Build

```sh
cargo run                      # the window
cargo run --no-default-features # without RAR support
cargo run -p archivecraft-cli -- --help
cargo test --workspace
```

## Layout

| Path | What |
|---|---|
| `apps/archivecraft` | the window's binary (window setup only) |
| `apps/archivecraft-cli` | the command-line tool |
| `crates/model` | shared types: items, options, formats, progress, questions, problems |
| `crates/formats` | one module per format, split parts, format detection |
| `crates/par2` | PAR2 recovery data: create, verify, repair |
| `crates/engine` | operations and job control |
| `crates/ui-egui` | everything on screen |

## Command line

```sh
archivecraft-cli create backup.7z ~/Documents -p secret --encrypt-names --recovery 5
archivecraft-cli list backup.7z -p secret
archivecraft-cli test backup.7z -p secret
archivecraft-cli extract backup.7z -d out --overwrite rename -p secret
archivecraft-cli convert old.zip new.tar.zst
archivecraft-cli repair damaged.zip
```

## Right-click menu in the file manager (Linux)

Right-clicking files or folders shows an **ArchiveCraft** submenu:

- Pack into an archive… (opens the Add window)
- Pack into a ZIP right away (`<name>.zip`, default settings)
- Open with ArchiveCraft / Extract files… / Extract Here / Unpack into its own folder (archives only)
- Optional Test archive and Convert archive… actions (configurable under **Preferences ▸ Integration ▸ Context menu items…**)

Supported: **Dolphin** (KDE service menu), **Files/Nautilus** (a real submenu through
nautilus-python; plain Scripts otherwise), **Nemo** actions, **Thunar** custom actions, and the
app's desktop entry / desktop shortcut. ArchiveCraft asks once on its first start; it can also be
added, customized or removed under **Settings ▸ Add ArchiveCraft to my file manager's right-click
menu**, under **Preferences ▸ Integration**, or from a terminal:

```sh
archivecraft-cli integrate            # add it for the file managers found on this computer
archivecraft-cli integrate --status
archivecraft-cli integrate --remove
```

Everything goes into your own folders (`~/.local/share`, `~/.config`), with ArchiveCraft's own
icon. Restart the file manager once if the submenu does not show yet. Windows and macOS menus are
planned and use the same `integration` module.

## Window switches

`archivecraft [paths…]` opens folders or archives. `--add`, `--add-zip`, `--extract`,
`--extract-here`, `--extract-folder`, `--test` and `--convert` are what the right-click actions
call. `--screenshot out.png` draws about 120 frames, saves the window and exits;
`--self-test out.json` drives the window with scripted mouse input and writes what passed.

## Clean room

ArchiveCraft's layout follows a well-known archiver's main window and dialogs, studied only from
screenshots. No code, icons, artwork, colours, fonts or wording were taken from it or any other
archiver; every label is our own and every icon is drawn in code (`crates/ui-egui/src/icons.rs`).
