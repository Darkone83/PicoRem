#ifndef PR_BRIDGE_BULK_H
#define PR_BRIDGE_BULK_H
#include "bridge_protocol.h"
/* Negotiated TCP-only framing. PRB1 control frames, their payload limit and
 * opcodes remain unchanged. No HTTP/application semantics on the bridge.
 * A5 5B VER SEQ OP LEN16 PAYLOAD CRC16; CRC covers VER through PAYLOAD. */
#define PRB_BULK_FEATURE 2048u
#define PRB_BULK_BLOCK 1024u
#define PRB_BULK_HEAD 5u /* id16, flags8, bytes accepted16 (response only) */
#define PRB_BULK_CLOSE_ACK 4u
#define PRB_BULK_GONE 8u /* requested socket no longer exists */
#define PRB_BULK_PAYLOAD (PRB_STATUS_SIZE+PRB_BULK_HEAD+PRB_BULK_BLOCK)
#define PRB_BULK_FRAME (PRB_BULK_PAYLOAD+9u)
typedef struct {
    uint8_t raw[PRB_BULK_FRAME];uint16_t n,total;uint32_t last_ms,crc_errors,format_errors,gap_resets;
} prb_stream_t;
typedef struct {const uint8_t *data;uint16_t len;uint8_t op,seq;bool bulk;} prb_stream_frame_t;
static inline size_t prb_bulk_encode(uint8_t *out,uint8_t seq,uint8_t op,const uint8_t *p,uint16_t n){
    if(n>PRB_BULK_PAYLOAD||(!p&&n))return 0;
    out[0]=0xa5;out[1]=0x5b;out[2]=PRB_VERSION;out[3]=seq;out[4]=op;prb_put16(out+5,n);
    if(n)memcpy(out+7,p,n);
    prb_put16(out+7+n,prb_crc(out+2,5u+n));return n+9u;
}
/* Single stream decoder: never interpret sync markers embedded inside payload
 * as independent frames of the other format. */
static inline bool prb_stream_feed(prb_stream_t *s,uint8_t b,uint32_t now,prb_stream_frame_t *f){
    if(s->n&&(uint32_t)(now-s->last_ms)>100u){s->n=s->total=0;++s->gap_resets;}
    s->last_ms=now;
    if(!s->n){if(b==0xa5)s->raw[s->n++]=b;return false;}
    if(s->n==1&&b!=0x5a&&b!=0x5b){s->n=(uint16_t)(b==0xa5);return false;}
    s->raw[s->n++]=b;
    if(s->n==3&&s->raw[2]!=PRB_VERSION){s->n=s->total=0;++s->format_errors;return false;}
    bool bulk=s->raw[1]==0x5b;unsigned hdr=bulk?7u:6u,overhead=hdr+2u;
    if(s->n==hdr){
        unsigned n=bulk?prb_u16(s->raw+5):s->raw[5];
        if(n>(bulk?PRB_BULK_PAYLOAD:PRB_MAX_PAYLOAD)){s->n=s->total=0;++s->format_errors;return false;}
        s->total=(uint16_t)(n+overhead);
    }
    if(!s->total||s->n!=s->total)return false;
    unsigned n=s->total-overhead;s->n=s->total=0;
    if(prb_u16(s->raw+hdr+n)!=prb_crc(s->raw+2,hdr-2+n)){++s->crc_errors;return false;}
    *f=(prb_stream_frame_t){.data=s->raw+hdr,.len=(uint16_t)n,.seq=s->raw[3],.op=s->raw[4],.bulk=bulk};return true;
}
#endif
