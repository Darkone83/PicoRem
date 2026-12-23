#ifndef PR_UPDATE_FLASH_H
#define PR_UPDATE_FLASH_H
#include "update_image.h"
#include "hardware/flash.h"
#include "runtime_multicore.h"
#include "hardware/regs/addressmap.h"
#define PR_UPDATE_STAGE_MAGIC "PRST-V1"
/* Shared by staging and the mutually exclusive final RAM installer.
 * One sector scratch, never allocated on the core 0 stack. */
static uint8_t pr_update_sector[4096] __attribute__((aligned(4)));
static inline const uint8_t *pr_update_stage_ptr(void){return (const uint8_t *)(uintptr_t)(XIP_BASE+PR_UPDATE_STAGE);}
static inline bool pr_update_blank(const uint8_t *p,size_t n){for(size_t i=0;i<n;i++)if(p[i]!=255)return false;return true;}
static inline bool pr_update_prepare_flash(void){
#if defined(PICO_FLASH_SIZE_BYTES) && PICO_FLASH_SIZE_BYTES>=16777216u
    const uint8_t *p=pr_update_stage_ptr();
    if(!memcmp(p,PR_UPDATE_STAGE_MAGIC,8))return true;
    /* Unknown data must not be overwritten, even if the first sector is blank. */
    if(!pr_update_blank(p,PR_UPDATE_END-PR_UPDATE_STAGE))return false;
    uint8_t page[256] __attribute__((aligned(4)));memset(page,255,sizeof page);memcpy(page,PR_UPDATE_STAGE_MAGIC,8);
    uint32_t irq=pr_flash_guard_begin();flash_range_program(PR_UPDATE_STAGE,page,sizeof page);pr_flash_guard_end(irq);
    return !memcmp(p,page,sizeof page);
#else
    return false;
#endif
}
static inline bool pr_update_write_flash(uint32_t offset,const uint8_t *p,size_t n){
#if defined(PICO_FLASH_SIZE_BYTES) && PICO_FLASH_SIZE_BYTES>=16777216u
    if(!p||!n||offset%256u||offset>PR_UPDATE_MAX||n>PR_UPDATE_MAX-offset)return false;
    /* Program a whole contiguous sector portion in one lockout, not one
     * expensive dual-core/UART drain per 256-byte page. Never erase a
     * sector twice when the sender uses smaller aligned chunks. */
    for(size_t done=0;done<n;){
        uint32_t address=PR_UPDATE_DATA+offset+(uint32_t)done;
        size_t room=4096u-(address%4096u),count=n-done<room?n-done:room;
        size_t padded=(count+255u)&~255u;
        memset(pr_update_sector,255,padded);memcpy(pr_update_sector,p+done,count);
        uint32_t irq=pr_flash_guard_begin();
        if(!(address%4096u))flash_range_erase(address,4096u);
        flash_range_program(address,pr_update_sector,padded);pr_flash_guard_end(irq);
        if(memcmp(pr_update_stage_ptr()+address-PR_UPDATE_STAGE,pr_update_sector,padded))return false;
        done+=count;
    }
    return true;
#else
    (void)offset;(void)p;(void)n;return false;
#endif
}
static inline pr_update_storage_t pr_update_storage(void){
    return (pr_update_storage_t){.bytes=pr_update_stage_ptr()+4096,.prepare=pr_update_prepare_flash,.write=pr_update_write_flash};
}
/* Based on DC-OGX-W's RP2040 RAM installer. Core 1 remains locked out until reset.
 * Do not call SDK or libc after the first erase; all writes/readback use
 * ROM functions and a SRAM sector buffer. Program boot sector LAST.
 * A loss of power can still require BOOTSEL/USB UF2 recovery. */
#if defined(PICO_RP2040) && PICO_RP2040
#include "pico/bootrom.h"
#include "hardware/regs/psm.h"
#include "hardware/regs/watchdog.h"
#include "hardware/structs/dma.h"
#include "hardware/structs/psm.h"
#include "hardware/structs/watchdog.h"
typedef struct {
    rom_connect_internal_flash_fn connect;
    rom_flash_exit_xip_fn exit_xip;
    rom_flash_range_erase_fn erase;
    rom_flash_range_program_fn program;
    rom_flash_flush_cache_fn flush;
    rom_flash_enter_cmd_xip_fn enter_xip;
    rom_reset_usb_boot_fn usb_boot;
    uint32_t image_size;
    uint8_t *sector;
} pr_install_ctx_t;
static pr_install_ctx_t pr_install_context;
static void __attribute__((noreturn)) __no_inline_not_in_flash_func(pr_install_ram)(pr_install_ctx_t *c){
    watchdog_hw->ctrl=0;
    dma_hw->abort=DMA_CHAN_ABORT_BITS;while(dma_hw->abort){__asm volatile("nop");}
    uint32_t count=(c->image_size+4095u)/4096u;
    for(uint32_t i=0;i<count;i++){
        uint32_t index=(i+1u==count)?0u:i+1u,off=index*4096u;
        const volatile uint8_t *src=(const volatile uint8_t *)(uintptr_t)(PR_UPDATE_BASE+PR_UPDATE_DATA+off);
        /* Volatile destination prevents compiler synthesis of an XIP
         * memcpy/memset call in this RAM-only routine. */
        volatile uint8_t *sector=c->sector;
        for(uint32_t j=0;j<4096u;j++)sector[j]=off+j<c->image_size?src[j]:255u;
        c->connect();c->exit_xip();c->erase(off,4096u,4096u,0x20u);c->program(off,c->sector,4096u);c->flush();c->enter_xip();
        const volatile uint8_t *dest=(const volatile uint8_t *)(uintptr_t)(PR_UPDATE_BASE+off);
        for(uint32_t j=0;j<4096u;j++)if(dest[j]!=c->sector[j]){c->usb_boot(0,0);for(;;){__asm volatile("nop");}}
    }
    watchdog_hw->scratch[4]=0;
    psm_hw->wdsel=PSM_WDSEL_BITS&~(PSM_WDSEL_ROSC_BITS|PSM_WDSEL_XOSC_BITS);
    watchdog_hw->ctrl=WATCHDOG_CTRL_TRIGGER_BITS;for(;;){__asm volatile("nop");}
}
static inline const char *pr_update_install(const pr_update_image_t *image){
    const char *invalid=pr_update_validate(pr_update_storage().bytes,image,true);if(invalid)return invalid;
    pr_install_ctx_t *c=&pr_install_context;
    c->connect=(rom_connect_internal_flash_fn)rom_func_lookup(ROM_FUNC_CONNECT_INTERNAL_FLASH);
    c->exit_xip=(rom_flash_exit_xip_fn)rom_func_lookup(ROM_FUNC_FLASH_EXIT_XIP);
    c->erase=(rom_flash_range_erase_fn)rom_func_lookup(ROM_FUNC_FLASH_RANGE_ERASE);
    c->program=(rom_flash_range_program_fn)rom_func_lookup(ROM_FUNC_FLASH_RANGE_PROGRAM);
    c->flush=(rom_flash_flush_cache_fn)rom_func_lookup(ROM_FUNC_FLASH_FLUSH_CACHE);
    c->enter_xip=(rom_flash_enter_cmd_xip_fn)rom_func_lookup(ROM_FUNC_FLASH_ENTER_CMD_XIP);
    c->usb_boot=(rom_reset_usb_boot_fn)rom_func_lookup(ROM_FUNC_RESET_USB_BOOT);c->image_size=image->size;c->sector=pr_update_sector;
    if(!c->connect||!c->exit_xip||!c->erase||!c->program||!c->flush||!c->enter_xip||!c->usb_boot)return "bootrom_unavailable";
    pr_flash_guard_begin();pr_install_ram(c);
}
#else
static inline const char *pr_update_install(const pr_update_image_t *image){(void)image;return "hardware_required";}
#endif
#endif
