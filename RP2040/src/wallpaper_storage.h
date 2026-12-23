#ifndef PR_WALLPAPER_STORAGE_H
#define PR_WALLPAPER_STORAGE_H
#include "wallpaper_format.h"
#include "pico/stdlib.h"
#include "hardware/flash.h"
#include "runtime_multicore.h"
#include "hardware/regs/addressmap.h"
#define PR_WALL_TIMEOUT_MS 30000u
typedef struct {
    bool active;
    uint8_t slot,side;
    uint32_t token,generation,crc,received,last_ms;
    char name[PR_WALL_NAME];
} pr_wall_upload_t;
static inline const uint8_t *pr_wall_ptr(unsigned slot,unsigned side){
    return (const uint8_t *)(uintptr_t)(XIP_BASE+pr_wall_offset(slot,side));
}
static inline bool pr_wall_owned(const uint8_t *p,unsigned slot,unsigned side){
    /* Only exact valid ownership markers or an entirely blank side.
     * Do not treat an erased header above foreign data as permission. */
    return pr_wall_header_ok(p,slot)||pr_wall_stage_ok(p+PR_WALL_PAGE,slot,side)||pr_wall_is_blank(p,PR_WALL_SIDE);
}
static inline void pr_wall_boot(pr_wall_directory_t *d,bool flash_ok){
    memset(d,0,sizeof *d);
    for(unsigned i=0;i<PR_WALL_COUNT;++i)d->entries[i].side=-1;
#if defined(PICO_FLASH_SIZE_BYTES) && PICO_FLASH_SIZE_BYTES >= PR_WALL_END
    if(!flash_ok)return;
    d->available=true;
    for(unsigned i=0;i<PR_WALL_COUNT;++i){
        const uint8_t *a=pr_wall_ptr(i,0),*b=pr_wall_ptr(i,1);
        pr_wall_entry_t x,y;
        bool av=pr_wall_decode(a,i,0,&x),bv=pr_wall_decode(b,i,1,&y);
        if(av&&(!bv||!pr_wall_newer(y.generation,x.generation)))d->entries[i]=x;
        else if(bv)d->entries[i]=y;
        d->entries[i].blocked=!pr_wall_owned(a,i,0)||!pr_wall_owned(b,i,1);
        if(d->entries[i].used)++d->count;
    }
#else
    (void)flash_ok;
#endif
}
static inline void pr_wall_expire(pr_wall_upload_t *u,uint32_t now){
    if(u->active&&(uint32_t)(now-u->last_ms)>=PR_WALL_TIMEOUT_MS)u->active=false;
}
static inline uint32_t pr_wall_next_gen(uint32_t gen){return gen==UINT32_MAX?1u:gen+1u;}
static inline bool pr_wall_prepare(unsigned slot,unsigned side,uint32_t gen){
    const uint8_t *p=pr_wall_ptr(slot,side);
    if(!pr_wall_owned(p,slot,side))return false;
    uint32_t off=pr_wall_offset(slot,side);
    /* Erase the first sector LAST, preserving the old ownership marker
     * until the rest is erased. No writes occur on the active side. */
    for(uint32_t j=4096;j<PR_WALL_SIDE;j+=4096){
        uint32_t irq=pr_flash_guard_begin();
        flash_range_erase(off+j,4096);pr_flash_guard_end(irq);sleep_ms(1);
    }
    uint32_t irq=pr_flash_guard_begin();flash_range_erase(off,4096);pr_flash_guard_end(irq);
    uint8_t page[PR_WALL_PAGE] __attribute__((aligned(4)));
    pr_wall_stage_page(page,slot,side,gen);
    irq=pr_flash_guard_begin();flash_range_program(off+PR_WALL_PAGE,page,sizeof page);pr_flash_guard_end(irq);
    return pr_wall_stage_ok(p+PR_WALL_PAGE,slot,side);
}
static inline uint16_t pr_wall_begin(pr_wall_directory_t *d,pr_wall_upload_t *u,const uint8_t *b,size_t n,uint32_t now){
    if(!d->available)return PRM_BAD_STATE;
    if(u->active)return PRM_BUSY;
    /* <BBBBIII32s>: slot, reserved[3], expected generation, token, CRC, name */
    if(n!=48||b[0]>=PR_WALL_COUNT||b[1]||b[2]||b[3]||!prm_get32(b+8)||!pr_wall_name_ok(b+16))return PRM_BAD_ARGUMENT;
    unsigned slot=b[0];pr_wall_entry_t *e=&d->entries[slot];
    if(e->blocked||e->generation!=prm_get32(b+4))return PRM_BAD_STATE;
    unsigned side=e->side==0?1u:0u;
    uint32_t gen=pr_wall_next_gen(e->generation);
    if(!pr_wall_prepare(slot,side,gen))return PRM_FLASH_ERROR;
    *u=(pr_wall_upload_t){.active=true,.slot=(uint8_t)slot,.side=(uint8_t)side,.token=prm_get32(b+8),
                         .generation=gen,.crc=prm_get32(b+12),.last_ms=now};
    memcpy(u->name,b+16,PR_WALL_NAME);return PRM_OK;
}
static inline uint16_t pr_wall_write(pr_wall_upload_t *u,const uint8_t *b,size_t n,uint32_t now){
    if(!u->active)return PRM_BAD_STATE;
    if(n!=8u+PR_WALL_CHUNK||prm_get32(b)!=u->token||prm_get32(b+4)!=u->received||
       u->received>PR_WALL_BYTES-PR_WALL_CHUNK)return PRM_BAD_ARGUMENT;
    uint8_t page[PR_WALL_CHUNK] __attribute__((aligned(4)));memcpy(page,b+8,sizeof page);
    uint32_t off=pr_wall_offset(u->slot,u->side)+PR_WALL_DATA+u->received;
    uint32_t irq=pr_flash_guard_begin();flash_range_program(off,page,sizeof page);pr_flash_guard_end(irq);
    if(memcmp(pr_wall_ptr(u->slot,u->side)+PR_WALL_DATA+u->received,page,sizeof page)){
        u->active=false;return PRM_FLASH_ERROR;
    }
    u->received+=PR_WALL_CHUNK;u->last_ms=now;return PRM_OK;
}
static inline uint16_t pr_wall_commit(pr_wall_directory_t *d,unsigned slot,unsigned side,uint32_t gen,uint32_t size,uint32_t crc,const char *name){
    uint8_t page[PR_WALL_PAGE] __attribute__((aligned(4)));
    pr_wall_header_page(page,slot,gen,size,crc,name);
    uint32_t irq=pr_flash_guard_begin();flash_range_program(pr_wall_offset(slot,side),page,sizeof page);pr_flash_guard_end(irq);
    pr_wall_entry_t entry;
    if(!pr_wall_decode(pr_wall_ptr(slot,side),slot,side,&entry)||entry.generation!=gen||entry.crc!=crc||entry.used!=(size!=0))return PRM_FLASH_ERROR;
    bool was=d->entries[slot].used;
    d->entries[slot]=entry;
    if(was&&!entry.used)--d->count;
    else if(!was&&entry.used)++d->count;
    return PRM_OK;
}
static inline uint16_t pr_wall_finish(pr_wall_directory_t *d,pr_wall_upload_t *u,const uint8_t *b,size_t n){
    if(!u->active)return PRM_BAD_STATE;
    if(n!=4||prm_get32(b)!=u->token||u->received!=PR_WALL_BYTES)return PRM_BAD_ARGUMENT;
    u->active=false;
    if(prm_crc32(pr_wall_ptr(u->slot,u->side)+PR_WALL_DATA,PR_WALL_BYTES)!=u->crc)return PRM_BAD_CRC;
    return pr_wall_commit(d,u->slot,u->side,u->generation,PR_WALL_BYTES,u->crc,u->name);
}
static inline uint16_t pr_wall_delete(pr_wall_directory_t *d,unsigned slot,uint32_t expected){
    if(!pr_wall_present(d,slot))return PRM_BAD_STATE;
    pr_wall_entry_t *e=&d->entries[slot];
    if(e->blocked||e->generation!=expected)return PRM_BAD_STATE;
    unsigned side=e->side==0?1u:0u;uint32_t gen=pr_wall_next_gen(expected);
    if(!pr_wall_prepare(slot,side,gen))return PRM_FLASH_ERROR;
    return pr_wall_commit(d,slot,side,gen,0,0,NULL);
}
#endif
