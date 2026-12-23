# PicoRem ESP32-S3 modem — v1.4

The optional ESP32-S3 provides local network transport for the RP2040 using a dedicated UART bridge. It manages Wi-Fi association, saved-network reconnects, socket transport and radio power policy.

## Requirements

- ESP32-S3-Zero module with 4 MiB flash.
- ESP-IDF **5.5.5**, matching the dependency lock and the 5.5.x project manifest.
- An ESP-IDF environment (Espressif's installer or VS Code extension) and a USB connection to the module.

From an activated ESP-IDF terminal in this directory:

```powershell
idf.py set-target esp32s3
idf.py build
idf.py -p COMx flash monitor
```

Replace `COMx` with the ESP32-S3's USB serial port (for example, `COM5`); on Linux use the corresponding `/dev/ttyACM*` device. Exit the monitor with Ctrl+]. If automatic flashing is not available, use the module's BOOT/RESET controls to enter its download mode.

The default configuration uses USB Serial/JTAG for the console and reserves UART0 (TX GPIO43, RX GPIO44) for the RP2040 bridge. The module's RGB LED uses GPIO21. Do not connect a second serial console to the bridge during normal operation.

After installation, configure saved Wi-Fi credentials through PicoRem Studio over the RP2040 USB connection. Credentials are stored on the remote; do not add them to the source repository.

- [ESP-IDF installation instructions](https://docs.espressif.com/projects/esp-idf/en/v5.5.5/esp32s3/get-started/)
- [Hardware requirements](../docs/hardware.md)
- [Getting started](../docs/getting-started.md)

## Radio and power management

The modem manages its own Wi-Fi connection, reconnection, socket transport
and radio power states. Saved-network association and DHCP behavior remain
compatible with the existing RP2040 firmware and Studio protocol.

- Dynamic frequency scaling reduces CPU frequency during idle periods and
  boosts it for UART traffic, radio transitions and socket work.
- Connected idle uses Wi-Fi modem sleep; active network work can request
  greater receive availability without repeatedly changing radio policy.
  Wi-Fi and BLE coexistence use a compatible power-save policy.
- Autonomous radio shutdown and host-presence leases use bounded retries.
  UART wake and recovery remain available when the host resumes activity.
- The ESP32-S3 manages its own sleep behavior independently of the RP2040.
  It does not enter deep sleep because the current board requires UART wake.

## Upgrading an existing build

New builds use `CONFIG_PM_ENABLE=y` from the checked-in `sdkconfig.defaults`.
ESP-IDF does not automatically apply changed defaults to an existing
`sdkconfig`. If reusing an existing build, open an activated ESP-IDF terminal:

```powershell
idf.py menuconfig
```

Enable **Component config > Power Management > Support for power management**
(`CONFIG_PM_ENABLE`), save and run `idf.py build` followed by the normal USB
flash command. Alternatively regenerate `sdkconfig` from the new defaults
after backing up local configuration. Leave USB Serial/JTAG console selected.
Without power management enabled the firmware retains fixed-speed operation.

No additional components, CMake changes or UART protocol upgrades are required.
