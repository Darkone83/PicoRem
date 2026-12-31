# PicoRem

PicoRem is an open-source, offline-first universal remote designed around the Raspberry Pi RP2040 and an optional ESP32-S3 wireless modem. Configure your equipment, activities, physical keys and touchscreen layouts in PicoRem Studio, then use the handheld remote without requiring a cloud service or a running computer.

<p align="center">
  <img src="PCB/PCB_front.png" alt="PicoRem PCB front" width="180">
  <img src="PCB/PCB_rear.png" alt="PicoRem PCB rear" width="180">
</p>

## Features

- Infrared command transmission, multiple device profiles and multi-device activities.
- Customizable 240 × 320 touchscreen layouts on a strict 8 px grid, with firmware-managed navigation, built-in and custom icons, wallpapers, and directional swipe gestures.
- Native Rust desktop application with dark and light themes, searchable local device catalogs, IR import, command editing, automatic hybrid physical-key and touchscreen layout suggestions, detailed sync review, backups and profile recovery.
- USB configuration and, with the ESP32-S3 modem, local Wi-Fi configuration, LAN discovery and wireless RP2040 firmware updates.
- Bluetooth Low Energy HID (keyboard and media controls) and compatible BLE GATT commands, plus configurable MQTT publish commands for local automation. Mixed IR, BLE and MQTT profiles and activities use the same designer.
- Configurable display brightness and 180° portrait rotation, light sleep and physical-button wake from deep sleep, with independent wireless modem power management.
- Hardware-assisted IR transmission and targeted, hardware-assisted display transfers for responsive touchscreen operation.

## Repository layout

| Folder | Contents |
| --- | --- |
| [PCB](PCB/) | Revised Gerbers, schematic, component BOM, board renders and archived development PCB |
| [RP2040](RP2040/) | Handheld firmware r0.22.6 — Pico SDK 2.3.1 |
| [ESP32-S3](ESP32-S3/) | Wireless modem firmware v1.7 — ESP-IDF 5.5.5 |
| [Studio](Studio/) | Native Rust Studio r0.8.0 and Windows portable build script |
| [docs](docs/) | Hardware requirements, architecture, setup and protocol references |
| [third-party-licenses](third-party-licenses/) | Third-party notices and dependency license references |

## Hardware

- Custom 4-layer PicoRem PCB (56 × 162 mm) with RP2040 and 16 MiB external SPI flash (W25Q128).
- Waveshare **2.8inch Capacitive Touch LCD V2** (SKU 27579; V2 sticker or PCB Rev1.1), 240 × 320, ST7789/ST7789T3 display and CST3530 capacitive touch controller.
- Matching 18-pin, 0.50 mm pitch FPC/FFC display ribbon (50 mm recommended starting length; verify the contact orientation at both connectors).
- Dual infrared emitters, physical key matrix, battery and charging circuit as specified in the PCB documentation. The revised PCB omits the debug header and experimental IR receiver circuit; original design files are preserved under [PCB/Devel](PCB/Devel/).
- Optional ESP32-S3-Zero module for Wi-Fi, BLE and MQTT (4 MiB flash).

See the [PCB guide](PCB/README.md) for fabrication files, schematic, BOM and off-board hardware, and the [hardware requirements](docs/hardware.md) for display compatibility, ribbon handling and GPIO assignment.

### Suggested battery sizes

PicoRem uses a protected single-cell (1S) LiPo battery, nominally 3.7 V with a 4.2 V full-charge voltage. The current prototype uses a 703450 1200 mAh pack. Larger cells may be suitable for a custom enclosure.

| Cell size | Nominal cell dimensions (T × W × L) | Example capacity | Fit consideration |
| --- | --- | --- | --- |
| 703450 | 7 × 34 × 50 mm | 1200 mAh | Current prototype |
| [803450](https://www.fpbattery.com/wp-content/uploads/2024/04/fpbattery-803450-3.7V-1500mAh-Lithium-Polymer-Battery-Specification.pdf) | 8 × 34 × 50 mm | 1500 mAh | Same nominal footprint; 1 mm thicker |
| [804060](https://www.dnkpower.com/wp-content/uploads/2023/11/DNK804060-3.7V-2000mAh-Lipo-Battery-Specification.pdf) | 8 × 40 × 60 mm | 2000 mAh | Intermediate capacity; requires extra width and length |
| [785060](https://www.mouser.com/datasheet/2/737/785060_2500mAh_specification_sheet-932741.pdf) | 7.8 × 50 × 60 mm | 2500 mAh | Larger enclosure option; check side clearance carefully |

These are suggested sizes, not confirmed drop-in replacements. Dimensions and capacities vary by manufacturer. Protection circuitry, tabs and leads can increase the finished pack dimensions. Allow additional clearance for the enclosure, components, wiring and normal cell expansion; do not compress the pouch or place it against sharp edges or hot components.

Verify the exact battery dimensions, protection circuitry, 2-pin 1.0 mm connector compatibility and polarity before installation. Confirm that the board's configured TP4056 charging current is within the selected battery's specifications. Do not substitute multi-cell packs or high-voltage LiPo cells requiring a different charging voltage.

## Installation and getting started

Matching prebuilt firmware and the Windows x64 Studio installer are distributed through [GitHub Releases](https://github.com/darkone83/picorem/releases). The repository also contains everything needed to build the application and firmwares from source; Studio can still be deployed as a portable application. See each component guide for the relevant install method.

1. Order the PCB using the [Gerber package](PCB/PCB.zip), obtain the components from the [BOM](PCB/BOM.xlsx), and follow the [schematic](PCB/Schematic.pdf) and hardware guide.
2. [Install or build the RP2040 firmware](RP2040/README.md).
3. If the wireless module is fitted, [flash the prebuilt ESP32-S3 binaries or build from source](ESP32-S3/README.md).
4. [Install or build and launch PicoRem Studio](Studio/README.md).
5. Connect over USB, inspect the remote, choose or import device commands, create a layout and use **Review & Sync** to transfer it.
6. If the modem is fitted, configure Wi-Fi, pair compatible BLE devices or provision MQTT broker slots as needed.

For more details see the [setup guide](docs/getting-started.md) and [architecture overview](docs/architecture.md).

## Roadmap

- Future hardware revision with on-device IR learning.
- Expanded BLE device compatibility and additional local IP-control integrations.

## License

PicoRem-authored source and documentation are released under the [GNU General Public License version 3.0](LICENSE) (GPL-3.0-only). Third-party material retains its respective original license; see [third-party licenses](third-party-licenses/README.md). Imported infrared databases and device codes retain their source terms and are not relicensed by PicoRem.

PicoRem by Darkone83.
