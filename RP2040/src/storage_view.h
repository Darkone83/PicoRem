#ifndef PR_STORAGE_VIEW_H
#define PR_STORAGE_VIEW_H
/* Logical storage accounting, NOT a scan of erased/stale flash sectors.
 * Each empty, writable journal slot is one installable payload allocation.
 * The remainder stays reserved to firmware, future banks, and atomic copies.
 */
#include "flash_layout.h"
#include "profile_logic.h"
#include "wallpaper_format.h"
#include <string.h>
enum {PR_ST_FIRMWARE,PR_ST_DEVICES,PR_ST_ACTIVITIES,PR_ST_WALLPAPERS,PR_ST_SETTINGS,PR_ST_RESERVED,PR_ST_AVAILABLE,PR_ST_COUNT};
typedef struct {
    uint32_t bytes[PR_ST_COUNT],total,used;
    unsigned devices,activities,wallpapers,profile_free,wall_free,profile_blocked,wall_blocked;
    uint32_t valid;
} pr_storage_view_t;
static inline pr_storage_view_t pr_storage_view(uint32_t total,bool flash_ok,uint32_t firmware,uint32_t config,
    const pdp_directory_t *profiles,bool persistent,const pr_wall_directory_t *walls){
    pr_storage_view_t v;memset(&v,0,sizeof v);v.total=total;
    if(!flash_ok||total!=PR_FLASH_BYTES||firmware>PR_APP_BYTES||config>PR_MIB)return v;
    v.valid=true;v.bytes[PR_ST_FIRMWARE]=firmware;v.bytes[PR_ST_SETTINGS]=config;
    if(profiles&&persistent){
        for(unsigned i=0;i<profiles->capacity&&i<PDP_MAX_PROFILES;++i){
            const pdp_entry_t *e=&profiles->entries[i];
            if(e->used&&e->view.len&&e->view.len<=PDP_MAX_BYTES){
                unsigned k=e->view.kind?PR_ST_ACTIVITIES:PR_ST_DEVICES;
                v.bytes[k]+=(uint32_t)e->view.len;
                if(e->view.kind)++v.activities;else ++v.devices;
            }else if(e->blocked||e->used)++v.profile_blocked;
            else ++v.profile_free;
        }
    }
    if(walls&&walls->available){
        for(unsigned i=0;i<PR_WALL_COUNT;++i){
            const pr_wall_entry_t *e=&walls->entries[i];
            if(e->used){++v.wallpapers;v.bytes[PR_ST_WALLPAPERS]+=PR_WALL_BYTES;}
            else if(e->blocked)++v.wall_blocked;
            else ++v.wall_free;
        }
    }
    for(unsigned i=0;i<PR_ST_RESERVED;++i)v.used+=v.bytes[i];
    v.bytes[PR_ST_AVAILABLE]=v.profile_free*PDP_MAX_BYTES+v.wall_free*PR_WALL_BYTES;
    if(v.used>total||v.bytes[PR_ST_AVAILABLE]>total-v.used){v.valid=false;return v;}
    v.bytes[PR_ST_RESERVED]=total-v.used-v.bytes[PR_ST_AVAILABLE];
    return v;
}
/* Cumulative boundaries avoid gaps and rounding drift in the segmented bar. */
static inline unsigned pr_storage_bar_end(const pr_storage_view_t *v,unsigned category,unsigned width){
    if(!v->valid||!v->total)return 0;
    uint32_t sum=0;for(unsigned i=0;i<=category&&i<PR_ST_COUNT;++i)sum+=v->bytes[i];
    return (unsigned)(((uint64_t)sum*width+v->total/2u)/v->total);
}
#define PR_STORAGE_TOP 65
#define PR_STORAGE_BOTTOM 282
#define PR_STORAGE_HEIGHT 420
static inline unsigned pr_storage_scroll_to(unsigned offset,int delta){
    int next=(int)offset+delta,limit=PR_STORAGE_HEIGHT-(PR_STORAGE_BOTTOM-PR_STORAGE_TOP);
    return (unsigned)(next<0?0:next>limit?limit:next);
}
#endif
