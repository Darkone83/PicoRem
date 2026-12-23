# Hardware requirements

## Display and touch

Use the Waveshare **2.8inch Capacitive Touch LCD V2**, SKU 27579. The rear V2 sticker or PCB Rev1.1 marking identifies the supported revision.

| Parameter | Specification |
| --- | --- |
| Display resolution | 240 × 320, portrait |
| Display controller | ST7789 (ST7789T3 family), SPI |
| Capacitive touch | CST3530, I²C address 0x58 |
| Logic and supply | 3.3 V in PicoRem |
| Display connection | 18-pin, 0.50 mm pitch FPC/FFC interface |
| Ribbon length | 50 mm recommended starting length |

The V1 module uses a different CST328 touch controller. Select the V2 hardware, not just a mechanically similar screen. Refer to the [Waveshare V2 documentation](https://docs.waveshare.net/2.8inch_Capacitive_Touch_LCD/) and the [connector pinout](https://www.waveshare.com/wiki/2.8inch_Capacitive_Touch_LCD).

### Ribbon selection

Use the shortest ribbon that reaches without tension; 50 mm is a practical starting recommendation. The PCB uses an HDGC 0.5K-HX-18PWB 18-pin, 0.50 mm pitch connector (LCSC C2919497). Verify the LCD connector and the contact orientation on both ends before ordering, including whether contacts must face the same or opposite sides. Ensure pin 1 reaches pin 1. Avoid sharp folds, pinching and cable runs next to switching power or the IR emitter. Disconnect power before inserting or removing the ribbon. Longer cables are installation-dependent rather than guaranteed electrically.

## RP2040 display and modem signals

| Function | GPIO |
| --- | --- |
| SPI0 SCK | GP2 |
| SPI0 MOSI | GP3 |
| LCD D/C | GP4 |
| LCD CS | GP5 |
| LCD reset | GP6 |
| LCD backlight PWM | GP7 |
| Touch SDA/SCL | GP16 / GP17 |
| Touch reset/interrupt | GP18 / GP19 |
| UART0 TX/RX to ESP32-S3 | GP0 / GP1 |

The display interface is write-only. The LCD driver requests a 16 MHz SPI clock and includes an 8 MHz compatibility mode. Touch communicates over I²C.

## Main board

The PicoRem main board is a 56 × 162 mm, four-layer PCB. The RP2040 firmware uses a 16 MiB W25Q128 flash device and reserves space for firmware, updates, device profiles and appearance assets.

Use the [schematic](../PCB/Schematic.pdf) and [BOM](../PCB/BOM.xlsx) for the exact component requirements. The board includes two TSAL6200 IR emitters, the TP4056 battery charging circuit, USB-C, 17 tactile switches, and a 2-pin 1.0 mm pitch battery connector. Select the single-cell rechargeable battery separately, matching the board's battery voltage, connector and polarity; see the [PCB guide](../PCB/README.md).

## Wireless option

The ESP32-S3-Zero is connected through the dedicated 3.3 V UART bridge. GPIO43 is modem TX, GPIO44 is modem RX, and GPIO21 drives its RGB status LED. Use cross-connected TX/RX and a shared ground, following the PCB schematic. The ESP32 firmware is configured for 4 MiB flash.
