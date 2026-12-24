idf_component_register(SRCS "main.c" INCLUDE_DIRS "." REQUIRES
    esp_driver_uart esp_driver_gpio esp_driver_rmt esp_wifi esp_event esp_netif nvs_flash bt esp_timer esp_hw_support lwip mbedtls mqtt)
    