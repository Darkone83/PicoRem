#ifndef PR_MQTT_WIRE_H
#define PR_MQTT_WIRE_H
/* Modem v1.7 ABI: broker credentials are never part of a PDP record.
 * Publish record = version, slot, QoS, flags, topic/payload lengths LE16,
 * topic UTF-8, opaque payload. Same bounds as the modem. */
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <string.h>
#define PR_MQ_SLOTS 4u
#define PR_MQ_HOST_MAX 96u
#define PR_MQ_USER_MAX 64u
#define PR_MQ_PASS_MAX 128u
#define PR_MQ_TOPIC_MAX 160u
#define PR_MQ_PAYLOAD_MAX 768u
#define PR_MQ_BROKER_MAX (8u+PR_MQ_HOST_MAX+PR_MQ_USER_MAX+PR_MQ_PASS_MAX)
#define PR_MQ_BODY_MAX (8u+PR_MQ_TOPIC_MAX+PR_MQ_PAYLOAD_MAX)
#define PR_MQ_PART_MAX 121u
#define PR_MQ_REPLY 12u
enum {PR_MQ_BROKER=1,PR_MQ_PUBLISH=2,PR_MQ_INFO=3,PR_MQ_CLEAR=4};
enum {PR_MQ_TLS=1,PR_MQ_CLEAR_AUTH=2,PR_MQ_PRIVATE_CA=4};
enum {PR_MQ_IDLE,PR_MQ_STAGING,PR_MQ_RUNNING,PR_MQ_CONFIGURED,PR_MQ_SENT,PR_MQ_ACK,
      PR_MQ_REJECTED,PR_MQ_FAILED,PR_MQ_UNCERTAIN,PR_MQ_CANCELED,PR_MQ_TIMEOUT,
      PR_MQ_INFO_OK,PR_MQ_CLEARED,PR_MQ_BUSY,PR_MQ_UNSUPPORTED,PR_MQ_LINK};
enum {PR_MQ_ERR_NONE,PR_MQ_ERR_DATA,PR_MQ_ERR_BROKER,PR_MQ_ERR_STORAGE,
      PR_MQ_ERR_WIFI,PR_MQ_ERR_CLOCK,PR_MQ_ERR_TRUST,PR_MQ_ERR_RESOURCE,
      PR_MQ_ERR_CONNECT,PR_MQ_ERR_AUTH,PR_MQ_ERR_PUBLISH,PR_MQ_ERR_TIMEOUT,
      PR_MQ_ERR_CANCEL,PR_MQ_ERR_SHUTDOWN,PR_MQ_ERR_CLEANUP};
typedef struct {
    uint8_t kind,slot;
    uint16_t len;
    uint8_t body[PR_MQ_BODY_MAX];
} pr_mqtt_request_t;
typedef struct {
    uint8_t state,reason,slot;
    bool meta_valid,present,auth;
    uint8_t flags;
    uint16_t port;
    char host[PR_MQ_HOST_MAX+1u];
} pr_mqtt_view_t;
static inline void pr_mqtt_wipe(void *p,size_t n){volatile uint8_t *b=p;while(n--)*b++=0;}
static inline unsigned pr_mqtt_u16(const uint8_t *p){return (unsigned)p[0]|((unsigned)p[1]<<8);}
static inline void pr_mqtt_put16(uint8_t *p,unsigned v){p[0]=(uint8_t)v;p[1]=(uint8_t)(v>>8);}
static inline bool pr_mqtt_host(const uint8_t *p,size_t n){
    if(!p||!n||n>PR_MQ_HOST_MAX)return false;
    for(size_t i=0;i<n;++i){unsigned c=p[i];
        if(!((c>='a'&&c<='z')||(c>='A'&&c<='Z')||(c>='0'&&c<='9')||c=='.'||c=='-'))return false;
    }
    return true;
}
static inline bool pr_mqtt_utf8(const uint8_t *p,size_t n,bool topic){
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
static inline bool pr_mqtt_publish_valid(const uint8_t *p,size_t n){
    if(!p||n<8u||n>PR_MQ_BODY_MAX||p[0]!=1||p[1]>=PR_MQ_SLOTS||p[2]>1||(p[3]&~1u))return false;
    size_t t=pr_mqtt_u16(p+4),d=pr_mqtt_u16(p+6);
    return t&&t<=PR_MQ_TOPIC_MAX&&d<=PR_MQ_PAYLOAD_MAX&&n==8u+t+d&&pr_mqtt_utf8(p+8,t,true);
}
static inline bool pr_mqtt_broker_valid(const uint8_t *p,size_t n){
    if(!p||n<8u||n>PR_MQ_BROKER_MAX||p[0]!=1||p[1]>=PR_MQ_SLOTS||!pr_mqtt_u16(p+3)||(p[2]&~7u))return false;
    size_t h=p[5],u=p[6],w=p[7];unsigned flags=p[2];
    return h<=PR_MQ_HOST_MAX&&u<=PR_MQ_USER_MAX&&w<=PR_MQ_PASS_MAX&&n==8u+h+u+w&&
        pr_mqtt_host(p+8,h)&&(!(flags&PR_MQ_PRIVATE_CA)||(flags&PR_MQ_TLS))&&
        (!(flags&PR_MQ_CLEAR_AUTH)||!(flags&PR_MQ_TLS))&&(!w||u)&&
        (!(u||w)||(flags&(PR_MQ_TLS|PR_MQ_CLEAR_AUTH)))&&
        pr_mqtt_utf8(p+8+h,u,false)&&!memchr(p+8+h+u,0,w);
}
static inline bool pr_mqtt_build_broker(pr_mqtt_request_t *r,uint8_t slot,uint8_t flags,unsigned port,
        const char *host,const char *user,const char *pass){
    pr_mqtt_wipe(r,sizeof *r);
    size_t h=strlen(host),u=strlen(user),w=strlen(pass);
    if(!port||port>65535u||h>PR_MQ_HOST_MAX||u>PR_MQ_USER_MAX||w>PR_MQ_PASS_MAX)return false;
    r->kind=PR_MQ_BROKER;r->slot=slot;r->len=(uint16_t)(8+h+u+w);
    uint8_t *p=r->body;p[0]=1;p[1]=slot;p[2]=flags;pr_mqtt_put16(p+3,port);
    p[5]=(uint8_t)h;p[6]=(uint8_t)u;p[7]=(uint8_t)w;
    memcpy(p+8,host,h);memcpy(p+8+h,user,u);memcpy(p+8+h+u,pass,w);
    if(pr_mqtt_broker_valid(p,r->len))return true;
    pr_mqtt_wipe(r,sizeof *r);return false;
}
static inline bool pr_mqtt_build_publish(pr_mqtt_request_t *r,uint8_t slot,uint8_t qos,bool retain,
        const char *topic,const uint8_t *payload,size_t n){
    pr_mqtt_wipe(r,sizeof *r);
    size_t t=strlen(topic);
    if(t>PR_MQ_TOPIC_MAX||n>PR_MQ_PAYLOAD_MAX||(!payload&&n))return false;
    r->kind=PR_MQ_PUBLISH;r->slot=slot;r->len=(uint16_t)(8+t+n);
    uint8_t *p=r->body;p[0]=1;p[1]=slot;p[2]=qos;p[3]=retain?1:0;
    pr_mqtt_put16(p+4,(unsigned)t);pr_mqtt_put16(p+6,(unsigned)n);
    memcpy(p+8,topic,t);if(n)memcpy(p+8+t,payload,n);
    if(pr_mqtt_publish_valid(p,r->len))return true;
    pr_mqtt_wipe(r,sizeof *r);return false;
}
#endif
