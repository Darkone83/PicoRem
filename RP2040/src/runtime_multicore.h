#ifndef PR_RUNTIME_MULTICORE_H
#define PR_RUNTIME_MULTICORE_H
#include "hardware/sync.h"
#if defined(PICO_RP2040) && PICO_RP2040
/* Core 0 exclusively owns persistent storage and the RAM OTA installer.
 * All XIP-off operations enter this guard after staging data in SRAM. */
uint32_t pr_flash_guard_begin(void);
void pr_flash_guard_end(uint32_t irq);
#else
static inline uint32_t pr_flash_guard_begin(void){return save_and_disable_interrupts();}
static inline void pr_flash_guard_end(uint32_t irq){restore_interrupts(irq);}
#endif
#endif
