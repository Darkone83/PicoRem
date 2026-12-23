# PicoRem

PicoRem is an open-source, offline-first universal remote designed around the Raspberry Pi RP2040 and an optional ESP32-S3 wireless modem. Configure your equipment, activities, physical keys and touchscreen layouts in PicoRem Studio, then use the handheld remote without requiring a cloud service or a running computer.

<p align="center">
  <img src="PCB/PCB_front.png" alt="PicoRem PCB front" width="180">
  <img src="PCB/PCB_rear.png" alt="PicoRem PCB rear" width="180">
</p>

## Features

- Infrared command transmission, multiple device profiles and multi-device activities.
- Customizable 240 × 320 touchscreen layouts on a strict 8 px grid, with firmware-managed navigation, built-in and custom icons, wallpapers, and directional swipe gestures.
- Native Rust desktop application with dark and light themes, searchable local device catalogs, IR import, command editing, backups and profile recovery.
- USB configuration and, with the ESP32-S3 modem, local Wi-Fi configuration, LAN discovery and wireless RP2040 firmware updates.
- Configurable display brightness, sleep and idle behavior.

## Repository layout

| Folder | Contents |
| --- | --- |
| [PCB](PCB/) | Gerbers, schematic, component BOM and board renders |
| [RP2040](RP2040/) | Handheld firmware r0.19.0 — Pico SDK 2.3.1 |
| [ESP32-S3](ESP32-S3/) | Wireless modem firmware v1.3 — ESP-IDF 5.5.5 |
| [Studio](Studio/) | Native Rust Studio r0.5.0 and Windows build script |
| [docs](docs/) | Hardware requirements, architecture, setup and protocol references |
| [third-party-licenses](third-party-licenses/) | Third-party notices and dependency license references |

## Hardware

- Custom 4-layer PicoRem PCB (56 × 162 mm) with RP2040 and 16 MiB external SPI flash (W25Q128).
- Waveshare **2.8inch Capacitive Touch LCD V2** (SKU 27579; V2 sticker or PCB Rev1.1), 240 × 320, ST7789/ST7789T3 display and CST3530 capacitive touch controller.
- Matching 18-pin, 0.50 mm pitch FPC/FFC display ribbon (50 mm recommended starting length; verify the contact orientation at both connectors).
- IR emitter circuit, physical key matrix, battery and charging circuit as specified in the PCB documentation.
- Optional ESP32-S3-Zero module for wireless connectivity (4 MiB flash).

See the [PCB guide](PCB/README.md) for fabrication files, schematic, BOM and off-board hardware, and the [hardware requirements](docs/hardware.md) for display compatibility, ribbon handling and GPIO assignment.

## Getting started

1. Order the PCB using the [Gerber package](PCB/PCB.zip), obtain the components from the [BOM](PCB/BOM.xlsx), and follow the [schematic](PCB/Schematic.pdf) and hardware guide.
2. [Build and install the RP2040 firmware](RP2040/README.md).
3. If the wireless module is fitted, [build and flash the ESP32-S3 modem](ESP32-S3/README.md).
4. [Build and launch PicoRem Studio](Studio/README.md).
5. Connect over USB, inspect the remote, choose or import device commands, create a layout and use **Review & Sync** to transfer it.
6. Configure Wi-Fi in Studio if the modem is fitted.

For more details see the [setup guide](docs/getting-started.md) and [architecture overview](docs/architecture.md).

## Roadmap

- On-device IR learning and streamlined learned-command management.
- Expanded Bluetooth device control, pairing and command mapping.

## License

PicoRem-authored source and documentation are released under the [GNU General Public License version 3.0](LICENSE) (GPL-3.0-only). Third-party material retains its respective original license; see [third-party licenses](third-party-licenses/README.md). Imported infrared databases and device codes retain their source terms and are not relicensed by PicoRem.

PicoRem by Darkone83.
