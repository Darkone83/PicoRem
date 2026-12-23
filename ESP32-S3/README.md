# PicoRem ESP32-S3 modem — v1.3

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
