#ifndef PR_NETWORK_MAILBOX_H
#define PR_NETWORK_MAILBOX_H
#include "web_service.h"
/* A single request slot. Caller holds the network mutex for every phase
 * transition; while RUNNING, only Core 0 may touch the request/reply buffer.
 * Never reuse a reply for a socket whose generation has disappeared. */
enum { NET_EMPTY,NET_QUEUED,NET_RUNNING,NET_REPLY };
typedef struct {
    pr_web_t request;
    uint32_t started;
    uint16_t id;
    uint8_t phase;
} pr_net_mailbox_t;
static inline bool pr_mailbox_enqueue(pr_net_mailbox_t *m,const pr_web_t *w){
    if(m->phase!=NET_EMPTY||!w->id||w->header_n>PR_WEB_HEADER_MAX||w->body_n>sizeof w->upload)return false;
    pr_web_reset(&m->request);
    m->request.id=w->id;m->request.header_n=w->header_n;m->request.body_n=w->body_n;
    m->request.body_expected=w->body_expected;m->request.management_key=w->management_key;
    m->request.gzip_ok=w->gzip_ok;m->request.headers_done=true;
    memcpy(m->request.header,w->header,w->header_n+1u);
    memcpy(m->request.upload,w->upload,w->body_n);
    m->id=w->id;m->started=w->started;m->phase=NET_QUEUED;
    return true;
}
static inline bool pr_mailbox_matches(const pr_net_mailbox_t *m,const pr_web_t *w){
    return w->id&&w->id==m->id&&w->started==m->started&&w->deferred&&!w->abort;
}
static inline bool pr_mailbox_claim(pr_net_mailbox_t *m,const pr_web_t *w){
    if(m->phase!=NET_QUEUED)return false;
    if(!pr_mailbox_matches(m,w)){m->phase=NET_EMPTY;return false;}
    m->phase=NET_RUNNING;return true;
}
static inline void pr_mailbox_complete(pr_net_mailbox_t *m){
    if(m->phase==NET_RUNNING)m->phase=NET_REPLY;
}
static inline bool pr_mailbox_deliver(pr_net_mailbox_t *m,pr_web_t *w,uint32_t now){
    if(m->phase!=NET_REPLY)return false;
    bool same=pr_mailbox_matches(m,w);
    if(same){
        w->reply_n=m->request.reply_n;w->reply_pos=0;w->abort=m->request.abort;
        memcpy(w->reply,m->request.reply,m->request.reply_n);
        w->deferred=false;w->last_progress=now;
    }
    m->phase=NET_EMPTY;return same;
}
#endif
