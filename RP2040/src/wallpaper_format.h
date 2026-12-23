#ifndef PR_WALLPAPER_FORMAT_H
#define PR_WALLPAPER_FORMAT_H
#include "prm_usb.h"
#define PR_WALL_COUNT 8u
#define PR_WALL_NONE 255u
#define PR_WALL_WIDTH 240u
#define PR_WALL_HEIGHT 320u
#define PR_WALL_BYTES (PR_WALL_WIDTH*PR_WALL_HEIGHT*2u)
#define PR_WALL_NAME 32u
#define PR_WALL_START 0x200000u
#define PR_WALL_SIDE 0x28000u /* 160 KiB; two per logical slot */
#define PR_WALL_DATA 512u
#define PR_WALL_PAGE 256u
#define PR_WALL_CHUNK 1024u
#define PR_WALL_END (PR_WALL_START+PR_WALL_COUNT*2u*PR_WALL_SIDE)
_Static_assert(PR_WALL_END<=0x600000u,"wallpapers exceed ASSETS");
_Static_assert(PR_WALL_DATA+PR_WALL_BYTES<=PR_WALL_SIDE,"wallpaper side too small");
_Static_assert(PR_WALL_BYTES%PR_WALL_CHUNK==0,"unaligned wallpaper payload");
typedef struct {
    uint32_t generation,crc;
    const uint16_t *pixels;
    char name[PR_WALL_NAME];
    int8_t side;
    bool used,blocked;
} pr_wall_entry_t;
typedef struct {
    pr_wall_entry_t entries[PR_WALL_COUNT];
    uint8_t count;
    bool available;
} pr_wall_directory_t;
static inline uint32_t pr_wall_offset(unsigned slot,unsigned side){return PR_WALL_START+(slot*2u+side)*PR_WALL_SIDE;}
static inline bool pr_wall_newer(uint32_t a,uint32_t b){return a!=b&&(uint32_t)(a-b)<0x80000000u;}
static inline bool pr_wall_name_ok(const uint8_t *p){
    bool ended=false,nonempty=false;
    for(unsigned i=0;i<PR_WALL_NAME;++i){
        if(!p[i])ended=true;
        else if(ended||p[i]<32u||p[i]>126u)return false;
        else nonempty=true;
    }
    return ended&&nonempty;
}
static inline bool pr_wall_is_blank(const uint8_t *p,size_t n){
    while(n--)if(*p++!=0xffu)return false;
    return true;
}
static inline bool pr_wall_header_ok(const uint8_t *p,unsigned slot){
    if(memcmp(p,"WLP1",4)||!prm_get32(p+4)||p[48]!=slot||p[49]||p[50]||p[51]||
        prm_get32(p+52)!=prm_crc32(p,52))return false;
    uint32_t bytes=prm_get32(p+8);
    if(bytes==0)return !prm_get32(p+12)&&!p[16];
    return bytes==PR_WALL_BYTES&&pr_wall_name_ok(p+16);
}
static inline bool pr_wall_stage_ok(const uint8_t *p,unsigned slot,unsigned side){
    return !memcmp(p,"WST1",4)&&p[4]==slot&&p[5]==side&&!p[6]&&!p[7]&&prm_get32(p+8)&&prm_get32(p+12)==prm_crc32(p,12);
}
static inline void pr_wall_stage_page(uint8_t *b,unsigned slot,unsigned side,uint32_t gen){
    memset(b,0xff,PR_WALL_PAGE);memcpy(b,"WST1",4);b[4]=(uint8_t)slot;b[5]=(uint8_t)side;b[6]=b[7]=0;
    prm_put32(b+8,gen);prm_put32(b+12,prm_crc32(b,12));
}
static inline void pr_wall_header_page(uint8_t *b,unsigned slot,uint32_t gen,uint32_t size,uint32_t crc,const char *name){
    memset(b,0xff,PR_WALL_PAGE);memcpy(b,"WLP1",4);prm_put32(b+4,gen);prm_put32(b+8,size);prm_put32(b+12,crc);
    memset(b+16,0,PR_WALL_NAME);if(size)memcpy(b+16,name,PR_WALL_NAME);
    b[48]=(uint8_t)slot;b[49]=b[50]=b[51]=0;prm_put32(b+52,prm_crc32(b,52));
}
static inline bool pr_wall_decode(const uint8_t *p,unsigned slot,unsigned side,pr_wall_entry_t *e){
    memset(e,0,sizeof *e);e->side=-1;
    if(!pr_wall_header_ok(p,slot))return false;
    uint32_t size=prm_get32(p+8),crc=prm_get32(p+12);
    if(size&&crc!=prm_crc32(p+PR_WALL_DATA,PR_WALL_BYTES))return false;
    e->generation=prm_get32(p+4);e->crc=crc;e->side=(int8_t)side;e->used=size!=0;
    if(size){memcpy(e->name,p+16,PR_WALL_NAME);e->pixels=(const uint16_t *)(const void *)(p+PR_WALL_DATA);}
    return true;
}
static inline bool pr_wall_present(const pr_wall_directory_t *d,unsigned slot){
    return d&&d->available&&slot<PR_WALL_COUNT&&d->entries[slot].used;
}
#endif
