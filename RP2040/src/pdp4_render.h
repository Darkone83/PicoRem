#ifndef PR_PDP4_RENDER_H
#define PR_PDP4_RENDER_H
#include "pdp4_layout.h"
/* Geometry and hit testing consume a validated, immutable view only. */
typedef struct {unsigned x,y,w,h;} pdp4_rect_t;
enum {PDP4_HIT_NONE=-1,PDP4_HIT_EXIT=-2,PDP4_HIT_PREV=-3,PDP4_HIT_NEXT=-4,PDP4_HIT_ALL=-5,PDP4_HIT_SELECTOR=-6};
static inline pdp4_rect_t pdp4_rect(const uint8_t *w){
    return (pdp4_rect_t){w[2]*PDP4_GRID,PDP4_HEADER_PX+w[3]*PDP4_GRID,w[4]*PDP4_GRID,w[5]*PDP4_GRID};
}
static inline const uint8_t *pdp4_page(const pdp4_view_t *v,unsigned page){
    return page<v->page_count?v->pages+page*PDP4_PAGE_BYTES:NULL;
}
static inline const uint8_t *pdp4_widget(const pdp4_view_t *v,unsigned i){
    return i<v->widget_count?v->widgets+i*PDP4_WIDGET_BYTES:NULL;
}
static inline int pdp4_hit(const pdp4_view_t *v,unsigned page,unsigned x,unsigned y){
    const uint8_t *p=pdp4_page(v,page);
    if(!p||x>=240u||y>=320u||y<PDP4_HEADER_PX)return PDP4_HIT_NONE;
    if(y>=320u-PDP4_FOOTER_PX){
        if(x<80u)return PDP4_HIT_EXIT;
        if(x<160u)return page?PDP4_HIT_PREV:PDP4_HIT_NONE;
        return page+1u<v->page_count?PDP4_HIT_NEXT:PDP4_HIT_NONE;
    }
    unsigned first=prm_get16(p);
    for(unsigned i=0;i<p[2];++i){
        const uint8_t *w=pdp4_widget(v,first+i);
        pdp4_rect_t r=pdp4_rect(w);
        if(pdp4_interactive(w[0])&&x>=r.x&&x<r.x+r.w&&y>=r.y&&y<r.y+r.h)return (int)(first+i);
    }
    return PDP4_HIT_NONE;
}
/* Validated custom descriptor; explicit little-endian reads, row-padded mask. */
static inline uint16_t pdp4_icon_pixel(const pdp4_view_t *v,unsigned index,unsigned x,unsigned y,uint16_t bg){
    if(index>=v->icon_count)return bg;
    const uint8_t *a=v->icons+index*PDP4_ICON_BYTES;
    unsigned w=a[0],h=a[1];
    if(x>=w||y>=h)return bg;
    const uint8_t *p=v->pixels+prm_get32(a+4);
    if(a[2]&&!(p[2u*w*h+y*((w+7u)/8u)+x/8u]&(0x80u>>(x%8u))))return bg;
    return prm_get16(p+2u*(y*w+x));
}
#endif
