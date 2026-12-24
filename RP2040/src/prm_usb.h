#ifndef PRM_USB_H
#define PRM_USB_H
/* PRM1 private EVT v1: original Studio inspection ABI + bounded one-shot TX.
 * Header-only to preserve the working Pico SDK 2.3.0 CMake configuration.
 * All integer fields little endian. No padding, no unsolicited text.
 */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>
#include "ir_logic.h"
#include "battery.h"

#define PRM_MAX_PAYLOAD 4096u
#define PRM_MAX_FRAME (20u + PRM_MAX_PAYLOAD)
#define PRM_REPLY_MAX 1100u /* bounded 1024-byte asset/profile readback + framing */
#define PRM_CAP_INSPECT 1u
#define PRM_CAP_TX 2u
#define PRM_CAP_BATTERY 4u
#define PRM_CAP_PROFILE 8u
#define PRM_CAP_PROFILE_PERSIST 16u
#define PRM_CAP_MULTI 32u
#define PRM_CAP_POWER_POLICY 64u
#define PRM_CAP_LONG_SPACE 128u
#define PRM_CAP_WALLPAPER 256u
#define PRM_CAP_APPEARANCE 512u
#define PRM_CAP_BRIDGE 1024u
#define PRM_CAP_BRIDGE_V1 2048u
#define PRM_CAP_PROFILE_READ 4096u
#define PRM_CAP_PDP3 16384u
#define PRM_CAP_RUNTIME 32768u
#define PRM_CAP_IR_EXTENDED 65536u
#define PRM_CAP_IR_REPEAT 131072u
#define PRM_CAP_ACTIVITY_MACRO 262144u
#define PRM_CAP_WIFI_PERSIST 524288u
#define PRM_CAP_LAN_RPC 1048576u
/* Validation only; this bit does not advertise install/render support. */
#define PRM_CAP_PDP4_VALIDATE 2097152u
#define PRM_CAP_PDP4_INSTALL 4194304u
#define PRM_CAP_HID_ROUTE 8388608u
#define PRM_CAP_MQTT_ROUTE 16777216u
#define PRM_PDP4_LIMITS 66u
#define PRM_PDP4_BEGIN 67u
#define PRM_PDP4_CHUNK 68u
#define PRM_PDP4_FINISH 69u
#define PRM_PDP4_ABORT 70u
#define PRM_PDP4_INSTALL 71u
#define PRM_WIFI_CONFIG 65u
#define PRM_RUNTIME_GET 49u
#define PRM_RUNTIME_SET 50u
#define PRM_PROFILE_READ 47u
#define PRM_CAP_PROFILE_SELECT 8192u
#define PRM_PROFILE_SELECT 48u
#define PRM_BRIDGE_OPEN 60u
#define PRM_BRIDGE_REQUEST 61u
#define PRM_BRIDGE_STATUS 62u
#define PRM_BRIDGE_CLOSE 63u
#define PRM_BRIDGE_DETAIL 64u
#define PRM_GET_POWER_POLICY 36u
#define PRM_SET_POWER_POLICY 37u
#define PRM_GET_APPEARANCE 38u
#define PRM_SET_APPEARANCE 39u
#define PRM_WALL_LIST 40u
#define PRM_WALL_BEGIN 41u
#define PRM_WALL_WRITE 42u
#define PRM_WALL_END 43u
#define PRM_WALL_ABORT 44u
#define PRM_WALL_DELETE 45u
#define PRM_WALL_READ 46u
#define PRM_GET_PROFILE_LIST 34u
#define PRM_DELETE_PROFILE 35u
#define PRM_BEGIN_UPLOAD 4u
#define PRM_WRITE_CHUNK 5u
#define PRM_END_UPLOAD 6u
#define PRM_ABORT_UPLOAD 7u
#define PRM_GET_PROFILE 33u
#define PRM_BAD_CRC 6u
#define PRM_FLASH_ERROR 7u
#define PRM_NO_SPACE 9u
#define PRM_GET_INFO 1u
#define PRM_GET_PARTITIONS 2u
#define PRM_TRANSMIT 8u
#define PRM_GET_STATUS 12u
#define PRM_GET_BATTERY 32u
#define PRM_OK 0u
#define PRM_UNSUPPORTED 2u
#define PRM_BAD_ARGUMENT 3u
#define PRM_BUSY 5u
#define PRM_BAD_STATE 8u
#define PRM_BAD_VERSION 10u
/* Internal only; never encoded on the wire. The frame remains in the
 * USB parser until the existing transmit ACK can report completion. */
#define PRM_DEFERRED UINT16_MAX
typedef struct {
    uint8_t buf[PRM_MAX_FRAME];
    size_t used;
    uint32_t last_ms,ok,crc_errors,format_errors,timeouts;
    bool last_tx_valid,deferred;
    uint32_t last_tx_id,last_tx_crc,last_tx_ms;
    uint16_t last_tx_status;
} prm_parser_t;
typedef uint16_t (*prm_profile_fn)(uint8_t,const uint8_t *,size_t,uint32_t,uint8_t *,size_t *,void *);
typedef uint16_t (*prm_tx_fn)(const ir_code_t *,void *);
typedef struct {
    const battery_state_t *battery;
    bool flash_ok;
    prm_tx_fn transmit;
    void *ctx;
    prm_profile_fn profile;
    uint32_t profile_caps;
} prm_context_t;
static const uint8_t prm_magic[4]={'P','R','M','1'};
static inline uint16_t prm_get16(const uint8_t *p){return (uint16_t)(p[0]|(uint16_t)p[1]<<8);}
static inline uint32_t prm_get32(const uint8_t *p){return (uint32_t)p[0]|(uint32_t)p[1]<<8|(uint32_t)p[2]<<16|(uint32_t)p[3]<<24;}
static inline void prm_put16(uint8_t *p,uint16_t v){p[0]=(uint8_t)v;p[1]=(uint8_t)(v>>8);}
static inline void prm_put32(uint8_t *p,uint32_t v){for(unsigned i=0;i<4;++i)p[i]=(uint8_t)(v>>(8u*i));}
static inline uint32_t prm_crc32(const uint8_t *p,size_t n){
    uint32_t c=~0u;while(n--){c^=*p++;for(unsigned j=0;j<8;++j)c=(c>>1)^(0xedb88320u&(0u-(c&1u)));}return ~c;
}
static inline bool prm_lan_frame(const uint8_t *b,size_t n){
    return n>=20u&&n<=PRM_MAX_FRAME&&!memcmp(b,prm_magic,4)&&b[4]==1u&&!prm_get16(b+6)&&prm_get32(b+8)&&
        prm_get32(b+12)==n-20u&&prm_get32(b+n-4)==prm_crc32(b,n-4)&&!(b[5]>=PRM_BRIDGE_OPEN&&b[5]<=PRM_WIFI_CONFIG);
}
static inline void prm_discard(prm_parser_t *p,size_t n){p->used-=n;memmove(p->buf,p->buf+n,p->used);}
static inline void prm_expire(prm_parser_t *p,uint32_t now){if(p->used&&!p->deferred&&(uint32_t)(now-p->last_ms)>=1000u){p->used=0;++p->timeouts;}}
/* <IHH> carrier, count, format. Format 0 = uint16 timings (legacy),
 * 1 = uint32 explicit packet train, 2/3 = RC5/RC6 pair of uint16 waves
 * (first timings, uint16 alternate count, alternate timings).
 * Never trust host totals, duty, repeat count or pointer sizes. */
static inline bool prm_decode_tx(const uint8_t *b,size_t len,ir_code_t *c){
    if(len<8u)return false;
    uint16_t count=prm_get16(b+4),format=prm_get16(b+6);
    if(format==4u){
        if(len<18u||!count||count>IR_MAX_DURATIONS||!(count&1u))return false;
        unsigned rc=prm_get16(b+16);
        if(rc>IR_MAX_DURATIONS||(rc&&!(rc&1u))||len!=18u+2u*(count+rc))return false;
        memset(c,0,sizeof *c);c->carrier_hz=prm_get32(b);c->count=count;
        c->initial_period=prm_get32(b+8);c->repeat_period=prm_get32(b+12);
        for(unsigned i=0;i<count;++i){
            uint32_t d=prm_get16(b+18+2u*i);c->duration[i]=d;c->total_us+=d;if(!(i&1u))c->mark_us+=d;
        }
        if(!ir_validate_repeat_wave(c)||!ir_repeat_period_safe(c,c->initial_period))return false;
        if(rc){
            uint32_t total,marks;
            for(unsigned i=0;i<rc;++i)c->alternate[i]=prm_get16(b+18+2u*(count+i));
            bool extended=false;
            if(!ir_wave_data_safe(NULL,c->alternate,rc,c->carrier_hz,false,&total,&marks)){
                extended=true;
                if(!ir_wave_data_safe(NULL,c->alternate,rc,c->carrier_hz,true,&total,&marks))return false;
            }
            if(!ir_period_safe(total,marks,c->repeat_period))return false;
            c->alternate_count=(uint8_t)rc;c->repeat_extended=extended;
        }else if(!ir_repeat_period_safe(c,c->repeat_period))return false;
        return true;
    }
    unsigned stride=format==1u?4u:2u;
    if(!count||count>IR_MAX_DURATIONS||!(count&1u)||format>3u||len<8u+stride*count)return false;
    size_t base=8u+stride*count;
    if(format<2u&&len!=base)return false;
    if(format>=2u&&(count>96u||len<base+2u))return false;
    memset(c,0,sizeof *c);c->carrier_hz=prm_get32(b);c->count=count;c->extended=format==1u;
    for(unsigned i=0;i<count;++i){uint32_t d=format==1u?prm_get32(b+8u+4u*i):prm_get16(b+8u+2u*i);if(d>IR_SEQUENCE_GAP_LIMIT_US)return false;c->duration[i]=d;c->total_us+=d;if(!(i&1u))c->mark_us+=d;}
    if(!ir_wave_safe(c))return false;
    if(format>=2u){
        unsigned ac=prm_get16(b+base);
        if(c->carrier_hz!=36000u||!ac||ac>96u||!(ac&1u)||len!=base+2u+2u*ac)return false;
        uint32_t total,marks;
        for(unsigned i=0;i<count;++i)if((i&1u)&&c->duration[i]>=IR_FRAME_GAP_US)return false;
        for(unsigned i=0;i<ac;++i){
            uint16_t d=prm_get16(b+base+2u+2u*i);
            if((i&1u)&&d>=IR_FRAME_GAP_US)return false;
            c->alternate[i]=d;
        }
        if(!ir_wave_data_safe(NULL,c->alternate,ac,c->carrier_hz,false,&total,&marks))return false;
        c->alternate_count=(uint8_t)ac;c->toggle_format=(uint8_t)format;
    }
    return true;
}
static inline size_t prm_reply(prm_parser_t *p,uint32_t now,const prm_context_t *ctx,uint8_t *out){
    const uint8_t *b=p->buf;
    uint8_t op=b[5];uint32_t id=prm_get32(b+8),len=prm_get32(b+12);
    uint8_t *d=out+16;uint16_t status=PRM_OK;size_t n=2;
    if(b[4]!=1u)status=PRM_BAD_VERSION;
    else if(prm_get16(b+6)!=0u)status=PRM_BAD_ARGUMENT;
    else if(op==PRM_TRANSMIT){
        static ir_code_t code; /* USB serviced synchronously on core 0. */
        if(!prm_decode_tx(b+16,len,&code))status=PRM_BAD_ARGUMENT;
        else {
            uint32_t crc=prm_get32(b+16u+len);
            /* Suppress accidental retransmission of last request ID for 30s. */
            if(p->last_tx_valid&&p->last_tx_id==id&&(uint32_t)(now-p->last_tx_ms)<30000u)
                status=(p->last_tx_crc==crc)?p->last_tx_status:PRM_BAD_ARGUMENT;
            else{
                status=ctx->transmit?ctx->transmit(&code,ctx->ctx):PRM_BAD_STATE;
                if(status==PRM_DEFERRED){p->deferred=true;return 0;}
                p->last_tx_valid=true;p->last_tx_id=id;p->last_tx_crc=crc;
                p->last_tx_ms=now;p->last_tx_status=status;
            }
        }
    } else if(op==PRM_BEGIN_UPLOAD||op==PRM_WRITE_CHUNK||op==PRM_END_UPLOAD||op==PRM_ABORT_UPLOAD||op==PRM_GET_PROFILE||op==PRM_GET_PROFILE_LIST||op==PRM_PROFILE_READ||op==PRM_PROFILE_SELECT||op==PRM_RUNTIME_GET||op==PRM_RUNTIME_SET||op==PRM_DELETE_PROFILE||op==PRM_GET_POWER_POLICY||op==PRM_SET_POWER_POLICY||(op>=PRM_GET_APPEARANCE&&op<=PRM_WALL_READ)||op==PRM_WIFI_CONFIG||(op>=PRM_PDP4_LIMITS&&op<=PRM_PDP4_INSTALL)||(op>=PRM_BRIDGE_OPEN&&op<=PRM_BRIDGE_DETAIL)){
        size_t extra=0;
        status=ctx->profile?ctx->profile(op,b+16,len,now,d+2,&extra,ctx->ctx):PRM_UNSUPPORTED;
        if(status==PRM_OK){if(extra>PRM_REPLY_MAX-22u)status=PRM_BAD_STATE;else n+=extra;}
    } else if(op==PRM_GET_INFO||op==PRM_GET_PARTITIONS||op==PRM_GET_STATUS||op==PRM_GET_BATTERY){
        if(len)status=PRM_BAD_ARGUMENT;
        else if(op==PRM_GET_INFO){
            const uint16_t a[]={1,1,0,0,22,1,1,1};
            const uint32_t b32[]={PRM_CAP_INSPECT|PRM_CAP_TX|PRM_CAP_BATTERY|ctx->profile_caps,16777216u,270336u,PRM_MAX_PAYLOAD};
            for(unsigned i=0;i<8;++i,n+=2)prm_put16(d+n,a[i]);
            for(unsigned i=0;i<4;++i,n+=4)prm_put32(d+n,b32[i]);
        }else if(op==PRM_GET_PARTITIONS){
            const uint32_t off[]={0u,2097152u,6291456u,13631488u,15728640u};
            const uint32_t size[]={2097152u,4194304u,7340032u,2097152u,1048576u};
            prm_put16(d+n,1);n+=2;prm_put16(d+n,5);n+=2;
            for(unsigned i=0;i<5;++i){d[n]=(uint8_t)(i+1u);d[n+1]=(uint8_t)(i==0?1:(i<3?2:3));prm_put16(d+n+2,0);prm_put32(d+n+4,off[i]);prm_put32(d+n+8,size[i]);n+=12;}
        }else if(op==PRM_GET_STATUS){
            const uint32_t a[]={now,p->ok,p->crc_errors,p->format_errors,p->timeouts,0};
            for(unsigned i=0;i<6;++i,n+=4)prm_put32(d+n,a[i]);
        }else if(ctx->battery){
            const battery_state_t *v=ctx->battery;
            /* <HHBBBB>: raw ADC3, cell millivolts, estimate (255 unknown),
             * stable charger flags, raw charger flags, validity flags. */
            prm_put16(d+n,v->raw);prm_put16(d+n+2,v->adc_ok?v->mv:0);
            d[n+4]=battery_estimate_valid(v)?v->level:255u;d[n+5]=battery_effective_pins(v);d[n+6]=v->raw_pins;
            d[n+7]=(v->adc_ok?1u:0u)|(v->confirmed?2u:0u)|(v->pins_valid?4u:0u)|(ctx->flash_ok?8u:0u)|(battery_usb_state(v)==PR_USB_UNVERIFIED?16u:0u)|(v->usb_sof_active?32u:0u);
            n+=8;
        }else status=PRM_BAD_STATE;
    }else status=PRM_UNSUPPORTED;
    prm_put16(d,status);memcpy(out,prm_magic,4);out[4]=1;out[5]=op;
    prm_put16(out+6,1);prm_put32(out+8,id);prm_put32(out+12,(uint32_t)n);
    prm_put32(out+16+n,prm_crc32(out,16+n));return 20+n;
}
static inline size_t prm_next(prm_parser_t *p,uint32_t now,const prm_context_t *ctx,uint8_t out[PRM_REPLY_MAX]){
    prm_expire(p,now);
    for(;;){
        while(p->used&&memcmp(p->buf,prm_magic,p->used<4u?p->used:4u)!=0)prm_discard(p,1);
        if(p->used<16)return 0;
        uint32_t len=prm_get32(p->buf+12),id=prm_get32(p->buf+8);uint16_t flags=prm_get16(p->buf+6);
        if(len>PRM_MAX_PAYLOAD||!id||(flags&1u)){++p->format_errors;prm_discard(p,1);continue;}
        size_t total=20u+len;if(p->used<total)return 0;
        if(prm_crc32(p->buf,total-4)!=prm_get32(p->buf+total-4)){++p->crc_errors;prm_discard(p,1);continue;}
        ++p->ok;size_t n=prm_reply(p,now,ctx,out);
        if(!n){--p->ok;return 0;}
        p->deferred=false;prm_discard(p,total);return n;
    }
}
static inline size_t prm_feed(prm_parser_t *p,uint8_t byte,uint32_t now,const prm_context_t *ctx,uint8_t out[PRM_REPLY_MAX]){
    prm_expire(p,now);p->last_ms=now;
    if(p->used==sizeof p->buf){p->used=0;++p->format_errors;}
    p->buf[p->used++]=byte;return prm_next(p,now,ctx,out);
}
#endif
