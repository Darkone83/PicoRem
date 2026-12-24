# PicoRem PCB

The PicoRem handheld uses a custom four-layer PCB with a nominal outline of **56 × 162 mm**. The board carries the RP2040, 16 MiB flash, dual infrared emitters, keypad, USB-C interface, battery charging circuit and optional ESP32-S3-Zero modem.

<p align="center">
  <img src="PCB_front.png" alt="PicoRem PCB front" width="220">
  <img src="PCB_rear.png" alt="PicoRem PCB rear" width="220">
</p>

## Board revision

The revised board corrects the LCD FPC pin orientation and removes the debug header and experimental IR receive/learning circuit. Dual IR transmission remains supported. The previous BOM, schematic, Gerber and board images are preserved in [Devel/](Devel/) for reference. Use the files in this folder, not the development archive, when ordering the revised board. Always match the BOM, schematic and Gerbers from the same revision.

## Fabrication and components

| File | Description |
| --- | --- |
| [PCB.zip](PCB.zip) | Manufacturing package exported from EasyEDA Pro: four copper layers, solder masks, silkscreens, paste masks, outline and drill files |
| [Schematic.pdf](Schematic.pdf) | Five-sheet circuit schematic |
| [BOM.xlsx](BOM.xlsx) | Component line items with quantities, designators, manufacturer part numbers and LCSC supplier numbers |
| [PCB_front.png](PCB_front.png) | Front PCB render |
| [PCB_rear.png](PCB_rear.png) | Rear PCB render |

The ZIP is the Gerber manufacturing package. Upload it to your preferred PCB fabricator and select a four-layer board. Refer to the fabrication preview before placing an order; board thickness, finish and stack-up should match the intended enclosure and fabrication specification.

Order components using the designators and quantities in the BOM. Follow the schematic for component orientation, including the two through-hole IR emitters, USB-C connector and battery connection. The ESP32-S3-Zero can be fitted for Wi-Fi, Bluetooth LE and MQTT connectivity.

## Additional hardware

The PCB BOM covers the board-mounted parts. Obtain the following separately:

- Waveshare 2.8inch Capacitive Touch LCD **V2**, SKU 27579 (rear V2 sticker or PCB Rev1.1), with an ST7789-family display and CST3530 touch controller.
- 18-pin, **0.50 mm pitch** FPC/FFC ribbon. A 50 mm cable is a practical starting length. The PCB connector is the HDGC 0.5K-HX-18PWB (LCSC C2919497). Verify contact orientation, pitch and pin 1 mapping at both connectors.
- Compatible single-cell 3.7 V nominal rechargeable battery; the PCB uses a TP4056 charger and a 2-pin, 1.0 mm pitch battery connector (ZX-SH1.0-2PWT). Check battery protection, polarity, physical fit and charge compatibility against the schematic before connecting. See the [suggested battery sizes](../README.md#suggested-battery-sizes); larger packs are enclosure-dependent, not guaranteed drop-in replacements.
- Enclosure and mounting hardware appropriate for the board and display.

See [hardware requirements](../docs/hardware.md) for interface details, and the [RP2040](../RP2040/README.md) and [ESP32-S3](../ESP32-S3/README.md) build guides for firmware installation. Configure the assembled remote using [PicoRem Studio](../Studio/README.md).
