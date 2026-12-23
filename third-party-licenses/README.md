# Third-party notices

PicoRem-authored code uses GPL-3.0-only. The following independently sourced material retains its own terms.

| Material | Location / notice |
| --- | --- |
| TV-B-Gone timing data | RP2040/src/ir_blaster_db.h; [attribution and license](TV-B-Gone-DATABASE.txt), CC BY-SA 2.5 |
| DejaVu-derived font masks | RP2040/src/ui_assets.h and Studio/assets/reference/builtin-icons.bin where applicable; [DejaVu notice](DejaVu-LICENSE.txt) |
| Raspberry Pi Pico SDK CMake import helper | RP2040/pico_sdk_import.cmake; [BSD-3-Clause notice](Raspberry-Pi-Pico-SDK-import.txt) |
| Raspberry Pi Pico SDK 2.3.1 | External build dependency; [upstream notices](https://github.com/raspberrypi/pico-sdk/tree/2.3.1) |
| ESP-IDF 5.5.5 | External build dependency; [upstream notices and bundled component licenses](https://github.com/espressif/esp-idf/tree/v5.5.5) |
| Rust Studio dependencies | External Cargo dependencies pinned in Studio/Cargo.lock; see [dependency inventory](Rust-dependencies.md) and [available upstream notices](Rust-dependency-notices.txt) |

### Infrared data

Studio includes source adapters and registry metadata, not downloaded copies of the external catalogs. The source registry is in Studio/assets/reference/ir-sources.json. Each external database or individual contributed signal may have separate terms. Retain attribution and respect those terms when importing or redistributing data. The TV-B-Gone-derived data included in the firmware remains separately attributed under its existing license.

### Builds

SDKs, toolchains and Cargo packages are fetched at build time; their source is not vendored into this repository. Their original copyright and license notices remain applicable. The Rust inventory records the packages pinned by Cargo.lock, with links to the respective package releases.
