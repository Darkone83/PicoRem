#ifndef PR_SETTINGS_RECORD_H
#define PR_SETTINGS_RECORD_H
/* Backward compatible with RC1 PWR1 and the unchanged 16-byte PRM1 policy.
 * Optional UI01/UI02 extension is in the same journal page, independently checked
 * and bound to the policy generation. No new erase sectors / partitions. */
#include "power_policy.h"
#include "ui_preferences.h"
#include "prm_usb.h"
#include "wifi_session.h"
#define PR_CFG_UI_BYTES 40u
#define PR_CFG_SEL_BYTES 64u
#define PR_CFG_CPU_BYTES 76u
#define PR_CFG_RECORD_BYTES 88u
#define PR_CFG_NET_START 88u
#define PR_CFG_NET_END 200u
#define PR_CFG_ROT_START PR_CFG_NET_END
#define PR_CFG_ROT_END 216u
_Static_assert(PR_CFG_ROT_END<=256u,"Rotation extension fits in existing flash page");
_Static_assert(PR_CFG_NET_END<=256u,"Network journal fits in one flash page");
static inline void pr_policy_pack(uint8_t *b,const pr_power_policy_t *p){
    b[0]=p->brightness;b[1]=b[2]=b[3]=0;
    prm_put32(b+4,p->dim_s);prm_put32(b+8,p->sleep_s);prm_put32(b+12,p->idle_s);
}
static inline bool pr_policy_unpack(const uint8_t *b,pr_power_policy_t *p){
    if(b[1]||b[2]||b[3])return false;
    *p=(pr_power_policy_t){.brightness=b[0],.dim_s=prm_get32(b+4),.sleep_s=prm_get32(b+8),.idle_s=prm_get32(b+12)};
    return pr_policy_valid(p);
}
static inline void pr_cfg_pack(uint8_t *b,const pr_power_policy_t *p,const pr_ui_preferences_t *ui,uint32_t generation){
    memcpy(b,"PWR1",4);prm_put32(b+4,generation);
    pr_policy_pack(b+8,p);prm_put32(b+24,prm_crc32(b,24));
    memcpy(b+28,"UI02",4);b[32]=ui->theme;b[33]=ui->startup_animation;b[34]=ui->battery_fitted;b[35]=ui->wallpaper;
    prm_put32(b+36,prm_crc32(b,36));
    memset(b+40,0xff,24);
    if(ui->active_known){
        memcpy(b+40,"SEL1",4);memcpy(b+44,ui->active_id,16);
        prm_put32(b+60,prm_crc32(b,60));
    }
    memset(b+64,0xff,12);
    if(ui->cpu_fixed){
        memcpy(b+64,"CPU1",4);b[68]=1;b[69]=b[70]=b[71]=0;
        prm_put32(b+72,prm_crc32(b,72));
    }
    memset(b+PR_CFG_CPU_BYTES,0xff,12);
    if(ui->battery_gain_permille){
        memcpy(b+76,"CAL1",4);prm_put16(b+80,ui->battery_gain_permille);b[82]=b[83]=0;
        prm_put32(b+84,prm_crc32(b,84));
    }
}
static inline bool pr_cfg_read(const uint8_t *b,pr_power_policy_t *p,pr_ui_preferences_t *ui,uint32_t *generation){
    if(memcmp(b,"PWR1",4)||prm_get32(b+24)!=prm_crc32(b,24)||!prm_get32(b+4))return false;
    if(!pr_policy_unpack(b+8,p))return false;
    *generation=prm_get32(b+4);*ui=pr_ui_defaults();
    bool erased=true;
    for(unsigned i=28;i<PR_CFG_UI_BYTES;++i)if(b[i]!=0xffu)erased=false;
    if(erased)return true; /* RC1 record; migrate on next explicit save */
    bool legacy=!memcmp(b+28,"UI01",4);
    if((!legacy&&memcmp(b+28,"UI02",4))||prm_get32(b+36)!=prm_crc32(b,36)||b[33]>1u||b[34]>1u||(legacy&&b[35]))return false;
    *ui=(pr_ui_preferences_t){.theme=b[32],.wallpaper=legacy?PR_WALL_NONE:b[35],.startup_animation=b[33]!=0,.battery_fitted=b[34]!=0};
    if(!pr_ui_valid(ui))return false;
    bool selection_erased=true;
    for(unsigned i=40;i<PR_CFG_SEL_BYTES;++i)if(b[i]!=0xffu)selection_erased=false;
    if(!selection_erased){
        if(memcmp(b+40,"SEL1",4)||prm_get32(b+60)!=prm_crc32(b,60))return false;
        ui->active_known=true;memcpy(ui->active_id,b+44,16);
    }
    bool cpu_erased=true;
    for(unsigned i=64;i<PR_CFG_CPU_BYTES;++i)if(b[i]!=0xffu)cpu_erased=false;
    if(!cpu_erased){
        if(memcmp(b+64,"CPU1",4)||b[68]!=1||b[69]||b[70]||b[71]||prm_get32(b+72)!=prm_crc32(b,72))return false;
        ui->cpu_fixed=true;
    }
    bool cal_erased=true;
    for(unsigned i=PR_CFG_CPU_BYTES;i<PR_CFG_RECORD_BYTES;++i)if(b[i]!=0xffu)cal_erased=false;
    if(!cal_erased){
        uint16_t gain=prm_get16(b+80);
        if(memcmp(b+76,"CAL1",4)||b[82]||b[83]||prm_get32(b+84)!=prm_crc32(b,84)||!gain||!battery_gain_valid(gain))return false;
        ui->battery_gain_permille=gain;
    }
    return true;
}
/* Keep the previous 88-byte format intact. NET1 is bound to this
 * generation, with explicit empty records for forgetting a network. */
static inline void pr_cfg_pack_wifi(uint8_t *b,const pr_wifi_session_t *wifi){
    uint8_t *x=b+PR_CFG_NET_START;memset(x,0,PR_CFG_NET_END-PR_CFG_NET_START);
    memcpy(x,"NET1",4);x[4]=wifi->len;
    if(wifi->len)memcpy(x+8,wifi->data,wifi->len);
    prm_put32(b+PR_CFG_NET_END-4,prm_crc32(b,PR_CFG_NET_END-4));
}
static inline bool pr_cfg_read_wifi(const uint8_t *b,pr_wifi_session_t *wifi){
    memset(wifi,0,sizeof *wifi);
    bool erased=true;for(unsigned i=PR_CFG_NET_START;i<PR_CFG_NET_END;i++)if(b[i]!=255)erased=false;
    if(erased)return true;
    const uint8_t *x=b+PR_CFG_NET_START;unsigned n=x[4];
    if(memcmp(x,"NET1",4)||x[5]||x[6]||x[7]||n>97||prm_get32(b+PR_CFG_NET_END-4)!=prm_crc32(b,PR_CFG_NET_END-4))return false;
    if(n&&!pr_wifi_session_valid(x+8,n))return false;
    for(unsigned i=8+n;i<PR_CFG_NET_END-PR_CFG_NET_START-4;i++)if(x[i])return false;
    wifi->len=(uint8_t)n;if(n)memcpy(wifi->data,x+8,n);return true;
}
/* Optional, generation-bound local orientation extension after NET1.
 * Older firmware ignores this tail; erased/default records stay compatible.
 * The old 88-byte pr_cfg_pack/read interfaces and network payload are unchanged. */
static inline void pr_cfg_pack_rotation(uint8_t *b,const pr_ui_preferences_t *ui,uint32_t generation){
    uint8_t *x=b+PR_CFG_ROT_START;
    memset(x,255,PR_CFG_ROT_END-PR_CFG_ROT_START);
    if(!ui->display_rotated)return;
    memcpy(x,"ROT1",4);prm_put32(x+4,generation);
    x[8]=1;x[9]=x[10]=x[11]=0;
    prm_put32(x+12,prm_crc32(x,12));
}
static inline bool pr_cfg_read_rotation(const uint8_t *b,pr_ui_preferences_t *ui,uint32_t generation){
    const uint8_t *x=b+PR_CFG_ROT_START;
    ui->display_rotated=false;
    bool erased=true;for(unsigned i=0;i<PR_CFG_ROT_END-PR_CFG_ROT_START;++i)if(x[i]!=255)erased=false;
    if(erased)return true;
    if(memcmp(x,"ROT1",4)||prm_get32(x+4)!=generation||x[8]!=1||
       x[9]||x[10]||x[11]||prm_get32(x+12)!=prm_crc32(x,12))return false;
    ui->display_rotated=true;return true;
}
#endif
