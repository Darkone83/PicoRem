# Architecture

PicoRem separates the handheld application, optional wireless transport and desktop configuration.

| Layer | Responsibility |
| --- | --- |
| RP2040 | Touchscreen and keypad, IR output, profile and activity engine, flash storage, USB CDC, wireless application routing, appearance and power policies |
| ESP32-S3 | Wi-Fi association and reconnection, TCP socket transport, UART bridge, modem radio and LED control |
| Studio | Native UI, editable local workspaces, searchable device catalog, command imports, PDP4 layout authoring, USB/LAN communication, backups and firmware update staging |

## Remote layout

PDP4 uses a 240 × 320 surface. The firmware owns the top 24 px header and bottom 32 px footer; the editable canvas is 240 × 264 px. The designer snaps to an 8 px grid (30 × 33 cells). Interactive elements have a 40 px minimum touch target. Widgets reference commands and activities stored in the nested base profile; built-in and custom icons and directional gesture pads use the same profile container.

## Communication and storage

Studio communicates with the RP2040 through PRM1 frames over USB CDC or the local network. The optional modem relays TCP traffic over the dedicated UART link rather than owning device settings. The RP2040 owns authorization, profile storage and verification. The native client retains import and recovery of supported older profile data.

Wireless firmware installation uses PRU packages and a local authorization code. The remote stages bounded chunks, checks the package and asks for local installation confirmation.

## Protocol files

- [Shared protocol contract](contract.json)
- [PRM1 profile extension](prm1-profile-extension.json)
- [PRM1 transmit extension](prm1-tx-extension.json)

The protocol contract and extension JSON files describe the original compatible command interface. The current implementation and PDP4 binary schema live in the RP2040 headers and Studio codec; use their matching release versions when extending the protocol.
