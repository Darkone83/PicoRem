#include "flash_layout.h"
#define ASSETS_START PR_APP_BYTES
#define IRDB_START (ASSETS_START + 4u * PR_MIB)
#define LEARNED_START (IRDB_START + 7u * PR_MIB)
#define CONFIG_START (LEARNED_START + 2u * PR_MIB)
_Static_assert(CONFIG_START + PR_MIB == PR_FLASH_BYTES, "flash layout mismatch");
const struct pr_partition pr_partitions[PR_PARTITION_COUNT] = {
    {"APP", 0, PR_APP_BYTES},
    {"ASSETS", ASSETS_START, 4u * PR_MIB},
    {"IRDB", IRDB_START, 7u * PR_MIB},
    {"LEARNED", LEARNED_START, 2u * PR_MIB},
    {"CONFIG", CONFIG_START, PR_MIB}
};
uint32_t pr_jedec_capacity(uint8_t manufacturer, uint8_t type, uint8_t density) {
    if (manufacturer == 0 || manufacturer == 255 || type == 0 || type == 255 || density < 16 || density > 24)
        return 0;
    return UINT32_C(1) << density;
}
bool pr_partition_range(unsigned index, uint32_t relative, uint32_t length, uint32_t physical_bytes) {
    if (index >= PR_PARTITION_COUNT) return false;
    const struct pr_partition *p = &pr_partitions[index];
    if (p->offset > physical_bytes || p->size > physical_bytes - p->offset) return false;
    return relative <= p->size && length <= p->size - relative;
}
