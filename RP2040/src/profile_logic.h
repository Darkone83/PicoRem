#ifndef PR_PROFILE_LOGIC_H
#define PR_PROFILE_LOGIC_H
#include "prm_usb.h"
/* Versioned, bounded profile image. No host-provided flash offsets. */
#define PDP_MAX_COMMANDS 128u
#define PDP_MAX_BYTES 36864u
#define PDP_NAME_BYTES 32u
#define PDP_LABEL_BYTES 24u
#define PDP_KEY_COUNT 15u
#define PDP_HEADER_BYTES 56u
#define PDP_RECORD_BYTES 28u
#define PDP_CHUNK_BYTES 1024u
#define PDP_NO_KEY 255u
#define PDP_MAX_PROFILES 24u
#define PDP_EXT_BYTES 32u
#define PDP_LAYOUT_BYTES 50u
#define PDP_STEP_BYTES 3u
#define PDP3_STEP_BYTES 11u
#define PDP_ROUTE_IR 0u
#define PDP_ROUTE_UDP 1u
#define PDP_ROUTE_BLE 2u
#define PDP_ROUTE_MACRO 3u
#define PDP_MACRO_MAX_STEPS 32u
#define PDP_UPLOAD_TIMEOUT 30000u
typedef struct {
    const uint8_t *blob;
    uint32_t len,crc,generation;
    uint16_t count;
    uint16_t offsets[PDP_MAX_COMMANDS]; /* <= 36864 */
    char name[PDP_NAME_BYTES];
    uint8_t keys[PDP_KEY_COUNT];
    uint8_t id[16],kind,layout_count,seq_count,nav[5],stop_count;
    bool custom,version2,version3,version4;
    const uint8_t *layout,*sequence,*stop_sequence;
} pdp_view_t;
static inline bool pdp_text(const uint8_t *p,size_t n) {
    bool ended=false;
    if(!p[0])return false;
    for(size_t i=0;i<n;++i){
        if(!p[i])ended=true;
        else if(ended || p[i]<32 || p[i]>126)return false;
    }
    return ended;
}
/* Typed records use the existing reserved word only in PDP3. UDP: IPv4/port LE/data.
 * BLE: identity address type + 6 little-endian bytes + characteristic handle LE + value. */
static inline bool pdp_route_valid(unsigned type,const uint8_t *p,size_t n){
    static ir_code_t code; /* Serialized profile validation on core 0. */
    if(type==PDP_ROUTE_IR)return prm_decode_tx(p,n,&code);
    if(type==PDP_ROUTE_UDP)return n>=7&&n<=128&&p[0]>0&&p[0]<224&&p[0]!=127&&prm_get16(p+4)!=0;
    if(type==PDP_ROUTE_BLE){
        if(n<10||n>29||p[0]>3||!prm_get16(p+7))return false;
        bool nonzero=false;for(unsigned i=1;i<7;++i)nonzero|=p[i]!=0;return nonzero;
    }
    return false;
}
static inline bool pdp_parse(const uint8_t *b,size_t n,pdp_view_t *out){
    pdp_view_t v={0};
    if(n<PDP_HEADER_BYTES||n>PDP_MAX_BYTES||b[55])return false;
    v.version3=!memcmp(b,"PDP3",4)&&prm_get16(b+4)==3;
    v.version2=v.version3||(!memcmp(b,"PDP2",4)&&prm_get16(b+4)==2);
    if(!v.version2&&(memcmp(b,"PDP1",4)||prm_get16(b+4)!=1))return false;
    memset(v.nav,PDP_NO_KEY,sizeof v.nav);
    uint16_t count=prm_get16(b+6);
    if(!count||count>PDP_MAX_COMMANDS||!pdp_text(b+8,PDP_NAME_BYTES))return false;
    memcpy(v.name,b+8,PDP_NAME_BYTES);
    memcpy(v.keys,b+40,PDP_KEY_COUNT);
    for(unsigned i=0;i<PDP_KEY_COUNT;++i)if(v.keys[i]!=PDP_NO_KEY&&v.keys[i]>=count)return false;
    size_t pos=PDP_HEADER_BYTES;bool has_macro=false;
    for(unsigned i=0;i<count;++i){
        if(n-pos<PDP_RECORD_BYTES||!pdp_text(b+pos,PDP_LABEL_BYTES))return false;
        size_t sz=prm_get16(b+pos+24);
        if(sz>n-pos-PDP_RECORD_BYTES)return false;
        unsigned type=prm_get16(b+pos+26);
        if(!v.version3&&type)return false;
        if(type==PDP_ROUTE_MACRO){
            const uint8_t *m=b+pos+PDP_RECORD_BYTES;
            if(sz<3||sz%3u||sz/3u>PDP_MACRO_MAX_STEPS)return false;
            for(size_t j=0;j<sz;j+=3u){
                /* References must be earlier leaf commands; no recursion or cycles. */
                if(m[j]>=i||prm_get16(m+j+1)>30000u||
                   prm_get16(b+v.offsets[m[j]]+26)==PDP_ROUTE_MACRO)return false;
            }
            has_macro=true;
        }else if(!pdp_route_valid(type,b+pos+PDP_RECORD_BYTES,sz))return false;
        v.offsets[i]=(uint16_t)pos;
        pos+=PDP_RECORD_BYTES+sz;
    }
    if(v.version2){
        if(n-pos<PDP_EXT_BYTES||memcmp(b+pos,v.version3?"PDX3":"PDX2",4))return false;
        const uint8_t *e=b+pos;
        memcpy(v.id,e+4,16);
        bool nonzero=false;for(unsigned j=0;j<16;++j)if(v.id[j])nonzero=true;
        v.kind=e[20];v.layout_count=e[21];v.seq_count=e[22];v.custom=(e[23]&1u)!=0;v.stop_count=v.version3?e[29]:0;
        if(!nonzero||v.kind>1||(has_macro&&!v.kind)||v.layout_count>64||v.seq_count>64||
           (!v.kind&&(v.seq_count||v.stop_count))||(!v.custom&&v.layout_count)||(e[23]&~1u)||(!v.version3&&e[29])||v.stop_count>64||e[30]||e[31])return false;
        memcpy(v.nav,e+24,5);
        for(unsigned j=0;j<5;++j)if(v.nav[j]!=PDP_NO_KEY&&v.nav[j]>=count)return false;
        pos+=PDP_EXT_BYTES;
        size_t stride=v.version3?PDP3_STEP_BYTES:PDP_STEP_BYTES;
        size_t l=(size_t)v.layout_count*PDP_LAYOUT_BYTES,q=((size_t)v.seq_count+v.stop_count)*stride;
        if(n-pos!=l+q)return false;
        v.layout=b+pos;v.sequence=b+pos+l;v.stop_sequence=v.sequence+v.seq_count*stride;
        for(unsigned j=0;j<v.layout_count;++j){
            const uint8_t *a=v.layout+j*PDP_LAYOUT_BYTES;
            if(a[0]>=count||a[1]||!pdp_text(a+2,48))return false;
        }
        for(unsigned j=0;j<(unsigned)v.seq_count+v.stop_count;++j){
            const uint8_t *a=v.sequence+j*stride;
            if(a[0]>=count||prm_get16(a+1)>30000u||prm_get16(b+v.offsets[a[0]]+26)==PDP_ROUTE_MACRO)return false;
        }
        pos+=l+q;
    }
    if(pos!=n)return false;
    v.blob=b;v.len=(uint32_t)n;v.crc=prm_crc32(b,n);v.count=count;
    *out=v;return true;
}
/* Copy into the existing inactive upload scratch. Only the fixed name
 * field changes; layout, ID, wire payloads and all activity steps are exact. */
static inline bool pdp_rename_prepare(const pdp_view_t *old,const char *name,uint8_t *scratch,size_t cap,pdp_view_t *out){
    size_t n=0;while(n<PDP_NAME_BYTES&&name[n])++n;
    if(!n||n>=PDP_NAME_BYTES||!old->blob||!old->version2||old->len>cap||old->len<PDP_HEADER_BYTES)return false;
    bool nonblank=false;
    for(size_t i=0;i<n;++i){unsigned char c=(unsigned char)name[i];if(c<32||c>126)return false;if(c!=' ')nonblank=true;}
    if(!nonblank)return false;
    memcpy(scratch,old->blob,old->len);memset(scratch+8,0,PDP_NAME_BYTES);memcpy(scratch+8,name,n);
    return pdp_parse(scratch,old->len,out);
}
static inline const char *pdp_label(const pdp_view_t *v,unsigned i){
    return v->blob&&i<v->count?(const char *)(v->blob+v->offsets[i]):"";
}
static inline unsigned pdp_route(const pdp_view_t *v,unsigned i,const uint8_t **payload,size_t *n){
    if(!v->blob||i>=v->count){*payload=NULL;*n=0;return 255;}
    const uint8_t *p=v->blob+v->offsets[i];*payload=p+PDP_RECORD_BYTES;*n=prm_get16(p+24);return prm_get16(p+26);
}
static inline bool pdp_code(const pdp_view_t *v,unsigned i,ir_code_t *code){
    if(!v->blob||i>=v->count)return false;
    const uint8_t *p=v->blob+v->offsets[i];
    return !prm_get16(p+26)&&prm_decode_tx(p+PDP_RECORD_BYTES,prm_get16(p+24),code);
}
typedef struct {
    pdp_view_t view;
    uint32_t generation;
    int8_t active;
    bool used,blocked;
} pdp_entry_t;
typedef struct {
    pdp_entry_t entries[PDP_MAX_PROFILES];
    uint8_t capacity,count,selected;
} pdp_directory_t;
/* Read only a committed profile, never a raw address, pending upload or
 * alternate journal side. Request: slot, generation, id, offset, length.
 * Generation and identity must still match for every chunk. */
static inline uint16_t pdp_read_chunk(const pdp_directory_t *d,const uint8_t *b,size_t n,uint8_t *out,size_t *extra){
    *extra=0;
    if(n!=27u||b[0]>=d->capacity)return PRM_BAD_ARGUMENT;
    const pdp_entry_t *e=&d->entries[b[0]];
    if(!e->used||!e->view.blob||e->generation!=prm_get32(b+1)||memcmp(e->view.id,b+5,16))return PRM_BAD_STATE;
    uint32_t off=prm_get32(b+21);uint16_t len=prm_get16(b+25);
    if(!len||len>PDP_CHUNK_BYTES||off>e->view.len||len>e->view.len-off)return PRM_BAD_ARGUMENT;
    memcpy(out,e->view.blob+off,len);*extra=len;return PRM_OK;
}
static inline unsigned pdp_layout_index(const pdp_view_t *v,unsigned i){return v->layout[i*PDP_LAYOUT_BYTES];}
static inline const char *pdp_layout_label(const pdp_view_t *v,unsigned i){return (const char *)(v->layout+i*PDP_LAYOUT_BYTES+2);}
static inline const uint8_t *pdp_step(const pdp_view_t *v,bool stopping,unsigned i){return (stopping?v->stop_sequence:v->sequence)+i*(v->version3?PDP3_STEP_BYTES:PDP_STEP_BYTES);}
static inline unsigned pdp_step_index(const pdp_view_t *v,unsigned i){return pdp_step(v,false,i)[0];}
static inline unsigned pdp_step_delay(const pdp_view_t *v,unsigned i){return prm_get16(pdp_step(v,false,i)+1);}
static inline const uint8_t *pdp_step_tag(const pdp_view_t *v,bool stop,unsigned i){return v->version3?pdp_step(v,stop,i)+3:NULL;}
static inline bool pdp_tag_present(const uint8_t *tag){if(!tag)return false;for(unsigned i=0;i<8;i++)if(tag[i])return true;return false;}
static inline bool pdp_has_tag(const pdp_view_t *v,bool stop,const uint8_t *tag){
    if(!pdp_tag_present(tag)||!v->version3)return false;
    for(unsigned i=0;i<(stop?v->stop_count:v->seq_count);i++)if(!memcmp(pdp_step_tag(v,stop,i),tag,8))return true;
    return false;
}
/* Tests and storage share exact commit-header validation. */
#define PDP_SLOT_SIZE 65536u
#define PDP_SLOT_HEADER 256u
#define PDP_SLOT0 0xCE0000u
#define PDP_SLOT1 0xCF0000u
#define PDP_SLOT_END (PDP_SLOT1+PDP_SLOT_SIZE)
static inline bool pdp_slot_decode(const uint8_t *s,pdp_view_t *out) {
    if(memcmp(s,"PRPF",4)||prm_get32(s+16)!=prm_crc32(s,16))return false;
    uint32_t seq=prm_get32(s+4),n=prm_get32(s+8),crc=prm_get32(s+12);
    if(!seq||n>PDP_MAX_BYTES||n<PDP_HEADER_BYTES||prm_crc32(s+PDP_SLOT_HEADER,n)!=crc)return false;
    if(!pdp_parse(s+PDP_SLOT_HEADER,n,out))return false;
    out->generation=seq;return true;
}
static inline void pdp_slot_header(uint8_t *h,uint32_t seq,uint32_t n,uint32_t crc){
    memset(h,0xff,PDP_SLOT_HEADER);memcpy(h,"PRPF",4);
    prm_put32(h+4,seq);prm_put32(h+8,n);prm_put32(h+12,crc);
    prm_put32(h+16,prm_crc32(h,16));
}
static inline bool pdp_seq_newer(uint32_t a,uint32_t b){
    return a!=b&&(uint32_t)(a-b)<0x80000000u;
}
typedef struct {
    uint8_t bytes[PDP_MAX_BYTES];
    uint32_t total,received,crc,token,last_ms;
    bool active,validation_only;
} pdp_upload_t;
static inline void pdp_expire(pdp_upload_t *u,uint32_t now){
    if(u->active&&(uint32_t)(now-u->last_ms)>=PDP_UPLOAD_TIMEOUT)u->active=false;
}
static inline uint16_t pdp_begin_mode(pdp_upload_t *u,const uint8_t *b,size_t n,uint32_t now,bool validation){
    if(n!=16)return PRM_BAD_ARGUMENT;
    if(validation?memcmp(b,"PDP4",4)!=0:
       (memcmp(b,"PDP1",4)&&memcmp(b,"PDP2",4)&&memcmp(b,"PDP3",4)))return PRM_BAD_ARGUMENT;
    uint32_t token=prm_get32(b+4),len=prm_get32(b+8),crc=prm_get32(b+12);
    if(!token||len<PDP_HEADER_BYTES||len>PDP_MAX_BYTES)return PRM_BAD_ARGUMENT;
    if(u->active)return PRM_BUSY;
    u->token=token;u->total=len;u->crc=crc;u->received=0;u->last_ms=now;u->validation_only=validation;u->active=true;
    return PRM_OK;
}
static inline uint16_t pdp_begin(pdp_upload_t *u,const uint8_t *b,size_t n,uint32_t now){
    return pdp_begin_mode(u,b,n,now,false);
}
static inline uint16_t pdp_chunk(pdp_upload_t *u,const uint8_t *b,size_t n,uint32_t now){
    if(!u->active)return PRM_BAD_STATE;
    if(n<=8||n>8+PDP_CHUNK_BYTES||prm_get32(b)!=u->token)return PRM_BAD_ARGUMENT;
    uint32_t off=prm_get32(b+4);
    if(off!=u->received||n-8>u->total-u->received)return PRM_BAD_ARGUMENT;
    memcpy(u->bytes+off,b+8,n-8);u->received+=(uint32_t)(n-8);u->last_ms=now;return PRM_OK;
}
static inline uint16_t pdp_finish(pdp_upload_t *u,const uint8_t *b,size_t n,pdp_view_t *v){
    if(!u->active||u->validation_only)return PRM_BAD_STATE;
    if(n!=4||prm_get32(b)!=u->token)return PRM_BAD_ARGUMENT;
    u->active=false;
    if(u->received!=u->total||prm_crc32(u->bytes,u->total)!=u->crc)return PRM_BAD_CRC;
    if(!pdp_parse(u->bytes,u->total,v))return PRM_BAD_ARGUMENT;
    return PRM_OK;
}
#endif
