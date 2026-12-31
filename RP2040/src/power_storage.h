#ifndef PR_POWER_STORAGE_H
#define PR_POWER_STORAGE_H
#include "settings_record.h"
#include "pico/stdlib.h"
#include "hardware/flash.h"
#include "runtime_multicore.h"
#include "hardware/regs/addressmap.h"
/* Two final 4 KiB sectors of the reserved CONFIG partition, independent
 * of all existing profile and learned slots. Never erase foreign magic. */
#define PR_CFG_START 0xFFE000u
#define PR_CFG_SECTOR 4096u
typedef struct {
    pr_power_policy_t saved;
    pr_ui_preferences_t saved_ui;
    pr_wifi_session_t saved_wifi;
    uint32_t generation;
    int active;
    bool persistent;
} pr_power_store_t;
static inline const uint8_t *pr_cfg_ptr(unsigned side){
    return (const uint8_t *)(uintptr_t)(XIP_BASE+PR_CFG_START+side*PR_CFG_SECTOR);
}
static inline bool pr_cfg_owned(const uint8_t *b){
    const char magic[]="PWR1";
    for(unsigned i=0;i<4;++i)if((b[i]&(uint8_t)magic[i])!=(uint8_t)magic[i])return false;
    return true;
}
static inline void pr_cfg_boot(pr_power_store_t *s,bool flash_ok){
    *s=(pr_power_store_t){.saved=pr_policy_default(),.saved_ui=pr_ui_defaults(),.active=-1};
#if defined(PICO_FLASH_SIZE_BYTES) && PICO_FLASH_SIZE_BYTES>=16777216u
    if(!flash_ok)return;
    const uint8_t *a=pr_cfg_ptr(0),*b=pr_cfg_ptr(1);
    s->persistent=pr_cfg_owned(a)&&pr_cfg_owned(b);
    pr_power_policy_t p,q;pr_ui_preferences_t u,v;uint32_t x=0,y=0;
    pr_wifi_session_t wa,wb;
    bool av=pr_cfg_read(a,&p,&u,&x)&&pr_cfg_read_wifi(a,&wa)&&pr_cfg_read_rotation(a,&u,x),
         bv=pr_cfg_read(b,&q,&v,&y)&&pr_cfg_read_wifi(b,&wb)&&pr_cfg_read_rotation(b,&v,y);
    if(av&&(!bv||x==y||(uint32_t)(x-y)<0x80000000u)){
        s->saved=p;s->saved_ui=u;s->saved_wifi=wa;s->generation=x;s->active=0;
    }else if(bv){s->saved=q;s->saved_ui=v;s->saved_wifi=wb;s->generation=y;s->active=1;}
#else
    (void)flash_ok;
#endif
}
static inline uint16_t pr_cfg_save_network(pr_power_store_t *s,const pr_power_policy_t *p,const pr_ui_preferences_t *ui,const pr_wifi_session_t *wifi){
    if(!pr_policy_valid(p)||!pr_ui_valid(ui)||(wifi->len&&!pr_wifi_session_valid(wifi->data,wifi->len)))return PRM_BAD_ARGUMENT;
    if(!s->persistent){if(!pr_wifi_equal(&s->saved_wifi,wifi))return PRM_BAD_STATE;s->saved=*p;s->saved_ui=*ui;return PRM_OK;}
#if defined(PICO_FLASH_SIZE_BYTES) && PICO_FLASH_SIZE_BYTES>=16777216u
    if(s->generation&&pr_policy_equal(&s->saved,p)&&pr_ui_equal(&s->saved_ui,ui)&&pr_wifi_equal(&s->saved_wifi,wifi))return PRM_OK;
    unsigned side=s->active==0?1u:0u;
    const uint8_t *ptr=pr_cfg_ptr(side);
    if(!pr_cfg_owned(ptr))return PRM_BAD_STATE;
    uint32_t gen=s->generation+1u;if(!gen)gen=1u;
    uint8_t page[256] __attribute__((aligned(4)));
    memset(page,255,sizeof page);pr_cfg_pack(page,p,ui,gen);pr_cfg_pack_wifi(page,wifi);pr_cfg_pack_rotation(page,ui,gen);
    uint32_t off=PR_CFG_START+side*PR_CFG_SECTOR;
    uint32_t irq=pr_flash_guard_begin();
    flash_range_erase(off,PR_CFG_SECTOR);pr_flash_guard_end(irq);
    irq=pr_flash_guard_begin();flash_range_program(off,page,sizeof page);pr_flash_guard_end(irq);
    pr_power_policy_t readback;pr_ui_preferences_t read_ui;pr_wifi_session_t read_wifi;uint32_t g;
    if(!pr_cfg_read(ptr,&readback,&read_ui,&g)||g!=gen||!pr_cfg_read_rotation(ptr,&read_ui,g)||!pr_policy_equal(&readback,p)||!pr_ui_equal(&read_ui,ui)||!pr_cfg_read_wifi(ptr,&read_wifi)||!pr_wifi_equal(&read_wifi,wifi))return PRM_FLASH_ERROR;
    s->saved=readback;s->saved_ui=read_ui;s->saved_wifi=read_wifi;s->generation=gen;s->active=(int)side;
    return PRM_OK;
#else
    return PRM_BAD_STATE;
#endif
}
static inline uint16_t pr_cfg_save(pr_power_store_t *s,const pr_power_policy_t *p,const pr_ui_preferences_t *ui){
    return pr_cfg_save_network(s,p,ui,&s->saved_wifi);
}
#endif
