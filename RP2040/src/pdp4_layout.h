#ifndef PR_PDP4_LAYOUT_H
#define PR_PDP4_LAYOUT_H
/* PDP4 schema 4, revision 1. Validation only in r0.17.0.
 * A complete, unchanged PDP3 base image is followed by the layout sections.
 * Wire values are byte offsets, never native structs or host flash addresses.
 * See docs/PDP4-r1.md. No allocation and no persistent storage writes. */
#include "profile_logic.h"
#define PDP4_HEADER_BYTES 32u
#define PDP4_PAGE_BYTES 8u
#define PDP4_WIDGET_BYTES 32u
#define PDP4_ICON_BYTES 12u
#define PDP4_MAX_PAGES 8u
#define PDP4_MAX_WIDGETS 128u
#define PDP4_MAX_PAGE_WIDGETS 32u
#define PDP4_MAX_ICONS 16u
#define PDP4_MAX_LABEL_BYTES 6400u
#define PDP4_MAX_LABEL 47u
#define PDP4_MAX_PAGE_LABEL 31u
#define PDP4_GRID 8u
#define PDP4_COLS 30u
#define PDP4_ROWS 33u
#define PDP4_HEADER_PX 24u
#define PDP4_FOOTER_PX 32u
#define PDP4_MIN_TOUCH 5u
#define PDP4_MIN_ICON 16u
#define PDP4_MAX_ICON 48u
#define PDP4_BUILTIN_ICONS 12u
#define PDP4_CUSTOM_ICON 0x8000u
#define PDP4_NO_ACTION 0xffffu
#define PDP4_REPEAT 1u
enum {
    PDP4_BUTTON=1, PDP4_PAGE_LINK, PDP4_LABEL, PDP4_ICON, PDP4_SEPARATOR,
    PDP4_BATTERY, PDP4_CONNECTION, PDP4_ACTIVITY_START, PDP4_ACTIVITY_STOP,
    PDP4_TOUCHPAD
};
enum {PDP4_G_UP,PDP4_G_DOWN,PDP4_G_LEFT,PDP4_G_RIGHT,PDP4_G_TAP,PDP4_G_LONG,PDP4_G_COUNT};
typedef struct {
    const uint8_t *base,*pages,*widgets,*labels,*icons,*pixels;
    uint32_t base_bytes,pixel_bytes;
    uint16_t widget_count,label_bytes;
    uint8_t page_count,initial_page,icon_count;
} pdp4_view_t;

static inline bool pdp4_zero(const uint8_t *p,size_t n){
    for(size_t i=0;i<n;++i)if(p[i])return false;
    return true;
}
static inline bool pdp4_text(const pdp4_view_t *v,unsigned off,unsigned len,unsigned max){
    if(!len)return off==0;
    if(len>max||off>v->label_bytes||len>v->label_bytes-off)return false;
    bool visible=false;
    for(unsigned i=0;i<len;++i){
        unsigned c=v->labels[off+i];
        if(c<32||c>126)return false;
        if(c!=' ')visible=true;
    }
    return visible;
}
static inline bool pdp4_icon_valid(const pdp4_view_t *v,unsigned id){
    return id<=PDP4_BUILTIN_ICONS||(id>=PDP4_CUSTOM_ICON&&id-PDP4_CUSTOM_ICON<v->icon_count);
}
static inline bool pdp4_interactive(unsigned type){
    return type==PDP4_BUTTON||type==PDP4_PAGE_LINK||type==PDP4_ACTIVITY_START||
        type==PDP4_ACTIVITY_STOP||type==PDP4_TOUCHPAD;
}
static inline bool pdp4_overlaps(const uint8_t *a,const uint8_t *b){
    return a[2]<(unsigned)b[2]+b[4]&&b[2]<(unsigned)a[2]+a[4]&&
           a[3]<(unsigned)b[3]+b[5]&&b[3]<(unsigned)a[3]+a[5];
}
static inline bool pdp4_leaf(const pdp_view_t *base,unsigned index){
    return index<base->count&&prm_get16(base->blob+base->offsets[index]+26)!=PDP_ROUTE_MACRO;
}
static inline bool pdp4_widget_valid(const pdp4_view_t *v,const pdp_view_t *base,const uint8_t *w){
    unsigned type=w[0],flags=w[1],x=w[2],y=w[3],width=w[4],height=w[5];
    unsigned action=prm_get16(w+6),icon=prm_get16(w+8),font=w[16],len=w[17];
    if(type<PDP4_BUTTON||type>PDP4_TOUCHPAD||!width||!height||
       x>=PDP4_COLS||y>=PDP4_ROWS||width>PDP4_COLS-x||height>PDP4_ROWS-y||
       (pdp4_interactive(type)&&(width<PDP4_MIN_TOUCH||height<PDP4_MIN_TOUCH))||
       font>3||!pdp4_icon_valid(v,icon)||!pdp4_text(v,prm_get16(w+18),len,PDP4_MAX_LABEL))
        return false;
    if(type!=PDP4_TOUCHPAD&&!pdp4_zero(w+20,12))return false;
    if(type==PDP4_BUTTON){
        if(action>=base->count||(flags&~PDP4_REPEAT)||
           (flags&&!pdp4_leaf(base,action)))return false;
        return len||icon;
    }
    if(type==PDP4_TOUCHPAD){
        if(action!=PDP4_NO_ACTION||(flags&~PDP4_REPEAT)||!pdp4_zero(w+30,2))return false;
        bool mapped=false;
        for(unsigned i=0;i<PDP4_G_COUNT;++i){
            unsigned ref=w[20+i];
            if(ref==PDP_NO_KEY)continue;
            if(ref>=base->count||((flags&PDP4_REPEAT)&&i<PDP4_G_TAP&&!pdp4_leaf(base,ref)))return false;
            mapped=true;
        }
        unsigned threshold=w[26],repeat=w[27],hold=prm_get16(w+28);
        return mapped&&threshold>=8&&threshold<=64&&
            ((flags&PDP4_REPEAT)?(repeat>=8&&repeat<=64):repeat==0)&&hold>=300&&hold<=1500;
    }
    if(flags)return false;
    if(type==PDP4_PAGE_LINK)return action<v->page_count&&(len||icon);
    if(action!=PDP4_NO_ACTION)return false;
    if(type==PDP4_ACTIVITY_START||type==PDP4_ACTIVITY_STOP)return base->kind==1&&(len||icon);
    if(type==PDP4_LABEL)return len!=0;
    if(type==PDP4_ICON)return icon!=0;
    return true;
}
static inline bool pdp4_parse(const uint8_t *b,size_t n,pdp4_view_t *out){
    pdp4_view_t v={0};
    if(n<PDP4_HEADER_BYTES||n>PDP_MAX_BYTES||memcmp(b,"PDP4",4)||
       prm_get16(b+4)!=4||prm_get16(b+6)!=1||!pdp4_zero(b+19,1)||!pdp4_zero(b+24,8))return false;
    v.base_bytes=prm_get32(b+8);v.widget_count=prm_get16(b+12);
    v.page_count=b[14];v.initial_page=b[15];v.label_bytes=prm_get16(b+16);
    v.icon_count=b[18];v.pixel_bytes=prm_get32(b+20);
    if(v.base_bytes<PDP_HEADER_BYTES||v.base_bytes>n-PDP4_HEADER_BYTES||
       !v.page_count||v.page_count>PDP4_MAX_PAGES||v.initial_page>=v.page_count||
       v.widget_count>PDP4_MAX_WIDGETS||v.label_bytes>PDP4_MAX_LABEL_BYTES||
       v.icon_count>PDP4_MAX_ICONS)return false;
    size_t pos=PDP4_HEADER_BYTES;
    v.base=b+pos;pos+=v.base_bytes;
    /* Require an actual PDP3 base; do not weaken the legacy parser. */
    pdp_view_t base;
    if(memcmp(v.base,"PDP3",4)||!pdp_parse(v.base,v.base_bytes,&base))return false;
    size_t sections=(size_t)v.page_count*PDP4_PAGE_BYTES+(size_t)v.widget_count*PDP4_WIDGET_BYTES+
        v.label_bytes+(size_t)v.icon_count*PDP4_ICON_BYTES;
    if(sections>n-pos||v.pixel_bytes!=n-pos-sections)return false;
    v.pages=b+pos;pos+=(size_t)v.page_count*PDP4_PAGE_BYTES;
    v.widgets=b+pos;pos+=(size_t)v.widget_count*PDP4_WIDGET_BYTES;
    v.labels=b+pos;pos+=v.label_bytes;
    v.icons=b+pos;pos+=(size_t)v.icon_count*PDP4_ICON_BYTES;
    v.pixels=b+pos;
    /* RGB565 LE pixels, followed by an optional row-padded 1bpp opacity mask.
     * Require contiguous canonical assets; no aliases, gaps or trailing bytes. */
    size_t used=0;
    for(unsigned i=0;i<v.icon_count;++i){
        const uint8_t *a=v.icons+i*PDP4_ICON_BYTES;
        unsigned w=a[0],h=a[1],mask=a[2];
        if(w<PDP4_MIN_ICON||w>PDP4_MAX_ICON||h<PDP4_MIN_ICON||h>PDP4_MAX_ICON||
           mask>1||a[3]||prm_get32(a+4)!=used)return false;
        size_t pixels=2u*w*h,bytes=pixels+(mask?((w+7u)/8u)*h:0u);
        if(prm_get32(a+8)!=bytes||bytes>v.pixel_bytes-used)return false;
        if(mask&&(w&7u)){
            unsigned stride=(w+7u)/8u,pad=(1u<<(8u-(w&7u)))-1u;
            for(unsigned row=0;row<h;++row)
                if(v.pixels[used+pixels+row*stride+stride-1u]&pad)return false;
        }
        used+=bytes;
    }
    if(used!=v.pixel_bytes)return false;
    unsigned next=0;
    for(unsigned i=0;i<v.page_count;++i){
        const uint8_t *p=v.pages+i*PDP4_PAGE_BYTES;
        unsigned first=prm_get16(p),count=p[2];
        if(first!=next||count>PDP4_MAX_PAGE_WIDGETS||count>v.widget_count-next||
           p[3]||p[7]||!p[6]||!pdp4_text(&v,prm_get16(p+4),p[6],PDP4_MAX_PAGE_LABEL))return false;
        for(unsigned j=0;j<count;++j){
            const uint8_t *w=v.widgets+(first+j)*PDP4_WIDGET_BYTES;
            if(!pdp4_widget_valid(&v,&base,w))return false;
            if(pdp4_interactive(w[0]))for(unsigned k=0;k<j;++k){
                const uint8_t *previous=v.widgets+(first+k)*PDP4_WIDGET_BYTES;
                if(pdp4_interactive(previous[0])&&pdp4_overlaps(w,previous))return false;
            }
        }
        next+=count;
    }
    if(next!=v.widget_count)return false;
    *out=v;return true;
}
/* Installed views keep the complete envelope as the journal/readback object.
 * Commands retain their native PDP3 payloads; offsets are rebased once. */
static inline bool pdp_installed_parse(const uint8_t *b,size_t n,pdp_view_t *out){
    if(n<4||memcmp(b,"PDP4",4))return pdp_parse(b,n,out);
    pdp4_view_t layout;pdp_view_t v;
    if(!pdp4_parse(b,n,&layout)||!pdp_parse(layout.base,layout.base_bytes,&v))return false;
    for(unsigned i=0;i<v.count;++i)v.offsets[i]+=PDP4_HEADER_BYTES;
    v.blob=b;v.len=(uint32_t)n;v.crc=prm_crc32(b,n);v.version4=true;
    *out=v;return true;
}
static inline bool pdp_installed_rename(const pdp_view_t *old,const char *name,uint8_t *scratch,size_t cap,pdp_view_t *out){
    if(!old->version4)return pdp_rename_prepare(old,name,scratch,cap,out);
    size_t n=0;while(n<PDP_NAME_BYTES&&name[n])++n;
    if(!n||n>=PDP_NAME_BYTES||!old->blob||old->len>cap)return false;
    bool nonblank=false;
    for(size_t i=0;i<n;++i){unsigned c=(unsigned char)name[i];if(c<32||c>126)return false;if(c!=' ')nonblank=true;}
    if(!nonblank)return false;
    memcpy(scratch,old->blob,old->len);
    memset(scratch+PDP4_HEADER_BYTES+8,0,PDP_NAME_BYTES);
    memcpy(scratch+PDP4_HEADER_BYTES+8,name,n);
    return pdp_installed_parse(scratch,old->len,out);
}
_Static_assert(PDP4_COLS*PDP4_GRID==240u&&PDP4_ROWS*PDP4_GRID+PDP4_HEADER_PX+PDP4_FOOTER_PX==320u,"PDP4 canvas");
_Static_assert(PDP_MAX_BYTES+PDP_SLOT_HEADER<=PDP_SLOT_SIZE,"PDP4 storage ceiling");

/* Shared scratch. A validation transaction cannot use the legacy commit API. */
static inline uint16_t pdp4_validate_begin(pdp_upload_t *u,const uint8_t *b,size_t n,uint32_t now){
    if(n!=16||memcmp(b,"PDP4",4)||prm_get32(b+8)<PDP4_HEADER_BYTES+PDP_HEADER_BYTES)return PRM_BAD_ARGUMENT;
    return pdp_begin_mode(u,b,n,now,true);
}
static inline uint16_t pdp4_validate_finish(pdp_upload_t *u,const uint8_t *b,size_t n,uint8_t *out,size_t *extra){
    *extra=0;
    if(!u->active||!u->validation_only)return PRM_BAD_STATE;
    if(n!=4||prm_get32(b)!=u->token)return PRM_BAD_ARGUMENT;
    u->active=false;
    if(u->received!=u->total||prm_crc32(u->bytes,u->total)!=u->crc)return PRM_BAD_CRC;
    pdp4_view_t v;
    if(!pdp4_parse(u->bytes,u->total,&v))return PRM_BAD_ARGUMENT;
    prm_put32(out,u->total);prm_put32(out+4,u->crc);prm_put16(out+8,v.widget_count);
    out[10]=v.page_count;out[11]=v.icon_count;*extra=12;return PRM_OK;
}
static inline void pdp4_limits(uint8_t out[20]){
    memset(out,0,20);
    prm_put16(out,4);prm_put16(out+2,1);prm_put32(out+4,PDP_MAX_BYTES);
    out[8]=PDP4_GRID;out[9]=PDP4_COLS;out[10]=PDP4_ROWS;out[11]=PDP4_MIN_TOUCH;
    out[12]=PDP4_MAX_PAGES;out[13]=PDP4_MAX_PAGE_WIDGETS;prm_put16(out+14,PDP4_MAX_WIDGETS);
    out[16]=PDP4_MAX_ICONS;out[17]=PDP4_MAX_ICON;prm_put16(out+18,PDP4_MAX_LABEL_BYTES);
}
/* Shared implementation exercised directly by the PRM1 host tests. */
static inline uint16_t pdp4_rpc(pdp_upload_t *u,uint8_t op,const uint8_t *b,size_t n,uint32_t now,
                                bool busy,uint8_t *out,size_t *extra){
    *extra=0;pdp_expire(u,now);
    if(op==PRM_PDP4_LIMITS){
        if(n)return PRM_BAD_ARGUMENT;
        pdp4_limits(out);*extra=20;return PRM_OK;
    }
    if(op==PRM_PDP4_BEGIN)return busy?PRM_BUSY:pdp4_validate_begin(u,b,n,now);
    if(op<PRM_PDP4_CHUNK||op>PRM_PDP4_ABORT)return PRM_UNSUPPORTED;
    if(!u->active||!u->validation_only)return PRM_BAD_STATE;
    if(op==PRM_PDP4_ABORT){
        if(n!=4||prm_get32(b)!=u->token)return PRM_BAD_ARGUMENT;
        u->active=false;return PRM_OK;
    }
    if(op==PRM_PDP4_CHUNK){
        uint16_t r=pdp_chunk(u,b,n,now);
        if(r==PRM_OK){prm_put32(out,u->received);*extra=4;}
        return r;
    }
    return pdp4_validate_finish(u,b,n,out,extra);
}
/* A FINISH result grants candidate ownership only until shared scratch is reused.
 * The caller passes its retained validated pointer/length, never a host address. */
static inline uint16_t pdp4_install_candidate(const pdp_upload_t *u,const uint8_t *validated,uint32_t len,
                                               const uint8_t *b,size_t n,pdp_view_t *out){
    if(n!=8)return PRM_BAD_ARGUMENT;
    if(u->active||!u->validation_only||validated!=u->bytes||!len||len!=u->total||
       prm_get32(b)!=u->token||prm_get32(b+4)!=u->crc)return PRM_BAD_STATE;
    if(!pdp_installed_parse(validated,len,out)||!out->version4||out->crc!=u->crc)return PRM_BAD_ARGUMENT;
    return PRM_OK;
}
static inline bool pdp4_blocks_legacy_upload(const pdp_upload_t *u,uint8_t op){
    return u->active&&u->validation_only&&op>=PRM_BEGIN_UPLOAD&&op<=PRM_ABORT_UPLOAD;
}
#endif
