# PicoRem RP2040 firmware — r0.22.6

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

- `build/picorem.uf2` — USB BOOTSEL installation image.
- `build/picorem.bin` — raw firmware image.
- `build/picorem.pru` — versioned wireless-update package built automatically by `tools/make_update.py`.

## Install

Download the matching prebuilt UF2 or PRU from [GitHub Releases](https://github.com/darkone83/picorem/releases), or build the images yourself. No SDK is needed to install a prebuilt image. Back up your profiles in Studio before updating.

For the initial installation, hold BOOTSEL while connecting USB, then copy the UF2 image onto the RP2040 mass-storage volume. The remote restarts automatically. Use the provided 16 MiB flash configuration; do not substitute a standard 2 MiB board without adapting the hardware and flash layout.

For subsequent updates, use the RP2040 UF2 installation path or [Studio's wireless update workflow](../docs/getting-started.md). Use the generated PRU for wireless updates.

## Device control

IR transmission and IR blaster operation use the dual emitters. The current PCB is transmit-only; Studio can import and manage external IR command data. The revised firmware does not require an IR receiver circuit.

With [ESP32-S3 Modem v1.7](../ESP32-S3/README.md), profiles can route commands to Wi-Fi/UDP, supported BLE GATT endpoints, BLE HID hosts and MQTT brokers alongside IR. The RP2040 owns the user interface, physical key and gesture dispatch, activity sequences, profile storage and power schedule. The modem owns network/radio sessions, BLE pairing and MQTT TCP/TLS publishing.

Configure MQTT broker slots through **Settings → Connections → MQTT** on the remote or [Studio](../Studio/README.md) over USB. MQTT commands name a configured slot, topic, QoS and payload. MQTT is a one-shot action; no hold-repeat is generated.

## Display and navigation

In **Settings → Display & theme → Rotation**, switch between Normal and 180° portrait orientation. Touch coordinates follow the display, and the preference is saved across restarts and sleep cycles. Existing layouts and physical key mappings do not need to be changed.

The handheld UI uses rounded controls, active-only Wi-Fi/BLE/USB icons and targeted screen updates. Returning to a profile restores its last page during the current boot; resuming an active activity does not replay its start sequence. The LCD compatibility mode remains available if the faster SPI bus causes display artifacts.

## References

- [Pico SDK](https://github.com/raspberrypi/pico-sdk/tree/2.3.1)
- [Hardware requirements](../docs/hardware.md)
- [PCB and fabrication](../PCB/README.md)
- [ESP32-S3 modem](../ESP32-S3/README.md)
- [Studio](../Studio/README.md)
- [Getting started](../docs/getting-started.md)
- [Architecture and protocol references](../docs/architecture.md)
- [Third-party notices](../third-party-licenses/README.md)

## Runtime architecture

- RP2040 hardware PIO generates ordinary IR carrier waveforms; DMA feeds
  the state machine so the application can continue processing input.
- Native LCD SPI uses paired DMA channels, bounded rectangle transfers and
  two tile buffers rather than a full framebuffer. A compatibility SPI
  path is retained.
- Touch reports use the I2C hardware FIFOs and prioritized touch IRQs;
  physical buttons, touch dispatch, LCD drawing and IR command scheduling
  share the cooperative application loop on Core 0.
- Core 1 handles network transport; UART receive uses interrupts.
  Clock scaling and scheduling follow actual workload, with guards around
  IR, I2C, USB, flash writes and wireless update operations.
- Battery sampling runs cooperatively during normal operation. The
  existing IR timing, repeat, activity, profile and USB/Wi-Fi protocol
  formats remain compatible.

## Power management

The remote uses four local-input-based power states:

| State | Factory timer | Behavior |
| --- | --- | --- |
| Active | On input | Normal display brightness and responsive controls |
| Dim | 10 seconds | Reduced backlight brightness |
| Light sleep | 30 seconds | Display/backlight off; wake by touch or physical key |
| Deep sleep | 60 seconds | RP2040 enters dormant mode when safe; wake by physical key only |

Timers are measured from the last local input. Existing saved values are
preserved when updating. Change them in **Settings > Power & battery** on
PicoRem or under **My PicoRem** in Studio. Zero disables an individual
threshold.

Deep sleep is available on battery power after pending operations have
finished and the network has had time to become quiet. The RP2040 suspends
its LCD, touch, ADC, SPI and UART activity, parks Core 1 and stops its main
clock sources. The touch controller is held in reset. On waking from dormant mode, the firmware restores its GPIO receivers and I²C state, clears stale contacts, verifies touch information, report and acknowledgement at safe speed, and uses bounded recovery retries if needed. If recovery after a physical-key wake fails, a guarded one-time reboot can restore operation without replaying activity commands. USB and firmware
update activity prevent dormant entry. Press a physical button to wake
before using USB or Wi-Fi configuration. The modem controls its own radio
and power states using the existing UART protocol.

The LCD, flash and modem supply rails and battery divider remain connected
on the current PCB. Current consumption depends on the installed hardware,
radio use, brightness, battery and activity; no fixed runtime is specified.
