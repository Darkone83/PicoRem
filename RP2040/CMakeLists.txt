cmake_minimum_required(VERSION 3.13...4.0)

# == DO NOT EDIT THE FOLLOWING LINES for the Raspberry Pi Pico VS Code Extension to work ==
if(WIN32)
    set(USERHOME $ENV{USERPROFILE})
else()
    set(USERHOME $ENV{HOME})
endif()
set(sdkVersion 2.3.1)
set(toolchainVersion 15_2_Rel1)
set(picotoolVersion 2.3.1)
set(picoVscode ${USERHOME}/.pico-sdk/cmake/pico-vscode.cmake)
if (EXISTS ${picoVscode})
    include(${picoVscode})
endif()
# ====================================================================================

set(CMAKE_C_STANDARD 11)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
set(PICO_BOARD pico CACHE STRING "Board type")
include(pico_sdk_import.cmake)
project(picorem_test C CXX ASM)
pico_sdk_init()

add_executable(picorem_test
    src/main.c
    src/flash_layout.c
    src/display.c
    src/touch.c
    src/touch_logic.c
    src/diag_ui.c
)
target_include_directories(picorem_test PRIVATE src)
# Standard Pico board, fitted 16 MiB W25Q128. APP linker limit remains 2 MiB.
target_compile_definitions(picorem_test PRIVATE PICO_FLASH_SIZE_BYTES=16777216)
target_link_libraries(picorem_test PRIVATE
    pico_stdlib
    pico_multicore
    hardware_flash
    hardware_sync
    hardware_spi
    hardware_i2c
    hardware_pwm
    hardware_pio
    hardware_dma
    hardware_clocks
    hardware_uart
)
pico_enable_stdio_uart(picorem_test 0)
pico_enable_stdio_usb(picorem_test 1)
pico_add_extra_outputs(picorem_test)

# Generate the PicoRem network-update package after the SDK's .bin output.
# Use the VS Code-selected Python interpreter; no new tools or dependencies.
find_package(Python3 REQUIRED COMPONENTS Interpreter)
set(PICOREM_UPDATE_PACKER "${CMAKE_CURRENT_SOURCE_DIR}/tools/make_update.py")
# Script edits must also invalidate the linked output under Ninja.
set_property(TARGET picorem_test APPEND PROPERTY LINK_DEPENDS "${PICOREM_UPDATE_PACKER}")
add_custom_command(TARGET picorem_test POST_BUILD
    BYPRODUCTS "${CMAKE_CURRENT_BINARY_DIR}/picorem_test.pru"
    COMMAND "${Python3_EXECUTABLE}" "${PICOREM_UPDATE_PACKER}"
        --input "$<TARGET_FILE_DIR:picorem_test>/picorem_test.bin"
        --output "$<TARGET_FILE_DIR:picorem_test>/picorem_test.pru"
    COMMENT "Packaging PicoRem wireless firmware update (.pru)"
    VERBATIM
)
