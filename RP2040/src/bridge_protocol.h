#ifndef PR_BRIDGE_PROTOCOL_H
#define PR_BRIDGE_PROTOCOL_H
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>
#include <string.h>

#define PRB_VERSION 1u
#define PRB_MAX_PAYLOAD 128u
#define PRB_MAX_FRAME (PRB_MAX_PAYLOAD+8u)
#define PRB_BAUD 115200u
#define PRB_STATUS_SIZE 14u
#define PRB_INFO_SIZE 20u
#define PRB_CAP_WIFI 1u
#define PRB_CAP_BLE 2u
#define PRB_CAP_RGB 4u
#define PRB_CAP_STANDBY 8u
#define PRB_CAP_LIGHT_SLEEP 16u
#define PRB_CAP_CONNECTIONS 32u
#define PRB_CAP_MENUS 64u
#define PRB_CAP_TCP 128u
#define PRB_TCP_HEAD 3u
#define PRB_TCP_RX_MAX (PRB_MAX_PAYLOAD-PRB_STATUS_SIZE-PRB_TCP_HEAD)
#define PRB_TCP_TX_MAX (PRB_MAX_PAYLOAD-PRB_TCP_HEAD)
#define PRB_TCP_FIN 1u
#define PRB_TCP_WRITABLE 2u
#define PRB_TCP_CLOSE 1u
#define PRB_DETAIL_SIZE 40u
#define PRB_PEER_LIMIT 12u
#define PRB_PEER_SIZE 42u
#define PRB_CAPS (PRB_CAP_WIFI|PRB_CAP_BLE|PRB_CAP_RGB|PRB_CAP_STANDBY|PRB_CAP_LIGHT_SLEEP|PRB_CAP_CONNECTIONS|PRB_CAP_MENUS|PRB_CAP_TCP)
#define PRB_WAKE_GAP_MS 150u
#define PRB_WAKE_SETTLE_MS 30u
#define PRB_SLEEP_GUARD_MS 200u
#define PRB_LEASE_MS 30000u
enum {PRB_HELLO=1,PRB_STATUS=2,PRB_POWER=3,PRB_WIFI_SCAN=4,
      PRB_BLE_SCAN=5,PRB_BLE_ADV=6,PRB_RGB=7,PRB_WIFI_OFF=8,PRB_BLE_OFF=9,PRB_INFO=10,
      PRB_WIFI_CONNECT=11,PRB_BLE_CONNECT=12,PRB_WIFI_SEND=13,PRB_BLE_WRITE=14,
      PRB_KEEPALIVE=15,PRB_WIFI_AP=16,PRB_DETAIL=17,PRB_BLE_PEER=18,PRB_BLE_PAIR=19,PRB_BLE_PAIR_ADV=20,PRB_BLE_AUTH=21,PRB_TCP_LISTEN=22,PRB_TCP_IO=23,PRB_EXT=24};
enum {PRB_OK=0,PRB_BAD_LENGTH=1,PRB_BAD_VALUE=2,PRB_BUSY=3,PRB_UNSUPPORTED=4,
      PRB_HW_ERROR=5,PRB_ASLEEP=6};
enum {PRB_STANDBY=0,PRB_ACTIVE=1,PRB_LIGHT_SLEEP=2};
enum {PRB_WAKE_NONE=0,PRB_WAKE_UART=1,PRB_WAKE_TIMER=2,PRB_WAKE_OTHER=3,PRB_WAKE_REJECTED=4};
enum {PRB_OFF=0,PRB_STARTING=1,PRB_SCANNING=2,PRB_DONE=3,PRB_ADVERTISING=4,PRB_ERROR=5,PRB_ON=6,PRB_CONNECTING=7,PRB_CONNECTED=8};
enum {PRB_LED_OFF=0,PRB_LED_RED=1,PRB_LED_GREEN=2,PRB_LED_BLUE=3,PRB_LED_YELLOW=4,PRB_LED_PURPLE=5,PRB_LED_ORANGE=6};
#define PRB_WIFI_MASK 1u
#define PRB_BLE_MASK 2u
#define PRB_RADIO_IDLE_MS 30000u
typedef struct {uint8_t seq,op,len,data[PRB_MAX_PAYLOAD];} prb_frame_t;
typedef struct {uint8_t raw[PRB_MAX_FRAME];uint8_t n;uint32_t last_ms;} prb_parser_t;
static inline uint16_t prb_u16(const uint8_t *p){return (uint16_t)(p[0]|((uint16_t)p[1]<<8));}
static inline void prb_put16(uint8_t *p,uint16_t v){p[0]=(uint8_t)v;p[1]=(uint8_t)(v>>8);}
static inline uint32_t prb_u32(const uint8_t *p){return (uint32_t)p[0]|((uint32_t)p[1]<<8)|((uint32_t)p[2]<<16)|((uint32_t)p[3]<<24);}
static inline void prb_put32(uint8_t *p,uint32_t v){for(unsigned i=0;i<4;i++)p[i]=(uint8_t)(v>>(8*i));}
static inline uint16_t prb_crc(const uint8_t *p,size_t n){
    uint16_t crc=0xffff;
    while(n--){crc^=(uint16_t)*p++<<8;for(unsigned i=0;i<8;i++)crc=(uint16_t)((crc<<1)^((crc&0x8000u)?0x1021u:0u));}
    return crc;
}
static inline size_t prb_encode(uint8_t *out,uint8_t seq,uint8_t op,const uint8_t *data,uint8_t len){
    if(len>PRB_MAX_PAYLOAD||(!data&&len))return 0;
    out[0]=0xa5;out[1]=0x5a;out[2]=PRB_VERSION;out[3]=seq;out[4]=op;out[5]=len;
    if(len)memcpy(out+6,data,len);
    prb_put16(out+6+len,prb_crc(out+2,4u+len));
    return 8u+len;
}
static inline bool prb_feed(prb_parser_t *p,uint8_t b,uint32_t now,prb_frame_t *f){
    if(p->n&&(uint32_t)(now-p->last_ms)>100u)p->n=0;
    p->last_ms=now;
    if(p->n==0){if(b==0xa5)p->raw[p->n++]=b;return false;}
    if(p->n==1&&b!=0x5a){p->n=(uint8_t)(b==0xa5);return false;}
    p->raw[p->n++]=b;
    if(p->n==3&&p->raw[2]!=PRB_VERSION){p->n=0;return false;}
    if(p->n==6&&p->raw[5]>PRB_MAX_PAYLOAD){p->n=0;return false;}
    if(p->n<6)return false;
    const uint8_t len=p->raw[5];
    if(p->n!=8u+len)return false;
    p->n=0;
    if(prb_u16(p->raw+6+len)!=prb_crc(p->raw+2,4u+len))return false;
    f->seq=p->raw[3];f->op=p->raw[4];f->len=len;
    if(len)memcpy(f->data,p->raw+6,len);
    return true;
}
/* All responses: status, caps, power, wifi, BLE, RGB preset, AP count LE,
 * BLE report count LE, last native SDK error LE. */
typedef struct {uint8_t result,caps,power,wifi,ble,rgb;uint16_t aps,peers;uint32_t error;uint16_t uart_wakes,timer_wakes;uint8_t last_wake;} prb_status_t;
static inline bool prb_status_decode(prb_status_t *s,const prb_frame_t *f){
    if(!(f->op&0x80u))return false;
    uint8_t op=(uint8_t)(f->op&0x7fu);
    if(op==PRB_DETAIL){if(f->len!=PRB_DETAIL_SIZE)return false;}
    else if(op==PRB_WIFI_AP||op==PRB_BLE_PEER){if(f->len!=PRB_STATUS_SIZE&&f->len!=PRB_STATUS_SIZE+42u)return false;}
    else if(op==PRB_EXT){if(f->len==PRB_STATUS_SIZE){if(f->data[0]!=PRB_UNSUPPORTED&&f->data[0]!=PRB_BAD_LENGTH)return false;}else if(f->len<PRB_STATUS_SIZE+1u||f->len>PRB_MAX_PAYLOAD)return false;}
    else if(op==PRB_TCP_IO){
        if(f->len!=PRB_STATUS_SIZE&&(f->len<PRB_STATUS_SIZE+PRB_TCP_HEAD||f->len>PRB_MAX_PAYLOAD))return false;
        if(f->len>=PRB_STATUS_SIZE+PRB_TCP_HEAD){
            const uint8_t *d=f->data+PRB_STATUS_SIZE;
            if(d[2]&~(PRB_TCP_FIN|PRB_TCP_WRITABLE))return false;
            if(!prb_u16(d)&&(d[2]||f->len!=PRB_STATUS_SIZE+PRB_TCP_HEAD))return false;
        }
    }else if(f->len!=PRB_STATUS_SIZE&&f->len!=PRB_INFO_SIZE)return false;
    const uint8_t *p=f->data;
    if(p[0]>PRB_ASLEEP||p[2]>PRB_LIGHT_SLEEP||p[3]>PRB_CONNECTED||p[4]>PRB_CONNECTED||p[5]>PRB_LED_ORANGE)return false;
    *s=(prb_status_t){.result=p[0],.caps=p[1],.power=p[2],.wifi=p[3],.ble=p[4],.rgb=p[5],.aps=prb_u16(p+6),.peers=prb_u16(p+8),.error=prb_u32(p+10)};
    if((op==PRB_INFO&&f->len==PRB_INFO_SIZE)||op==PRB_DETAIL){
        if(p[18]>PRB_WAKE_REJECTED||p[19]!=0)return false;
        s->uart_wakes=prb_u16(p+14);s->timer_wakes=prb_u16(p+16);s->last_wake=p[18];
    }
    return true;
}
static inline void prb_status_encode(uint8_t *p,const prb_status_t *s){
    p[0]=s->result;p[1]=s->caps;p[2]=s->power;p[3]=s->wifi;p[4]=s->ble;p[5]=s->rgb;
    prb_put16(p+6,s->aps);prb_put16(p+8,s->peers);prb_put32(p+10,s->error);
}
static inline void prb_info_encode(uint8_t *p,const prb_status_t *s){
    prb_status_encode(p,s);prb_put16(p+14,s->uart_wakes);prb_put16(p+16,s->timer_wakes);
    p[18]=s->last_wake;p[19]=0;
}
/* Detail fields appended to legacy INFO; all wire bytes explicitly encoded. */
typedef struct {uint8_t ip[4];uint16_t lan_seconds;uint8_t peer_count,auth;uint32_t code;uint8_t security;} prb_detail_t;
typedef struct {uint8_t type,addr[6];int8_t rssi;uint8_t connectable,name_len;char name[33];} prb_peer_t;
static inline void prb_detail_encode(uint8_t *p,const prb_status_t *s,const prb_detail_t *d){
    prb_info_encode(p,s);memset(p+20,0,20);memcpy(p+20,d->ip,4);prb_put16(p+24,d->lan_seconds);
    p[26]=d->peer_count;p[27]=d->auth;prb_put32(p+28,d->code);p[32]=d->security;
}
static inline bool prb_detail_decode(prb_detail_t *d,const uint8_t *p){
    if(p[26]>PRB_PEER_LIMIT||p[27]>3||prb_u32(p+28)>999999u||p[32]>7)return false;
    memcpy(d->ip,p+20,4);d->lan_seconds=prb_u16(p+24);d->peer_count=p[26];d->auth=p[27];d->code=prb_u32(p+28);d->security=p[32];return true;
}
static inline void prb_peer_encode(uint8_t *p,const prb_peer_t *v){
    memset(p,0,PRB_PEER_SIZE);p[0]=v->type;memcpy(p+1,v->addr,6);p[7]=(uint8_t)v->rssi;p[8]=v->connectable;p[9]=v->name_len;memcpy(p+10,v->name,v->name_len);
}
static inline bool prb_peer_decode(prb_peer_t *v,const uint8_t *p){
    if(p[0]>1||p[8]>1||p[9]>32)return false;
    memset(v,0,sizeof *v);v->type=p[0];memcpy(v->addr,p+1,6);v->rssi=(int8_t)p[7];v->connectable=p[8];v->name_len=p[9];memcpy(v->name,p+10,p[9]);return true;
}
#endif
