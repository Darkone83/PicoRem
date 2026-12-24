#ifndef PR_HID_PROFILE_H
#define PR_HID_PROFILE_H
#include <stdio.h>
#include "pdp4_layout.h"
/* Explicit on-remote fallback before Studio gains HID editing.
 * Deterministic per-bond ID; caller must select rather than overwrite
 * an existing profile with this ID. No new persistent storage format. */
static inline void pr_hid_profile_id(uint8_t id[16],const uint8_t peer[7]){
    memcpy(id,"PRHID\x01\x00\x00\x00",9);
    id[9]=peer[0]&1u;memcpy(id+10,peer+1,6);
}
enum {H_UP,H_DOWN,H_LEFT,H_RIGHT,H_SELECT,H_BACK,H_PLAY,H_MUTE,H_HOME,H_PREV,H_NEXT,
      H_VOL_UP,H_VOL_DOWN,H_CH_UP,H_CH_DOWN,H_1,H_2,H_3,H_4,H_5,H_6,H_7,H_8,H_9,H_0,H_COUNT};
_Static_assert(PDP4_HEADER_BYTES+PDP_HEADER_BYTES+H_COUNT*(PDP_RECORD_BYTES+16u)+PDP_EXT_BYTES+PDP4_PAGE_BYTES+7u*PDP4_WIDGET_BYTES+128u<=2048u,"HID builder scratch bound");
typedef struct {const char *label;uint8_t report;uint16_t usage;} pr_hid_default_t;
static const pr_hid_default_t pr_hid_defaults[H_COUNT]={
    {"Up",0,0x52},{"Down",0,0x51},{"Left",0,0x50},{"Right",0,0x4f},{"Select",0,0x28},
    {"Back",0,0x29},{"Play/Pause",1,0xcd},{"Mute",1,0xe2},{"Home",1,0x223},
    {"Previous",1,0xb6},{"Next",1,0xb5},{"Volume +",1,0xe9},{"Volume -",1,0xea},
    {"Channel +",1,0x9c},{"Channel -",1,0x9d},
    {"1",0,0x1e},{"2",0,0x1f},{"3",0,0x20},{"4",0,0x21},{"5",0,0x22},{"6",0,0x23},
    {"7",0,0x24},{"8",0,0x25},{"9",0,0x26},{"0",0,0x27}
};
static inline void pr_hid_widget(uint8_t *w,unsigned kind,unsigned x,unsigned y,unsigned width,unsigned height,unsigned action){
    w[0]=(uint8_t)kind;w[2]=(uint8_t)x;w[3]=(uint8_t)y;w[4]=(uint8_t)width;w[5]=(uint8_t)height;
    prm_put16(w+6,(uint16_t)action);prm_put16(w+10,0x2126);prm_put16(w+12,0xef5f);prm_put16(w+14,0x94df);w[16]=1;
}
static inline bool pr_hid_profile_build(uint8_t *b,size_t cap,const uint8_t peer[7],pdp_view_t *out){
    /* All sections bounded by a small fixed maximum; reuse upload scratch. */
    if(cap<2048u||peer[0]>3)return false;
    memset(b,0,2048u);memcpy(b,"PDP4",4);prm_put16(b+4,4);prm_put16(b+6,1);
    uint8_t *base=b+PDP4_HEADER_BYTES;memcpy(base,"PDP3",4);prm_put16(base+4,3);prm_put16(base+6,H_COUNT);
    (void)snprintf((char *)base+8,PDP_NAME_BYTES,"BLE %02X:%02X:%02X",peer[3],peer[2],peer[1]);
    const uint8_t keys[PDP_KEY_COUNT]={H_1,H_2,H_3,PDP_NO_KEY,H_4,H_5,H_6,H_VOL_UP,H_7,H_8,H_9,H_VOL_DOWN,H_CH_UP,H_0,H_CH_DOWN};
    memcpy(base+40,keys,sizeof keys);
    size_t pos=PDP_HEADER_BYTES;
    for(unsigned i=0;i<H_COUNT;++i){
        const pr_hid_default_t *d=&pr_hid_defaults[i];uint8_t *r=base+pos;
        memcpy(r,d->label,strlen(d->label));unsigned n=d->report?10u:16u;
        prm_put16(r+24,(uint16_t)n);prm_put16(r+26,PDP_ROUTE_HID);
        uint8_t *p=r+PDP_RECORD_BYTES;memcpy(p,peer,7);p[0]&=1u;p[7]=d->report;
        if(d->report)prm_put16(p+8,d->usage);else p[10]=(uint8_t)d->usage;
        pos+=PDP_RECORD_BYTES+n;
    }
    uint8_t *e=base+pos;memcpy(e,"PDX3",4);pr_hid_profile_id(e+4,peer);memset(e+24,PDP_NO_KEY,5);pos+=PDP_EXT_BYTES;
    prm_put32(b+8,(uint32_t)pos);prm_put16(b+12,7);b[14]=1;
    uint8_t *page=base+pos;page[2]=7;page[6]=6;
    uint8_t *widgets=page+PDP4_PAGE_BYTES,*labels=widgets+7u*PDP4_WIDGET_BYTES;
    memcpy(labels,"Remote",6);size_t at=6;
    uint8_t *w=widgets;pr_hid_widget(w,PDP4_TOUCHPAD,0,0,30,20,PDP4_NO_ACTION);w[1]=PDP4_REPEAT;
    w[20]=H_UP;w[21]=H_DOWN;w[22]=H_LEFT;w[23]=H_RIGHT;w[24]=H_SELECT;w[25]=PDP_NO_KEY;
    w[26]=16;w[27]=24;prm_put16(w+28,500);w[17]=8;prm_put16(w+18,(uint16_t)at);memcpy(labels+at,"Touchpad",8);at+=8;
    const uint8_t buttons[]={H_BACK,H_PLAY,H_MUTE,H_HOME,H_PREV,H_NEXT};
    for(unsigned i=0;i<6;++i){
        const char *label=pr_hid_defaults[buttons[i]].label;size_t n=strlen(label);
        w=widgets+(i+1u)*PDP4_WIDGET_BYTES;pr_hid_widget(w,PDP4_BUTTON,(i%3u)*10u,21u+(i/3u)*6u,10,5,buttons[i]);
        if(i==1){label="Play";n=4;}if(i==4){label="Prev";n=4;}
        w[17]=(uint8_t)n;prm_put16(w+18,(uint16_t)at);memcpy(labels+at,label,n);at+=n;
    }
    prm_put16(b+16,(uint16_t)at);size_t total=(size_t)(labels-b)+at;
    return pdp_installed_parse(b,total,out);
}
#endif
