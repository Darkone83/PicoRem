#ifndef FLASH_LAYOUT_H
#define FLASH_LAYOUT_H
#include <stdbool.h>
#include <stdint.h>
#define PR_MIB (1024u * 1024u)
#define PR_FLASH_BYTES (16u * PR_MIB)
#define PR_APP_BYTES (2u * PR_MIB)
#define PR_PARTITION_COUNT 5u
struct pr_partition { const char *name; uint32_t offset; uint32_t size; };
extern const struct pr_partition pr_partitions[PR_PARTITION_COUNT];
uint32_t pr_jedec_capacity(uint8_t manufacturer, uint8_t type, uint8_t density);
bool pr_partition_range(unsigned index, uint32_t relative, uint32_t length, uint32_t physical_bytes);
#endif
