# Getting started with PicoRem

## Install the software

Build the [RP2040](../RP2040/README.md), optional [ESP32-S3 modem](../ESP32-S3/README.md), and [Studio](../Studio/README.md) using their respective guides. Install the RP2040 UF2 via BOOTSEL and the ESP32-S3 image via ESP-IDF.

## Configure devices and activities

- Connect PicoRem by USB and select its serial port under **My PicoRem**. Inspect the device.
- In **Devices**, add your equipment manually or find a model in **Device Library**. Index a supported external source or import an IR file to populate your local catalog.
- Assign available commands and physical key functions; create activities that combine multiple devices.
- Use **Remote Designer** to place command buttons, page links, labels, icons, and gesture pads on the grid. The remote owns the header and footer. Directional gestures may be assigned to command actions.
- Save the workspace. In **Review & Sync**, review the target remote and select the profiles to transfer. Verify the install.
- Export a workspace backup and a device snapshot from **Backup & Recovery**.

## Wi-Fi setup

The modem requires local 2.4 GHz Wi-Fi. Connect by USB, open **My PicoRem**, and use Wi-Fi setup to scan for networks and save the desired credentials. Once connected, use LAN discovery or enter the IP address shown by the remote. Wi-Fi is optional for infrared operation.

## Update the RP2040 wirelessly

Use the PRU produced by the RP2040 build. On the remote, enter the firmware update screen and read the local update code. In Studio choose **My PicoRem → Wi-Fi → Wireless firmware update**. Enter the code, choose the firmware package and allow the transfer to complete. Verify the package and confirm installation on the remote when prompted. Keep the remote powered and on the network until it restarts. USB BOOTSEL remains available for installation and recovery.

## Local data

Studio stores workspaces, IR catalog data and backups locally. Imported files can have their own license and provenance. Only distribute data that you have the right to share; the repository does not contain a downloaded catalog or stored credentials.
