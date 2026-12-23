#ifndef PR_TRANSPORT_TCP_H
#define PR_TRANSPORT_TCP_H
#include "bridge_bulk.h"
#include "bridge_v1.h"
#include <errno.h>
#include <unistd.h>
#include <fcntl.h>
#ifdef PR_TCP_POSIX_TEST
#include <sys/socket.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#else
#include "lwip/sockets.h"
#include "lwip/tcp.h"
#endif
/* Generic bounded TCP relay. No HTTP parsing, no credentials, no files.
 * A selected socket retains its generation until closed. Other clients
 * may connect and buffer input while waiting for the RP2040. */
#define PR_TCP_CLIENTS 3u
#define PR_TCP_RX 2048u
#define PR_TCP_TX 4096u
#define PR_TCP_IDLE_MS 20000u
#define PR_TCP_WAIT_MS 10000u
typedef struct {
    int fd;uint16_t id,rx_n,tx_n;
    uint32_t last;bool fin,closing;
    uint8_t rx[PR_TCP_RX],tx[PR_TCP_TX];
} pr_tcp_client_t;
typedef struct {
    int listener;uint16_t port,serial,active;uint32_t deadline;
    bool skip_once,persistent;
    pr_tcp_client_t client[PR_TCP_CLIENTS];
} prb_tcp_t;
#define PRB_TCP_INIT {.listener=-1,.client={{.fd=-1},{.fd=-1},{.fd=-1}}}
static inline bool pr_tcp_due(uint32_t now,uint32_t due){return (int32_t)(now-due)>=0;}
static inline bool pr_tcp_again(void){return errno==EAGAIN||errno==EWOULDBLOCK||errno==EINTR;}
static inline bool pr_tcp_nonblocking(int fd){int flags=fcntl(fd,F_GETFL,0);return flags>=0&&fcntl(fd,F_SETFL,flags|O_NONBLOCK)==0;}
static inline pr_tcp_client_t *pr_tcp_find(prb_tcp_t *t,uint16_t id){
    if(!id)return NULL;
    for(unsigned i=0;i<PR_TCP_CLIENTS;i++)if(t->client[i].fd>=0&&t->client[i].id==id)return &t->client[i];
    return NULL;
}
static inline void pr_tcp_drop(prb_tcp_t *t,pr_tcp_client_t *c){
    if(c->fd>=0)close(c->fd);
    if(t->active==c->id)t->active=0;
    c->fd=-1;c->id=c->rx_n=c->tx_n=0;c->closing=c->fin=false;
}
static inline void prb_tcp_stop(prb_tcp_t *t){
    for(unsigned i=0;i<PR_TCP_CLIENTS;i++)pr_tcp_drop(t,&t->client[i]);
    if(t->listener>=0)close(t->listener);
    t->listener=-1;t->active=t->port=0;t->deadline=0;t->skip_once=false;t->persistent=false;
}
static inline int prb_tcp_listen(prb_tcp_t *t,uint16_t port,uint16_t seconds,uint32_t now){
    if(t->listener>=0&&t->port==port){t->persistent=seconds==PRX_MODEM_PERSIST;t->deadline=now+(uint32_t)seconds*1000u;return 0;}
    prb_tcp_stop(t);
    int fd=socket(AF_INET,SOCK_STREAM,IPPROTO_TCP);
    if(fd<0)return errno?errno:EIO;
    int one=1;
    (void)setsockopt(fd,SOL_SOCKET,SO_REUSEADDR,&one,sizeof one);
    struct sockaddr_in addr={0};addr.sin_family=AF_INET;addr.sin_port=htons(port);addr.sin_addr.s_addr=htonl(INADDR_ANY);
    if(!pr_tcp_nonblocking(fd)||bind(fd,(struct sockaddr*)&addr,sizeof addr)<0||listen(fd,PR_TCP_CLIENTS)<0){
        int e=errno?errno:EIO;close(fd);return e;
    }
    t->listener=fd;t->port=port;t->persistent=seconds==PRX_MODEM_PERSIST;t->deadline=now+(uint32_t)seconds*1000u;return 0;
}
static inline void pr_tcp_pump_client(prb_tcp_t *t,pr_tcp_client_t *c,uint32_t now){
    if(c->fd<0)return;
    if(c->tx_n){
#ifdef MSG_NOSIGNAL
        int n=(int)send(c->fd,c->tx,c->tx_n,MSG_DONTWAIT|MSG_NOSIGNAL);
#else
        int n=(int)send(c->fd,c->tx,c->tx_n,MSG_DONTWAIT);
#endif
        if(n>0){c->tx_n=(uint16_t)(c->tx_n-n);memmove(c->tx,c->tx+n,c->tx_n);c->last=now;}
        else if(n<0&&!pr_tcp_again()){pr_tcp_drop(t,c);return;}
    }
    if(c->closing){
        /* send() accepted into TCP stack, not proof of peer ACK. Normal
           graceful close allows the stack to deliver the queued bytes. */
        if(!c->tx_n){(void)shutdown(c->fd,SHUT_WR);pr_tcp_drop(t,c);return;}
    }else if(!c->fin&&c->rx_n<PR_TCP_RX){
        int n=(int)recv(c->fd,c->rx+c->rx_n,PR_TCP_RX-c->rx_n,MSG_DONTWAIT);
        if(n>0){c->rx_n=(uint16_t)(c->rx_n+n);c->last=now;}
        else if(n==0)c->fin=true;
        else if(!pr_tcp_again()){pr_tcp_drop(t,c);return;}
    }
    if((uint32_t)(now-c->last)>(c->id==t->active||c->closing?PR_TCP_IDLE_MS:PR_TCP_WAIT_MS))pr_tcp_drop(t,c);
}
static inline void prb_tcp_tick(prb_tcp_t *t,uint32_t now){
    if(t->listener<0)return;
    if(!t->persistent&&pr_tcp_due(now,t->deadline)){prb_tcp_stop(t);return;}
    for(unsigned i=0;i<PR_TCP_CLIENTS;i++)pr_tcp_pump_client(t,&t->client[i],now);
    /* Bounded accept; leave extra connections in the kernel backlog. */
    for(unsigned i=0;i<PR_TCP_CLIENTS;i++){
        pr_tcp_client_t *c=&t->client[i];
        if(c->fd>=0)continue;
        int fd=accept(t->listener,NULL,NULL);if(fd<0)break;
        if(!pr_tcp_nonblocking(fd)){close(fd);continue;}
        int one=1;(void)setsockopt(fd,IPPROTO_TCP,TCP_NODELAY,&one,sizeof one);
        do{++t->serial;}while(!t->serial||pr_tcp_find(t,t->serial));
        c->fd=fd;c->id=t->serial;c->rx_n=c->tx_n=0;c->last=now;c->fin=c->closing=false;
        pr_tcp_pump_client(t,c,now);
    }
}
/* Read-only event hint; never select or consume a socket until the host
 * issues the existing generation-bound TCP_IO transaction. */
static inline bool pr_tcp_pending(const prb_tcp_t *t){
    if(t->listener<0)return false;
    for(unsigned i=0;i<PR_TCP_CLIENTS;i++){
        const pr_tcp_client_t *c=&t->client[i];
        if(c->fd>=0&&!c->closing&&(c->rx_n||c->fin))return true;
    }
    return false;
}
static inline uint16_t pr_tcp_remaining(const prb_tcp_t *t,uint32_t now){
    if(t->listener<0)return 0;
    return t->persistent?PRX_MODEM_PERSIST:pr_tcp_due(now,t->deadline)?0:(uint16_t)((t->deadline-now+999u)/1000u);
}
static inline pr_tcp_client_t *pr_tcp_pick(prb_tcp_t *t){
    pr_tcp_client_t *c=pr_tcp_find(t,t->active);
    if(c&&!c->closing)return c;
    t->active=0;
    for(unsigned i=0;i<PR_TCP_CLIENTS;i++){
        c=&t->client[i];
        if(c->fd>=0&&!c->closing&&(c->rx_n||c->fin)){
            t->active=c->id;return c;
        }
    }
    return NULL;
}
/* All-or-nothing admission. BUSY proves no bytes were accepted and may be
 * retried; arbitrary UART timeouts never replay an uncertain socket write. */
static inline uint8_t pr_tcp_queue_block(prb_tcp_t *t,const uint8_t *p,uint16_t n,uint32_t now){
    if(n<PRB_TCP_HEAD||n>PRB_TCP_HEAD+PRB_BULK_BLOCK||(p[2]&~PRB_TCP_CLOSE))return PRB_BAD_LENGTH;
    uint16_t id=prb_u16(p);unsigned bytes=n-PRB_TCP_HEAD;
    if(!id){
        if(bytes||p[2])return PRB_BAD_VALUE;
        /* A fresh wildcard poll after selecting a socket means the owner
           lost its prior reply/session. Drop that generation rather than
           handing a partially consumed request to a new HTTP parser. */
        pr_tcp_client_t *old=pr_tcp_find(t,t->active);if(old)pr_tcp_drop(t,old);
        return PRB_OK;
    }
    pr_tcp_client_t *c=pr_tcp_find(t,id);
    if(!c||c->closing||id!=t->active)return PRB_BAD_VALUE;
    if(bytes>PR_TCP_TX-c->tx_n)return PRB_BUSY;
    if(bytes){memcpy(c->tx+c->tx_n,p+PRB_TCP_HEAD,bytes);c->tx_n=(uint16_t)(c->tx_n+bytes);c->last=now;}
    if(p[2]&PRB_TCP_CLOSE){c->closing=true;c->rx_n=0;c->last=now;t->active=0;t->skip_once=true;}
    return PRB_OK;
}
static inline uint16_t pr_tcp_read_block(prb_tcp_t *t,uint8_t *p,uint16_t cap,uint16_t min_write,uint16_t expected,uint32_t now){
    prb_tcp_tick(t,now);
    memset(p,0,PRB_TCP_HEAD);
    if(t->skip_once){t->skip_once=false;return PRB_TCP_HEAD;}
    pr_tcp_client_t *c=expected?pr_tcp_find(t,expected):pr_tcp_pick(t);
    if(!c||c->closing){if(expected){prb_put16(p,expected);p[2]=PRB_BULK_GONE;}return PRB_TCP_HEAD;}
    prb_put16(p,c->id);p[2]=(uint8_t)((c->fin&&c->rx_n<=cap?PRB_TCP_FIN:0)|(PR_TCP_TX-c->tx_n>=min_write?PRB_TCP_WRITABLE:0));
    unsigned n=c->rx_n<cap?c->rx_n:cap;
    if(n){memcpy(p+PRB_TCP_HEAD,c->rx,n);c->rx_n=(uint16_t)(c->rx_n-n);memmove(c->rx,c->rx+n,c->rx_n);c->last=now;}
    return (uint16_t)(PRB_TCP_HEAD+n);
}
static inline uint8_t prb_tcp_queue(prb_tcp_t *t,const uint8_t *p,uint8_t n,uint32_t now){
    if(n>PRB_MAX_PAYLOAD)return PRB_BAD_LENGTH;
    return pr_tcp_queue_block(t,p,n,now);
}
static inline uint8_t prb_tcp_receive(prb_tcp_t *t,uint8_t *p,uint32_t now){
    return (uint8_t)pr_tcp_read_block(t,p,PRB_TCP_RX_MAX,PRB_TCP_TX_MAX,0,now);
}
/* A bulk reply adds an explicit count of accepted bytes and close ACK.
 * Never consume a next-client request in the previous client's close reply. */
static inline uint16_t pr_tcp_bulk(prb_tcp_t *t,const uint8_t *p,uint16_t n,uint8_t *out,uint8_t *result,uint32_t now){
    uint16_t id=n>=PRB_TCP_HEAD?prb_u16(p):0;uint16_t accepted=0;
    *result=pr_tcp_queue_block(t,p,n,now);
    if(*result==PRB_OK)accepted=(uint16_t)(n-PRB_TCP_HEAD);
    if(*result==PRB_OK&&(p[2]&PRB_TCP_CLOSE)){
        prb_tcp_tick(t,now);t->skip_once=false;
        prb_put16(out,id);out[2]=PRB_BULK_CLOSE_ACK;prb_put16(out+3,accepted);return PRB_BULK_HEAD;
    }
    if(*result==PRB_BAD_VALUE&&id&&!pr_tcp_find(t,id)){
        prb_put16(out,id);out[2]=PRB_BULK_GONE;prb_put16(out+3,0);return PRB_BULK_HEAD;
    }
    uint16_t bytes=pr_tcp_read_block(t,out,PRB_BULK_BLOCK,PRB_BULK_BLOCK,id,now);
    /* Move byte stream forward two bytes to make room for accepted count. */
    memmove(out+PRB_BULK_HEAD,out+PRB_TCP_HEAD,bytes-PRB_TCP_HEAD);
    prb_put16(out+3,accepted);return (uint16_t)(bytes+2u);
}
#endif
