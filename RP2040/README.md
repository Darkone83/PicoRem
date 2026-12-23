# PicoRem RP2040 firmware — r0.19.0

The primary controller owns the touchscreen UI, infrared transmission, physical keys, profile storage, power management, USB configuration and the local network application.

## Requirements

- RP2040 with 16 MiB external flash, Pico-compatible board definition.
- Raspberry Pi Pico SDK **2.3.1** (including recursive submodules).
- ARM GNU embedded toolchain (the VS Code project selects 15_2_Rel1), CMake 3.13 or newer, Ninja, and Python 3.
- The [specified V2 touchscreen](../docs/hardware.md).

The Raspberry Pi Pico extension for VS Code can configure the SDK/toolchain. Alternatively use the command line. The generated display asset headers are included; Pillow and DejaVu fonts are only needed if regenerating those assets.

## Build

From this directory, with the SDK and toolchain installed and available:

```powershell
$env:PICO_SDK_PATH = "C:\path\to\pico-sdk"
cmake -S . -B build -G Ninja -DPICO_BOARD=pico -DCMAKE_BUILD_TYPE=Release
cmake --build build
```

On Linux, use `export PICO_SDK_PATH=/path/to/pico-sdk` and the same CMake commands.

The project produces:

- `build/picorem_test.uf2` — USB BOOTSEL installation image.
- `build/picorem_test.bin` — raw firmware image.
- `build/picorem_test.pru` — versioned wireless-update package built automatically by `tools/make_update.py`.

## Install

For the initial installation, hold BOOTSEL while connecting USB, then copy the UF2 image onto the RP2040 mass-storage volume. The remote restarts automatically. Use the provided 16 MiB flash configuration; do not substitute a standard 2 MiB board without adapting the hardware and flash layout.

For subsequent updates, use the RP2040 UF2 installation path or [Studio's wireless update workflow](../docs/getting-started.md). Use the generated PRU for wireless updates.

## References

- [Pico SDK](https://github.com/raspberrypi/pico-sdk/tree/2.3.1)
- [Hardware requirements](../docs/hardware.md)
- [Architecture and protocol references](../docs/architecture.md)
- [Third-party notices](../third-party-licenses/README.md)
