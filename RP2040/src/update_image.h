#ifndef PR_UPDATE_IMAGE_H
#define PR_UPDATE_IMAGE_H
#include "prm_usb.h"
#include "wallpaper_format.h"
#include "flash_layout.h"
/* The gap after eight dual-copy wallpaper slots. Never touch IRDB, learned,
 * CONFIG, the application or wallpaper slots during a network upload. */
#define PR_UPDATE_STAGE 0x480000u
#define PR_UPDATE_DATA (PR_UPDATE_STAGE+4096u)
#define PR_UPDATE_END 0x600000u
#define PR_UPDATE_MAX (PR_UPDATE_END-PR_UPDATE_DATA)
#define PR_UPDATE_HEADER 64u
#define PR_UPDATE_CHUNK 4096u
#define PR_UPDATE_IDLE_MS 120000u
#define PR_UPDATE_WINDOW_MS 1200000u
#define PR_UPDATE_DRAIN_MS 30000u
#define PR_UPDATE_LAYOUT 1u
#define PR_UPDATE_BOARD 1u
#define PR_UPDATE_BASE 0x10000000u
_Static_assert(PR_UPDATE_STAGE>=PR_WALL_END&&PR_UPDATE_END<=0x600000u,"Update staging collision");
_Static_assert(PR_UPDATE_MAX<=PR_APP_BYTES,"Update would exceed program partition");
enum {PR_UPDATE_IDLE,PR_UPDATE_ARMED,PR_UPDATE_RECEIVING,PR_UPDATE_READY,PR_UPDATE_FAILED};
typedef struct {uint32_t size,crc;} pr_update_image_t;
typedef struct {
    uint8_t state;uint32_t token,started,last,received,last_offset,last_n,crc;
    pr_update_image_t image;const char *error;
} pr_update_t;
typedef struct {
    const uint8_t *bytes;
    bool (*prepare)(void);
    bool (*write)(uint32_t,const uint8_t*,size_t);
} pr_update_storage_t;
typedef struct {uint8_t magic[16];uint32_t board,layout,max,stage;} pr_update_identity_t;
/* A volatile read from main retains the marker through section GC. */
static const pr_update_identity_t pr_update_identity __attribute__((used))={
    "PICOREM-IMAGE-V1",PR_UPDATE_BOARD,PR_UPDATE_LAYOUT,PR_UPDATE_MAX,PR_UPDATE_DATA
};
_Static_assert(sizeof(pr_update_identity_t)==32,"Update identity size");
static inline bool pr_update_identity_retained(void){return ((const volatile pr_update_identity_t *)&pr_update_identity)->board==PR_UPDATE_BOARD;}
static inline uint32_t pr_update_boot_crc(const uint8_t *p){
    uint32_t s=0xffffffffu;
    for(unsigned i=0;i<252;i++){s^=(uint32_t)p[i]<<24;for(unsigned j=0;j<8;j++)s=(s<<1)^(0x04c11db7u&(0u-(s>>31)));}
    return s;
}
static inline uint32_t pr_update_crc_step(uint32_t s,const uint8_t *p,size_t n){
    for(size_t i=0;i<n;i++){s^=p[i];for(unsigned j=0;j<8;j++)s=(s>>1)^(0xedb88320u&(0u-(s&1u)));}return s;
}
static inline const char *pr_update_header(const uint8_t *p,size_t n,pr_update_image_t *i){
    if(n!=PR_UPDATE_HEADER||memcmp(p,"PICOREM1",8)||prm_get32(p+8)!=1u||prm_get32(p+12)!=PR_UPDATE_BOARD||
        prm_get32(p+16)!=PR_UPDATE_LAYOUT||prm_get32(p+28)!=PR_UPDATE_BASE)return "incompatible_package";
    for(unsigned j=36;j<64;j++)if(p[j])return "reserved_header";
    uint8_t b[64];memcpy(b,p,64);memset(b+32,0,4);
    if(prm_get32(p+32)!=prm_crc32(b,64))return "header_crc";
    uint32_t size=prm_get32(p+20);if(size<512u||size>PR_UPDATE_MAX)return "image_size";
    *i=(pr_update_image_t){size,prm_get32(p+24)};return NULL;
}
static inline const char *pr_update_validate(const uint8_t *p,const pr_update_image_t *i,bool crc){
    if(!p||i->size<512u||i->size>PR_UPDATE_MAX)return "image_size";
    if(crc&&prm_crc32(p,i->size)!=i->crc)return "image_crc";
    if(pr_update_boot_crc(p)!=prm_get32(p+252))return "boot2_crc";
    uint32_t sp=prm_get32(p+256),reset=prm_get32(p+260);
    if((sp&7u)||sp<=0x20000000u||sp>0x20042000u)return "stack";
    if(!(reset&1u)||(reset&~1u)<PR_UPDATE_BASE+264u||(reset&~1u)>=PR_UPDATE_BASE+i->size)return "reset_vector";
    for(uint32_t off=264;off+32<=i->size;off++)if(p[off]=='P'&&!memcmp(p+off,"PICOREM-IMAGE-V1",16)&&
        prm_get32(p+off+16)==PR_UPDATE_BOARD&&prm_get32(p+off+20)==PR_UPDATE_LAYOUT&&
        prm_get32(p+off+24)==PR_UPDATE_MAX&&prm_get32(p+off+28)==PR_UPDATE_DATA)return NULL;
    return "firmware_identity";
}
static inline const char *pr_update_name(unsigned state){
    static const char *const names[]={"idle","armed","receiving","ready","failed"};return names[state<=PR_UPDATE_FAILED?state:PR_UPDATE_FAILED];
}
static inline bool pr_update_active(const pr_update_t *u){return u->state>=PR_UPDATE_ARMED&&u->state<=PR_UPDATE_READY;}
static inline void pr_update_cancel(pr_update_t *u){memset(u,0,sizeof *u);}
static inline void pr_update_arm(pr_update_t *u,uint32_t token,uint32_t now){*u=(pr_update_t){.state=PR_UPDATE_ARMED,.token=token,.started=now,.last=now};}
static inline const char *pr_update_fail(pr_update_t *u,const char *error){u->state=PR_UPDATE_FAILED;u->token=0;u->error=error;return error;}
static inline bool pr_update_expire(pr_update_t *u,uint32_t now){
    if(pr_update_active(u)&&((uint32_t)(now-u->started)>=PR_UPDATE_WINDOW_MS||(uint32_t)(now-u->last)>=PR_UPDATE_IDLE_MS)){pr_update_fail(u,"expired");return true;}return false;
}
/* The verified image no longer depends on Wi-Fi. An interrupted upload
 * can resume after the existing LAN recovery, within its original limits.
 * External power is required continuously, including local confirmation. */
static inline bool pr_update_check_session(pr_update_t *u,bool powered,bool terminal_network_failure,uint32_t now){
    if(!pr_update_active(u))return false;
    if(!powered){pr_update_fail(u,"usb_power_lost");return true;}
    if(terminal_network_failure&&u->state!=PR_UPDATE_READY){pr_update_fail(u,"wifi_unavailable");return true;}
    return pr_update_expire(u,now);
}
static inline const char *pr_update_begin(pr_update_t *u,const pr_update_storage_t *s,uint32_t token,const uint8_t *p,size_t n,uint32_t now){
    if(!token||token!=u->token||!pr_update_active(u))return "not_armed";
    pr_update_image_t i;const char *e=pr_update_header(p,n,&i);if(e)return e;
    /* A response can be lost after we accept begin. An identical package
       is an idempotent retry; another image requires local re-arming. */
    if(u->state!=PR_UPDATE_ARMED){
        if(i.size!=u->image.size||i.crc!=u->image.crc)return "different_package";
        u->last=now;return NULL;
    }
    if(!s->prepare||!s->prepare())return pr_update_fail(u,"staging_unavailable");
    u->image=i;u->state=PR_UPDATE_RECEIVING;u->crc=0xffffffffu;u->received=0;u->last=now;return NULL;
}
static inline const char *pr_update_chunk(pr_update_t *u,const pr_update_storage_t *s,uint32_t token,uint32_t offset,const uint8_t *p,size_t n,uint32_t now){
    if(!token||token!=u->token||u->state!=PR_UPDATE_RECEIVING)return "wrong_session";
    if(!n||n>PR_UPDATE_CHUNK||offset>u->image.size||n>u->image.size-offset||(offset%256u)||((n%256u)&&offset+n!=u->image.size))return "chunk_bounds";
    if(!s->bytes)return pr_update_fail(u,"staging_unavailable");
    if(u->last_n&&offset==u->last_offset&&n==u->last_n&&u->received==offset+n&&!memcmp(s->bytes+offset,p,n)){u->last=now;return NULL;}
    if(offset!=u->received)return "chunk_offset";
    if(!s->write||!s->bytes||!s->write(offset,p,n)||memcmp(s->bytes+offset,p,n))return pr_update_fail(u,"staging_write");
    u->crc=pr_update_crc_step(u->crc,p,n);u->received+=(uint32_t)n;u->last_offset=offset;u->last_n=(uint32_t)n;u->last=now;return NULL;
}
static inline const char *pr_update_finish(pr_update_t *u,const pr_update_storage_t *s,uint32_t token,uint32_t now){
    if(!token||token!=u->token||(u->state!=PR_UPDATE_RECEIVING&&u->state!=PR_UPDATE_READY))return "wrong_session";
    if(u->state==PR_UPDATE_READY){u->last=now;return NULL;}
    if(u->received!=u->image.size)return "incomplete";
    if((u->crc^0xffffffffu)!=u->image.crc)return pr_update_fail(u,"image_crc");
    const char *e=pr_update_validate(s->bytes,&u->image,true);if(e)return pr_update_fail(u,e);
    u->state=PR_UPDATE_READY;u->last=now;return NULL;
}
/* Dedicated OTA mailbox owned by core 0. HTTP queues work and returns
 * before flash operations: the client polls for the committed offset.
 * A single bounded job also makes a lost HTTP ACK non-destructive. */
enum {PR_UPDATE_JOB_NONE,PR_UPDATE_JOB_BEGIN,PR_UPDATE_JOB_CHUNK,PR_UPDATE_JOB_FINISH};
typedef struct {
    uint8_t kind;
    uint32_t token,offset;
    size_t n;
    const char *error;
    uint8_t bytes[PR_UPDATE_CHUNK];
} pr_update_job_t;
static inline void pr_update_job_clear(pr_update_job_t *j){j->kind=0;j->error=NULL;}
static inline const char *pr_update_job_queue(pr_update_job_t *j,uint8_t kind,uint32_t token,uint32_t offset,const uint8_t *p,size_t n){
    if(j->kind)return "update_busy";
    if(n>sizeof j->bytes||(n&&!p))return "chunk_bounds";
    if((kind==PR_UPDATE_JOB_BEGIN&&n!=PR_UPDATE_HEADER)||(kind==PR_UPDATE_JOB_CHUNK&&!n)||(kind==PR_UPDATE_JOB_FINISH&&n)||
       kind<PR_UPDATE_JOB_BEGIN||kind>PR_UPDATE_JOB_FINISH)return "invalid_operation";
    j->token=token;j->offset=offset;j->n=n;j->error=NULL;
    if(n)memcpy(j->bytes,p,n);
    j->kind=kind;return NULL;
}
static inline bool pr_update_job_run(pr_update_job_t *j,pr_update_t *u,const pr_update_storage_t *s,uint32_t now){
    if(!j->kind)return false;
    if(j->kind==PR_UPDATE_JOB_BEGIN)j->error=pr_update_begin(u,s,j->token,j->bytes,j->n,now);
    else if(j->kind==PR_UPDATE_JOB_CHUNK)j->error=pr_update_chunk(u,s,j->token,j->offset,j->bytes,j->n,now);
    else if(j->kind==PR_UPDATE_JOB_FINISH)j->error=pr_update_finish(u,s,j->token,now);
    j->kind=0;return true;
}
#endif
