# PicoRem Studio — r0.6.2

A native Rust desktop application for configuring PicoRem. Studio uses the Graphite & Iris visual identity, with both dark and light desktop themes.

## Windows build

Install:

- [Rust](https://rustup.rs/) (stable 1.90 or newer, x86_64-pc-windows-msvc).
- Visual Studio Build Tools with the Desktop development with C++ workload and a Windows SDK.
- A graphics driver supporting OpenGL.

Open PowerShell in this folder:

```powershell
rustup toolchain install stable-x86_64-pc-windows-msvc
powershell -NoProfile -ExecutionPolicy Bypass -File .\Build.ps1 -Deploy
& .\dist\PicoRem-Studio\PicoRem-Studio.exe
```

The script uses the checked-in Cargo.lock and places intermediate build output in a local, checkout-specific cache under %LOCALAPPDATA%, avoiding sync-folder file locks. It creates a portable deployment in `dist/PicoRem-Studio/`, with the GUI, CLI, assets, examples and license notices. The installed desktop executable does not require Python or a web server.

For a regular Rust build, use `cargo build --locked --release`. On Linux, use Rust stable and install the native X11/Wayland and OpenGL development libraries needed by eframe/rfd for your distribution.

## Configure a remote

1. Open **My PicoRem**, select USB or Wi-Fi, and inspect the remote.
2. Use **Devices** or **Device Library** to create or import a device. Catalog selection previews a hybrid layout automatically; review physical assignments and touchscreen pages before creating the profile.
3. Create activities in **Activities** and arrange pages in **Remote Designer**.
4. Use **Review & Sync** to compare and transfer the selected configurations.
5. Use **Backup & Recovery** to export or recover profiles and save a local workspace backup.
6. Use **Appearance** to select wallpapers, styles and startup preferences.

Studio can index IR sources, search by manufacturer/model/category and import local IR data. Downloaded catalog contents remain subject to their original source terms. No third-party catalogs or private local workspaces are bundled.

For wireless updates select **My PicoRem → Wi-Fi → Wireless firmware update**, prepare the update on the remote, select its PRU file and follow the authorization and confirmation prompts.

See the [setup guide](../docs/getting-started.md), [architecture](../docs/architecture.md) and [third-party notices](../third-party-licenses/README.md).


## Hybrid automatic layout generation

When a catalog model is selected, Studio prepares an editable profile using
the actual 15-button PicoRem keypad. Numeric, power-toggle, volume and
channel mappings are selected only when the matching signal is unambiguous.
Every other selected distinct executable signal is assigned exactly one
touchscreen control, including directional navigation, playback, sound,
inputs, picture, and device-specific commands. Exact route/payload aliases
remain in the command table and share a control; no duplicate hardware
control is added to the screen. The existing protected header and footer
provide page navigation.

The preview lists the actual assigned physical buttons, generated pages,
command coverage and encoded size. Apple TV/Siri Remote models default to a
large swipe/tap touchpad (30 × 20 grid cells); directional buttons remain
selectable for any device. A gesture is bound only if that command exists.
For sparse directional sets, conventional buttons are used.

The default selection includes every supported catalog command when it
fits. If the model exceeds the existing 128-command/36,864-byte constraints,
Studio selects the existing budgeted recommendation and displays the number
of unselected supported commands. The rest remain available in the library;
**All supported** requests the complete set for review. Create is disabled
if the requested complete layout cannot fit. Large profiles use denser
pages while preserving the 8-pixel grid, 40-pixel minimum hit targets,
8-page and 128-widget firmware limits. Compact labels can be abbreviated;
the complete command name remains in the inspector and command manager.

New activities generate a single merged hybrid project. The primary device
owns navigation and keypad routing, a selected audio device supplies
available volume mappings, and remaining audio/display commands are
included on the touchscreen with role captions. Start/end activity
controls are added separately; sequence configuration remains in Activities.
No device is contacted merely by creating or regenerating a layout.

Existing custom, imported and recovered layouts remain unchanged unless
you explicitly choose **Suggest layout…** on a device or activity card,
in the Home profile preview, or in Remote Designer. Review the proposed
physical assignments and touchscreen pages, then select **Use suggested
layout** to replace the pages and open the designer for editing. Choose
**Keep current layout** or close the preview to discard the proposal.
The operation preserves the profile identity, command records, existing physical
assignments, activity sequences and custom icon assets, and supports Undo.
Only unassigned physical keys can be filled automatically; disable that
option for exact preservation of mappings. Manual designer edits remain
available. A layout that cannot cover all selected signals within firmware
limits is rejected rather than silently omitting commands. Sync remains
explicit.

## Review, backup and power management

In **Review & Sync**, inspect the saved remote profile before approving
installation. The comparison includes the exact package size, slot
requirements, physical keys, command records, legacy navigation mappings,
touchscreen pages and widgets, initial page, custom icons and start/stop
activity steps (including delays and retain tags). Expand each page to
see the saved and proposed layout. Legacy profiles are shown as
reconstructed grids; wallpaper is managed separately in Appearance.
An identical package is identified explicitly. Existing compatibility,
validation, installation and byte-for-byte readback checks are retained.

Use **Backup & Recovery → Indexed IR catalog → Export complete indexed
catalog** for a verified SQLite snapshot of all indexed source records,
commands, metadata and observations. **Restore indexed catalog**
replaces only that database after confirmation and retains the previous
database in the workspace. The native workspace backup separately
preserves editable profiles, imported/opened JSON records, learned IR and
staging. Deferred Harmony references are retained in the SQLite file;
keep the original external Harmony ZIP and remount it if its path changes.
Do not redistribute imported IR databases without checking their source terms.

In **My PicoRem**, adjust brightness and power policy using the settings
reported by the connected firmware. On firmware supporting dormant deep
sleep, wake with a physical button before attempting USB or Wi-Fi
configuration. The modem manages its own power states.

Generated pages use only existing firmware icon IDs and familiar media
command ordering. Existing layouts do not change unless their owner
selects Suggest layout and accepts the proposal.
