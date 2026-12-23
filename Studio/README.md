# PicoRem Studio — r0.5.0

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
2. Use **Devices** or **Device Library** to create or import a device. Configure physical keys and commands.
3. Create activities in **Activities** and arrange pages in **Remote Designer**.
4. Use **Review & Sync** to compare and transfer the selected configurations.
5. Use **Backup & Recovery** to export or recover profiles and save a local workspace backup.
6. Use **Appearance** to select wallpapers, styles and startup preferences.

Studio can index IR sources, search by manufacturer/model/category and import local IR data. Downloaded catalog contents remain subject to their original source terms. No third-party catalogs or private local workspaces are bundled.

For wireless updates select **My PicoRem → Wi-Fi → Wireless firmware update**, prepare the update on the remote, select its PRU file and follow the authorization and confirmation prompts.

See the [setup guide](../docs/getting-started.md), [architecture](../docs/architecture.md) and [third-party notices](../third-party-licenses/README.md).
