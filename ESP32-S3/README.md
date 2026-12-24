# PicoRem ESP32-S3 modem — v1.7

The optional ESP32-S3 provides local network transport for the RP2040 using a dedicated UART bridge. It manages Wi-Fi association, saved-network reconnects, socket transport, BLE pairing and HID/GATT control, MQTT client publishing and radio power policy.

## Flash a prebuilt modem image (Windows — no ESP-IDF required)

Download the ESP32-S3 modem ZIP from the matching [PicoRem release](https://github.com/darkone83/picorem/releases) and extract it into one folder. The release contains three separate BIN files at the top level.

Download Espressif's official [Flash Download Tools](https://www.espressif.com/en/support/download/other-tools?keys=FLASH+) and see its [Flash Download Tool user guide](https://docs.espressif.com/projects/esp-test-tools/en/latest/esp32s3/production_stage/tools/flash_download_tool.html).

1. Connect the **ESP32-S3-Zero module's own USB port** to the PC, not the RP2040 USB port. Close Studio and other serial tools. If needed, hold BOOT, press/release RESET, then release BOOT to enter download mode.
2. Open the Flash Download Tool. Select **ESP32-S3**, **Develop** mode and the **USB** download interface (if shown).
3. Browse to the extracted files, enter the following hexadecimal offsets and check each row.

| File in the extracted ZIP | Flash address | Contents |
| --- | --- | --- |
| `bootloader.bin` | `0x0000` | ESP32-S3 bootloader |
| `partition-table.bin` | `0x8000` | Partition layout |
| `picorem_wireless.bin` | `0x10000` | PicoRem modem application |

4. Use **DIO**, **80 MHz**, **4 MB (32 Mbit)** flash size if the tool exposes those settings. Enable **DoNotChgBin** to preserve the image header from the build. Select the module's COM port and a conservative baud rate such as 115200; 460800 may be used on a reliable link.
5. Click **START** and wait for **FINISH**. Release BOOT if held, reset/power-cycle the modem and reconnect PicoRem normally.
6. Inspect the remote in Studio. Configure Wi-Fi, BLE or MQTT as required.

These offsets and flash settings are from the release build's `flasher_args.json`. All three files must be from the same build. Do not use an ESP32 (non-S3) bootloader or mix partition tables. Do not choose **ERASE** for a normal upgrade: full flash erase removes saved Wi-Fi credentials, BLE bonds and MQTT broker configuration. If USB download mode is not detected, re-enter it and check the cable and COM port.

Optional command-line alternative, using esptool from the extracted directory:

```powershell
python -m esptool --chip esp32s3 -p COM5 -b 460800 write_flash --flash_mode dio --flash_freq 80m --flash_size 4MB 0x0000 bootloader.bin 0x8000 partition-table.bin 0x10000 picorem_wireless.bin
```

Replace COM5 with the module's actual port. The binary package is for the ESP32-S3 modem only; RP2040 UF2 and PRU packages use a different installation procedure.

## Build from source — requirements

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
- [RP2040 firmware](../RP2040/README.md)
- [Studio configuration](../Studio/README.md)
- [Architecture](../docs/architecture.md)
- [Third-party notices](../third-party-licenses/README.md)

## Bluetooth Low Energy

PicoRem can advertise as a BLE HID keyboard/media accessory to compatible hosts and communicate with supported BLE GATT devices. Pair PicoRem using the remote's Bluetooth settings and the target device's pairing interface. Saved bonds support reconnects; forget and re-pair on both sides if pairing keys no longer match. Studio can catalog BLE hosts and assign HID keyboard or consumer-control commands in hybrid profiles. The ESP32-S3 does not support Bluetooth Classic. Compatibility depends on the target device and its accepted HID usages or GATT interface.

## MQTT control

The modem acts as an MQTT 3.1.1 client and supports up to four saved broker slots, TCP or verified TLS, optional login, QoS 0 or 1 and an optional retain flag. It connects on demand and publishes a single action. Configure a reachable broker and explicit publish topics/payloads using PicoRem or Studio. No separate cloud service is required. MQTT does not automatically enumerate appliances or their commands.

For TLS, set trusted UTC and configure the appropriate CA trust; a private CA is held in RAM and must be reapplied after reset. Broker credentials are stored in modem NVS, which is not encrypted; use a dedicated least-privilege broker login and topic ACLs. Plain TCP offers no encryption. Do not include credentials in topics, payloads, shared profiles or catalogs. A QoS 1 acknowledgement confirms receipt by the broker, not appliance execution.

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

Modem v1.7 uses ESP-IDF’s native MQTT component and the checked-in CMake configuration. Make sure the SDK includes the MQTT component; do not copy build outputs or local sdkconfig files into a fresh checkout.
