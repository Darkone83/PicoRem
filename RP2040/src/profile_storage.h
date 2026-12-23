#ifndef PR_PROFILE_STORAGE_H
#define PR_PROFILE_STORAGE_H
#include "pdp4_layout.h"
#include "pico/stdlib.h"
#include "hardware/flash.h"
#include "runtime_multicore.h"
#include "hardware/regs/addressmap.h"
/* Tail 3 MiB of IRDB: 24 independent 128 KiB journals. First pair
 * is exactly the legacy r0.6.x location. Leave 4 MiB for future IR catalog. */
#define PDP_LIBRARY_START 0xA00000u
_Static_assert(PDP_LIBRARY_START+(PDP_MAX_PROFILES-1u)*2u*PDP_SLOT_SIZE==PDP_SLOT0,"Profile journal overlaps legacy pair");
_Static_assert(PDP_SLOT_END==0xD00000u,"Profile journal exceeds IRDB");
#if defined(PICO_FLASH_SIZE_BYTES) && PICO_FLASH_SIZE_BYTES >= PDP_SLOT_END
#define PDP_PERSIST_COMPILED 1
#else
#define PDP_PERSIST_COMPILED 0
#endif
typedef struct {
    pdp_directory_t dir;
    pdp_view_t view;
    bool persistent,available;
    uint8_t committed;
#if !PDP_PERSIST_COMPILED
    uint8_t ram[2][PDP_MAX_BYTES];
#endif
} pdp_store_t;
static inline uint32_t pdp_offset(unsigned pair,unsigned side){
    return pair?PDP_LIBRARY_START+(pair-1u)*2u*PDP_SLOT_SIZE+side*PDP_SLOT_SIZE:PDP_SLOT0+side*PDP_SLOT_SIZE;
}
static inline const uint8_t *pdp_slot_ptr(unsigned pair,unsigned side){
    return (const uint8_t *)(uintptr_t)(XIP_BASE+pdp_offset(pair,side));
}
static inline bool pdp_owned(const uint8_t *p){
    const char magic[]="PRPF";
    for(unsigned j=0;j<4;++j)if((p[j]&(uint8_t)magic[j])!=(uint8_t)magic[j])return false;
    return true;
}
static inline bool pdp_read_entry(const uint8_t *p,pdp_view_t *v,uint32_t *gen){
    memset(v,0,sizeof *v);
    if(memcmp(p,"PRPF",4)||prm_get32(p+16)!=prm_crc32(p,16)||!prm_get32(p+4))return false;
    *gen=prm_get32(p+4);
    if(!prm_get32(p+8)&&!prm_get32(p+12))return true; /* committed tombstone */
    uint32_t n=prm_get32(p+8);
    if(n<PDP_HEADER_BYTES||n>PDP_MAX_BYTES||prm_crc32(p+PDP_SLOT_HEADER,n)!=prm_get32(p+12))return false;
    if(!pdp_installed_parse(p+PDP_SLOT_HEADER,n,v))return false;
    v->generation=*gen;return true;
}
static inline bool pdp_store_select(pdp_store_t *s,unsigned i){
    if(i>=s->dir.capacity||!s->dir.entries[i].used)return false;
    s->dir.selected=(uint8_t)i;s->view=s->dir.entries[i].view;return true;
}
/* Explicit Studio selection: reject stale directory entries, never select by name. */
static inline uint16_t pdp_store_select_checked(pdp_store_t *s,const uint8_t *b,size_t n){
    if(n!=21u||b[0]>=s->dir.capacity)return PRM_BAD_ARGUMENT;
    const pdp_entry_t *e=&s->dir.entries[b[0]];
    if(!s->available||!e->used||e->generation!=prm_get32(b+1)||memcmp(e->view.id,b+5,16))return PRM_BAD_STATE;
    return pdp_store_select(s,b[0])?PRM_OK:PRM_BAD_STATE;
}
static inline void pdp_store_deselect(pdp_store_t *s){
    s->dir.selected=PDP_NO_KEY;memset(&s->view,0,sizeof s->view);
}
static inline bool pdp_store_restore_identity(pdp_store_t *s,const uint8_t id[16]){
    pdp_store_deselect(s);
    for(unsigned i=0;i<s->dir.capacity;i++){
        const pdp_entry_t *e=&s->dir.entries[i];
        if(e->used&&e->view.version2&&!memcmp(e->view.id,id,16))return pdp_store_select(s,i);
    }
    return false;
}
static inline void pdp_choose(pdp_store_t *s){
    if(pdp_store_select(s,s->dir.selected))return;
    s->dir.selected=PDP_NO_KEY;memset(&s->view,0,sizeof s->view);
    for(unsigned i=0;i<s->dir.capacity;++i)if(pdp_store_select(s,i))break;
}
static inline void pdp_store_boot(pdp_store_t *s,bool flash_ok){
    memset(s,0,sizeof *s);s->dir.selected=PDP_NO_KEY;s->committed=PDP_NO_KEY;
#if PDP_PERSIST_COMPILED
    s->available=flash_ok;s->persistent=flash_ok;if(!flash_ok)return;
    s->dir.capacity=PDP_MAX_PROFILES;
    for(unsigned i=0;i<s->dir.capacity;++i){
        pdp_entry_t *e=&s->dir.entries[i];e->active=-1;
        const uint8_t *a=pdp_slot_ptr(i,0),*b=pdp_slot_ptr(i,1);
        e->blocked=!pdp_owned(a)||!pdp_owned(b);
        pdp_view_t av,bv;uint32_t ag=0,bg=0;
        bool va=pdp_read_entry(a,&av,&ag),vb=pdp_read_entry(b,&bv,&bg);
        if(va&&(!vb||!pdp_seq_newer(bg,ag))){e->view=av;e->generation=ag;e->active=0;}
        else if(vb){e->view=bv;e->generation=bg;e->active=1;}
        e->used=e->view.count!=0;if(e->used)++s->dir.count;
    }
#else
    (void)flash_ok;s->available=true;s->dir.capacity=2;
    for(unsigned i=0;i<2;++i)s->dir.entries[i].active=-1;
#endif
    pdp_choose(s);
}
/* Commit header last; deleting writes a newer tombstone, not merely erasing one side. */
static inline uint16_t pdp_write_entry(pdp_store_t *s,unsigned i,const pdp_view_t *candidate){
    pdp_entry_t *e=&s->dir.entries[i];
    if(e->blocked)return PRM_BAD_STATE;
    uint32_t seq=e->generation+1u;if(!seq)seq=1u;
    pdp_view_t verified={0};
    unsigned side=e->active==0?1u:0u;
#if PDP_PERSIST_COMPILED
    uint32_t off=pdp_offset(i,side);
    const uint8_t *ptr=pdp_slot_ptr(i,side);
    if(!pdp_owned(ptr))return PRM_BAD_STATE;
    uint32_t len=candidate?candidate->len:0,crc=candidate?candidate->crc:0;
    uint32_t erased=(PDP_SLOT_HEADER+len+4095u)&~4095u;
    if(erased>PDP_SLOT_SIZE)return PRM_NO_SPACE;
    for(uint32_t j=0;j<erased;j+=4096u){
        uint32_t irq=pr_flash_guard_begin();flash_range_erase(off+j,4096u);pr_flash_guard_end(irq);sleep_ms(1);
    }
    uint8_t page[256] __attribute__((aligned(4)));
    for(uint32_t pos=0;pos<len;pos+=256u){
        uint32_t n=len-pos;if(n>256u)n=256u;
        memset(page,0xff,sizeof page);memcpy(page,candidate->blob+pos,n);
        uint32_t irq=pr_flash_guard_begin();flash_range_program(off+PDP_SLOT_HEADER+pos,page,sizeof page);pr_flash_guard_end(irq);
        if(memcmp(ptr+PDP_SLOT_HEADER+pos,page,sizeof page))return PRM_FLASH_ERROR;
        sleep_ms(1);
    }
    if(len&&prm_crc32(ptr+PDP_SLOT_HEADER,len)!=crc)return PRM_FLASH_ERROR;
    pdp_slot_header(page,seq,len,crc);
    uint32_t irq=pr_flash_guard_begin();flash_range_program(off,page,sizeof page);pr_flash_guard_end(irq);
    uint32_t gen;
    if(!pdp_read_entry(ptr,&verified,&gen)||gen!=seq||verified.len!=len||verified.crc!=crc)return PRM_FLASH_ERROR;
#else
    if(candidate){
        memcpy(s->ram[i],candidate->blob,candidate->len);
        if(!pdp_installed_parse(s->ram[i],candidate->len,&verified))return PRM_BAD_ARGUMENT;
        verified.generation=seq;
    }
#endif
    if(e->used&&!candidate)--s->dir.count;
    else if(!e->used&&candidate)++s->dir.count;
    e->view=verified;e->active=(int8_t)side;e->generation=seq;e->used=candidate!=NULL;
    pdp_choose(s);return PRM_OK;
}
static inline uint16_t pdp_store_commit(pdp_store_t *s,const pdp_view_t *candidate){
    if(!s->available||!candidate->version2)return PRM_BAD_STATE;
    unsigned free_slot=PDP_MAX_PROFILES;
    for(unsigned i=0;i<s->dir.capacity;++i){
        pdp_entry_t *e=&s->dir.entries[i];
        if(e->used&&!memcmp(e->view.id,candidate->id,16)){
            s->committed=(uint8_t)i;
            if(e->view.len==candidate->len&&e->view.crc==candidate->crc&&!memcmp(e->view.blob,candidate->blob,candidate->len))return PRM_OK;
            return pdp_write_entry(s,i,candidate);
        }
        if(!e->used&&!e->blocked&&free_slot==PDP_MAX_PROFILES)free_slot=i;
    }
    if(free_slot==PDP_MAX_PROFILES)return PRM_NO_SPACE;
    s->committed=(uint8_t)free_slot;return pdp_write_entry(s,free_slot,candidate);
}
/* Same journal commit as Studio upload, but preserve active selection and
 * fail if the target has been replaced while the keyboard was open. */
static inline uint16_t pdp_store_rename(pdp_store_t *s,unsigned i,uint32_t gen,const uint8_t *id,const char *name,uint8_t *scratch,size_t cap){
    if(!s->available||i>=s->dir.capacity)return PRM_BAD_ARGUMENT;
    pdp_entry_t *e=&s->dir.entries[i];
    if(!e->used||!e->view.version2||e->generation!=gen||memcmp(e->view.id,id,16))return PRM_BAD_STATE;
    pdp_view_t candidate;
    if(!pdp_installed_rename(&e->view,name,scratch,cap,&candidate))return PRM_BAD_ARGUMENT;
    if(!strcmp(e->view.name,candidate.name))return PRM_OK;
    bool deselected=s->dir.selected==PDP_NO_KEY;
    uint16_t r=pdp_write_entry(s,i,&candidate);
    if(r==PRM_OK&&deselected)pdp_store_deselect(s);
    return r;
}
static inline uint16_t pdp_store_delete(pdp_store_t *s,unsigned i,uint32_t gen,const uint8_t *id){
    if(i>=s->dir.capacity)return PRM_BAD_ARGUMENT;
    pdp_entry_t *e=&s->dir.entries[i];
    if(!e->used||e->generation!=gen||memcmp(e->view.id,id,16))return PRM_BAD_STATE;
    return pdp_write_entry(s,i,NULL);
}
#endif
