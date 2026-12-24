#ifndef PR_MQTT_TRANSACTION_POLICY_H
#define PR_MQTT_TRANSACTION_POLICY_H
/* Bounded, transport-independent MQTT provisioning and TX bookkeeping.
 * All state here is owned by the modem UART task. The SDK worker receives
 * a separate immutable request snapshot; status polls never trigger sends. */
#include "bridge_v1.h"

#define PRMQ_FORMAT 1u
#define PRMQ_SLOTS 4u
#define PRMQ_HOST_MAX 96u
#define PRMQ_USER_MAX 64u
#define PRMQ_PASS_MAX 128u
#define PRMQ_TOPIC_MAX 160u
#define PRMQ_PAYLOAD_MAX 768u
#define PRMQ_BROKER_HEAD 8u
#define PRMQ_PUBLISH_HEAD 8u
#define PRMQ_BROKER_MAX (PRMQ_BROKER_HEAD+PRMQ_HOST_MAX+PRMQ_USER_MAX+PRMQ_PASS_MAX)
#define PRMQ_STAGE_MAX (PRMQ_PUBLISH_HEAD+PRMQ_TOPIC_MAX+PRMQ_PAYLOAD_MAX)
#define PRMQ_STAGE_MS 15000u
#define PRMQ_TX_MS 12000u
#define PRMQ_HISTORY 8u
#define PRMQ_REPLY 12u
_Static_assert(PRMQ_REPLY<=PRX_REPLY_MAX,"MQTT status exceeds bridge reply");
_Static_assert(7u+PRMQ_HOST_MAX<=PRX_REPLY_MAX,"MQTT metadata exceeds bridge reply");
_Static_assert(PRMQ_STAGE_MAX<=UINT16_MAX,"MQTT staged length must fit u16");

enum {PRMQ_BROKER=1,PRMQ_PUBLISH=2};
enum {PRMQ_TLS=1u,PRMQ_CLEAR_AUTH=2u,PRMQ_CUSTOM_CA=4u};
enum {PRMQ_RETAIN=1u};
enum {PRMQ_STAGING=1,PRMQ_RUNNING=2,PRMQ_CONFIGURED=3,PRMQ_SENT=4,
      PRMQ_ACK=5,PRMQ_REJECTED=6,PRMQ_FAILED=7,PRMQ_UNCERTAIN=8,
      PRMQ_CANCELED=9,PRMQ_TIMEOUT=10};
enum {PRMQ_ERR_NONE,PRMQ_ERR_DATA,PRMQ_ERR_BROKER,PRMQ_ERR_STORAGE,
      PRMQ_ERR_WIFI,PRMQ_ERR_CLOCK,PRMQ_ERR_TRUST,PRMQ_ERR_RESOURCE,
      PRMQ_ERR_CONNECT,PRMQ_ERR_AUTH,PRMQ_ERR_PUBLISH,PRMQ_ERR_TIMEOUT,
      PRMQ_ERR_CANCEL,PRMQ_ERR_SHUTDOWN,PRMQ_ERR_CLEANUP};

typedef struct {
    uint8_t slot,flags;
    uint16_t port;
    char host[PRMQ_HOST_MAX+1],user[PRMQ_USER_MAX+1],pass[PRMQ_PASS_MAX+1];
} prmq_broker_t;
typedef struct {
    uint8_t slot,qos,flags;
    uint16_t length;
    char topic[PRMQ_TOPIC_MAX+1];
    uint8_t payload[PRMQ_PAYLOAD_MAX+1]; /* empty payload is an empty C string */
} prmq_publish_t;
typedef struct {
    uint32_t token;
    uint16_t total,have;
    uint8_t kind,state,reason;
} prmq_result_t;
typedef struct {
    prmq_result_t current,history[PRMQ_HISTORY];
    uint8_t next_history;
    uint32_t deadline;
    uint8_t data[PRMQ_STAGE_MAX];
} prmq_stage_t;

/* Do not let the optimiser discard credential/payload clearing. */
static inline void prmq_wipe(void *p,size_t n){
    volatile uint8_t *b=p;while(n--)*b++=0;
}
static inline bool prmq_due(uint32_t now,uint32_t due){return (int32_t)(now-due)>=0;}
static inline bool prmq_host_ok(const uint8_t *p,size_t n){
    if(!p||!n||n>PRMQ_HOST_MAX)return false;
    /* Deliberately hostname/IPv4 only in v1.7: no URI paths, userinfo,
     * wildcard, whitespace, or ambiguous scheme/port injection. */
    for(size_t i=0;i<n;++i){unsigned c=p[i];
        if(!((c>='a'&&c<='z')||(c>='A'&&c<='Z')||(c>='0'&&c<='9')||c=='.'||c=='-'))return false;
    }
    return true;
}
/* MQTT UTF-8 fields must not contain NUL, invalid encodings, surrogate
 * codepoints, control characters or noncharacters. Topic wildcards are
 * for subscription filters, never publish topic names. */
static inline bool prmq_utf8(const uint8_t *p,size_t n,bool topic){
    for(size_t i=0;i<n;){
        uint32_t cp=p[i++];unsigned cont=0;uint32_t min=0;
        if(cp<0x80u){if(topic&&(cp=='+'||cp=='#'))return false;}
        else if(cp>=0xc2u&&cp<=0xdfu){cp&=0x1fu;cont=1;min=0x80u;}
        else if(cp>=0xe0u&&cp<=0xefu){cp&=0x0fu;cont=2;min=0x800u;}
        else if(cp>=0xf0u&&cp<=0xf4u){cp&=0x07u;cont=3;min=0x10000u;}
        else return false;
        if(cont>n-i)return false;
        for(unsigned j=0;j<cont;++j){uint8_t c=p[i++];if((c&0xc0u)!=0x80u)return false;cp=(cp<<6)|(c&0x3fu);}
        if(cp<min||cp>0x10ffffu||cp<0x20u||(cp>=0x7fu&&cp<=0x9fu)||
           (cp>=0xd800u&&cp<=0xdfffu)||(cp>=0xfdd0u&&cp<=0xfdefu)||(cp&0xffffu)>=0xfffeu)return false;
    }
    return true;
}
static inline bool prmq_broker_decode(const uint8_t *p,size_t n,prmq_broker_t *b){
    if(!p||!b||n<PRMQ_BROKER_HEAD||p[0]!=PRMQ_FORMAT||p[1]>=PRMQ_SLOTS||
       (p[2]&~(PRMQ_TLS|PRMQ_CLEAR_AUTH|PRMQ_CUSTOM_CA))||!prb_u16(p+3))return false;
    const size_t h=p[5],u=p[6],w=p[7];
    const uint8_t flags=p[2];
    if(h>PRMQ_HOST_MAX||u>PRMQ_USER_MAX||w>PRMQ_PASS_MAX||
       n!=PRMQ_BROKER_HEAD+h+u+w||!prmq_host_ok(p+8,h))return false;
    if((flags&PRMQ_CUSTOM_CA)&&!(flags&PRMQ_TLS))return false;
    if((flags&PRMQ_CLEAR_AUTH)&&(flags&PRMQ_TLS))return false;
    if((w&&!u)||((u||w)&&!(flags&(PRMQ_TLS|PRMQ_CLEAR_AUTH))))return false;
    if(!prmq_utf8(p+8+h,u,false)||memchr(p+8+h+u,0,w))return false;
    memset(b,0,sizeof *b);b->slot=p[1];b->flags=flags;b->port=prb_u16(p+3);
    memcpy(b->host,p+8,h);memcpy(b->user,p+8+h,u);memcpy(b->pass,p+8+h+u,w);
    return true;
}
static inline bool prmq_publish_decode(const uint8_t *p,size_t n,prmq_publish_t *m){
    if(!p||!m||n<PRMQ_PUBLISH_HEAD||p[0]!=PRMQ_FORMAT||p[1]>=PRMQ_SLOTS||
       p[2]>1||(p[3]&~PRMQ_RETAIN))return false;
    size_t topic=prb_u16(p+4),payload=prb_u16(p+6);
    if(!topic||topic>PRMQ_TOPIC_MAX||payload>PRMQ_PAYLOAD_MAX||
       n!=PRMQ_PUBLISH_HEAD+topic+payload||!prmq_utf8(p+8,topic,true))return false;
    memset(m,0,sizeof *m);m->slot=p[1];m->qos=p[2];m->flags=p[3];m->length=(uint16_t)payload;
    memcpy(m->topic,p+8,topic);memcpy(m->payload,p+8+topic,payload);return true;
}
static inline const prmq_result_t *prmq_lookup(const prmq_stage_t *s,uint32_t token){
    if(!token)return NULL;
    if(s->current.token==token)return &s->current;
    for(unsigned i=0;i<PRMQ_HISTORY;++i)if(s->history[i].token==token)return &s->history[i];
    return NULL;
}
static inline void prmq_finish(prmq_stage_t *s,uint8_t state,uint8_t reason){
    if(!s->current.token)return;
    s->current.state=state;s->current.reason=reason;
    s->history[s->next_history]=s->current;
    s->next_history=(uint8_t)((s->next_history+1u)%PRMQ_HISTORY);
    prmq_wipe(s->data,sizeof s->data);s->current=(prmq_result_t){0};s->deadline=0;
}
static inline void prmq_expire(prmq_stage_t *s,uint32_t now){
    if(s->current.state==PRMQ_STAGING&&prmq_due(now,s->deadline))prmq_finish(s,PRMQ_TIMEOUT,PRMQ_ERR_TIMEOUT);
}
static inline uint8_t prmq_begin(prmq_stage_t *s,uint32_t token,uint8_t kind,uint16_t total,uint32_t now){
    prmq_expire(s,now);
    if(!token||((kind!=PRMQ_BROKER)&&(kind!=PRMQ_PUBLISH))||
       total<(kind==PRMQ_BROKER?PRMQ_BROKER_HEAD+1u:PRMQ_PUBLISH_HEAD+1u)||
       total>(kind==PRMQ_BROKER?PRMQ_BROKER_MAX:PRMQ_STAGE_MAX))return PRB_BAD_VALUE;
    const prmq_result_t *old=prmq_lookup(s,token);
    if(old)return old->kind==kind&&old->total==total?PRB_OK:PRB_BAD_VALUE;
    if(s->current.token)return PRB_BUSY;
    s->current=(prmq_result_t){.token=token,.kind=kind,.total=total,.state=PRMQ_STAGING};
    s->deadline=now+PRMQ_STAGE_MS;
    return PRB_OK;
}
static inline uint8_t prmq_part(prmq_stage_t *s,uint32_t token,uint16_t offset,const uint8_t *p,uint16_t n,uint32_t now){
    prmq_expire(s,now);
    const prmq_result_t *r=prmq_lookup(s,token);
    if(!r||!n||!p||offset>r->total||n>r->total-offset)return PRB_BAD_VALUE;
    /* Terminal/committed token: return current status, never append or send. */
    if(r->state!=PRMQ_STAGING)return PRB_OK;
    if(offset<s->current.have)
        return n<=s->current.have-offset&&!memcmp(s->data+offset,p,n)?PRB_OK:PRB_BAD_VALUE;
    if(offset!=s->current.have)return PRB_BAD_VALUE;
    memcpy(s->data+offset,p,n);s->current.have=(uint16_t)(offset+n);return PRB_OK;
}
static inline bool prmq_complete(const prmq_stage_t *s){
    return s->current.state==PRMQ_STAGING&&s->current.have==s->current.total;
}
static inline void prmq_reply(const prmq_result_t *r,uint8_t *out){
    prb_put32(out,r->token);out[4]=r->kind;out[5]=r->state;out[6]=r->reason;out[7]=0;
    prb_put16(out+8,r->have);prb_put16(out+10,r->total);
}
/* A canceled or failed call after PUBLISH begins may already have reached
 * the broker: its outcome is uncertain, never silently replayed. */
static inline uint8_t prmq_failure_state(bool attempted,uint8_t reason){
    if(attempted)return PRMQ_UNCERTAIN;
    if(reason==PRMQ_ERR_CANCEL||reason==PRMQ_ERR_SHUTDOWN)return PRMQ_CANCELED;
    if(reason==PRMQ_ERR_TIMEOUT)return PRMQ_TIMEOUT;
    return PRMQ_FAILED;
}
#endif
