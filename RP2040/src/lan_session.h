#ifndef PR_LAN_SESSION_H
#define PR_LAN_SESSION_H
#include "bridge_link.h"
#include "wifi_session.h"
#define PR_LAN_PORT 80u
#define PR_LAN_SECONDS 300u
#define PR_LAN_TIMEOUT_MS 50000u
enum {PR_LAN_IDLE,PR_LAN_JOIN,PR_LAN_LISTEN,PR_LAN_READY,PR_LAN_STOP,PR_LAN_FAILED,PR_LAN_RECOVER};
typedef struct {
    uint8_t stage,op,seq,recoveries;bool waiting,tried,managed;
    uint32_t started,error,renew_at,stable_since,recover_at,total_recoveries,last_error;
} pr_lan_t;
static inline bool pr_lan_busy(const pr_lan_t *s){return s->stage==PR_LAN_JOIN||s->stage==PR_LAN_LISTEN||s->stage==PR_LAN_STOP||s->stage==PR_LAN_RECOVER;}
static inline bool pr_lan_requested(const pr_lan_t *s){return s->stage==PR_LAN_READY||s->stage==PR_LAN_JOIN||s->stage==PR_LAN_LISTEN||s->stage==PR_LAN_RECOVER;}
static inline void pr_lan_begin(pr_lan_t *s,uint32_t now){*s=(pr_lan_t){.stage=PR_LAN_JOIN,.started=now};}
static inline void pr_lan_stop(pr_lan_t *s,uint32_t now){s->stage=PR_LAN_STOP;s->started=now;s->waiting=false;s->tried=false;s->error=0;}
static inline void pr_lan_fail(pr_lan_t *s,uint32_t error){s->stage=PR_LAN_FAILED;s->error=error;s->last_error=error;s->waiting=false;}
static inline void pr_lan_request(pr_lan_t *s,prb_link_t *l,uint8_t op,const uint8_t *d,uint8_t n,uint32_t now){
    if(prb_request(l,op,d,n,now)){s->waiting=true;s->op=op;s->seq=l->seq;}
}
static inline void pr_lan_recover(pr_lan_t *s,uint32_t now,uint32_t error){
    /* Only recover a session the user previously requested. Bound repeated
       failures, but allow a new recovery budget after stable operation. */
    s->last_error=error;
    if(s->recoveries>=3u){pr_lan_fail(s,error);return;}
    ++s->recoveries;++s->total_recoveries;
    s->stage=PR_LAN_RECOVER;s->waiting=false;s->tried=false;s->started=now;s->recover_at=now+1000u;
}
static inline void pr_lan_error(pr_lan_t *s,uint32_t now,uint32_t error){
    if(s->stage==PR_LAN_RECOVER||(s->stage==PR_LAN_LISTEN&&s->recoveries))pr_lan_recover(s,now,error);
    else pr_lan_fail(s,error);
}
/* High-level request and outcome observation. No lease renewal and no
 * host-driven Wi-Fi reconnect in negotiated modem mode. UART recovery is
 * still independent and bounded; a lost bridge never repeats a mutation. */
static inline void pr_lan_modem_tick(pr_lan_t *s,prb_link_t *l,const pr_wifi_session_t *wifi,uint32_t now){
    if(s->stage==PR_LAN_IDLE||s->stage==PR_LAN_FAILED)return;
    if(s->stage==PR_LAN_READY&&!s->managed){
        /* A legacy listener opened prior to attach (e.g. Studio) can be
           adopted with an idempotent same-port persistent listen. */
        s->stage=PR_LAN_JOIN;s->started=now;s->tried=false;s->waiting=false;
    }
    if(s->stage==PR_LAN_READY){
        if(l->online&&l->remote.wifi==PRB_CONNECTED&&l->detail.lan_seconds==PRX_MODEM_PERSIST)return;
        s->stage=PR_LAN_RECOVER;s->started=now;s->last_error=l->remote.error;s->total_recoveries++;
    }
    if((uint32_t)(now-s->started)>PR_LAN_TIMEOUT_MS){pr_lan_fail(s,0x50570201u);return;}
    if(s->waiting){
        if(l->pending&&l->seq==s->seq&&l->op==s->op)return;
        if(!l->online||l->reply_seq!=s->seq||l->reply_op!=s->op||
           !l->reply_len||l->reply_data[0]!=PRB_OK){pr_lan_fail(s,l->remote.error?l->remote.error:0x50570202u);return;}
        s->waiting=false;
        if(s->op==PRB_WIFI_OFF){s->stage=PR_LAN_IDLE;s->managed=false;return;}
        if(s->op==PRB_EXT||s->op==PRB_TCP_LISTEN)s->stage=PR_LAN_LISTEN;
    }
    if(s->stage==PR_LAN_STOP){
        /* Do not mistake a stale OFF snapshot for a completed stop while
           a connect or listener command is still in flight. */
        if(l->pending||l->queued_op)return;
        if(l->online&&l->remote.wifi==PRB_OFF){s->stage=PR_LAN_IDLE;s->managed=false;return;}
        if(l->online&&!l->pending&&!l->queued_op&&!l->closing&&!l->sleeping)
            pr_lan_request(s,l,PRB_WIFI_OFF,NULL,0,now);
        return;
    }
    if(l->online&&l->remote.wifi==PRB_CONNECTED&&l->detail.lan_seconds==PRX_MODEM_PERSIST){
        s->stage=PR_LAN_READY;s->managed=true;s->error=0;s->stable_since=now;return;
    }
    if(s->managed||s->stage==PR_LAN_RECOVER){
        /* Connecting and listener restoration belong to the ESP32. Its
           terminal failure is visible; never restart an uncertain join. */
        if(l->online&&(l->remote.wifi==PRB_ERROR||l->remote.wifi==PRB_OFF))
            pr_lan_fail(s,l->remote.error?l->remote.error:0x50570208u);
        return;
    }
    if(!l->enabled||!l->online||l->pending||l->queued_op||l->closing||l->close_requested||l->sleeping)return;
    if(l->remote.power!=PRB_ACTIVE){uint8_t v=PRB_ACTIVE;pr_lan_request(s,l,PRB_POWER,&v,1,now);return;}
    if(l->remote.wifi==PRB_CONNECTED){
        uint8_t p[4];prb_put16(p,PR_LAN_PORT);prb_put16(p+2,PRX_MODEM_PERSIST);
        pr_lan_request(s,l,PRB_TCP_LISTEN,p,sizeof p,now);
    }else{
        if(!pr_wifi_session_valid(wifi->data,wifi->len)){pr_lan_fail(s,0x50570204u);return;}
        uint8_t p[3+sizeof wifi->data]={PRX_MODEM_LAN};prb_put16(p+1,PR_LAN_PORT);
        memcpy(p+3,wifi->data,wifi->len);
        pr_lan_request(s,l,PRB_EXT,p,(uint8_t)(3u+wifi->len),now);
    }
    if(s->waiting){s->managed=true;s->stage=PR_LAN_LISTEN;}
}
static inline void pr_lan_tick(pr_lan_t *s,prb_link_t *l,const pr_wifi_session_t *wifi,uint32_t now){
    /* HELLO temporarily marks online=false during an intentional rate
       switch. Do not treat negotiation as a Wi-Fi disconnection. */
    if(prb_baud_busy(l))return;
    if(l->modem||s->managed){pr_lan_modem_tick(s,l,wifi,now);return;}
    if(s->stage==PR_LAN_READY){
        if(!l->online||l->remote.wifi!=PRB_CONNECTED||!l->detail.lan_seconds){
            pr_lan_recover(s,now,!l->online?0x50570207u:l->remote.error?l->remote.error:0x50570208u);return;
        }
        if((uint32_t)(now-s->stable_since)>=90000u)s->recoveries=0;
        /* Same-port refresh extends the internal watchdog, not a user
           connection timeout. Give renewals priority over HTTP polling. */
        if(l->detail.lan_seconds<90u&&!l->pending&&!l->queued_op&&!l->closing&&!l->close_requested&&!l->sleeping&&(uint32_t)(now-s->renew_at)>=5000u){
            uint8_t d[4];prb_put16(d,PR_LAN_PORT);prb_put16(d+2,PR_LAN_SECONDS);
            if(prb_request(l,PRB_TCP_LISTEN,d,sizeof d,now))s->renew_at=now;
        }
        return;
    }
    if(!pr_lan_busy(s))return;
    if((uint32_t)(now-s->started)>PR_LAN_TIMEOUT_MS){pr_lan_error(s,now,0x50570201u);return;}
    if(s->waiting){
        /* Core 1 may already have started a TCP/detail poll when Core 0
           observes the correlated control ACK. Do not wait for that poll. */
        if(l->pending&&l->seq==s->seq&&l->op==s->op)return;
        if(!l->online||l->timed_out||l->reply_seq!=s->seq||l->reply_op!=s->op||!l->reply_len||l->reply_data[0]!=PRB_OK){pr_lan_error(s,now,l->remote.error?l->remote.error:0x50570202u);return;}
        s->waiting=false;
        if(s->op==PRB_WIFI_OFF){s->stage=PR_LAN_IDLE;return;}
        if(s->op==PRB_TCP_LISTEN){s->stage=PR_LAN_LISTEN;}
    }
    if(s->stage==PR_LAN_STOP&&l->online&&l->remote.wifi==PRB_OFF){s->stage=PR_LAN_IDLE;return;}
    if(s->stage==PR_LAN_LISTEN&&l->enabled&&l->online&&l->remote.wifi==PRB_CONNECTED&&l->detail.lan_seconds&&!l->closing&&!l->close_requested){
        s->stage=PR_LAN_READY;s->stable_since=now;s->error=0;return;
    }
    if(!l->enabled||!l->online||l->sleeping||l->closing||l->close_requested||l->pending||l->queued_op)return;
    if(s->stage==PR_LAN_STOP){pr_lan_request(s,l,PRB_WIFI_OFF,NULL,0,now);return;}
    if(!(l->remote.caps&PRB_CAP_TCP)){pr_lan_fail(s,0x50570203u);return;}
    if(s->stage==PR_LAN_RECOVER&&!prb_due(now,s->recover_at))return;
    if(l->remote.power!=PRB_ACTIVE){uint8_t mode=PRB_ACTIVE;pr_lan_request(s,l,PRB_POWER,&mode,1,now);return;}
    if(s->stage==PR_LAN_LISTEN){
        if(l->remote.wifi!=PRB_CONNECTED){pr_lan_error(s,now,l->remote.error?l->remote.error:0x50570208u);return;}
        (void)prb_request(l,PRB_DETAIL,NULL,0,now);return;
    }
    if(l->remote.wifi==PRB_CONNECTED){
        uint8_t d[4];prb_put16(d,PR_LAN_PORT);prb_put16(d+2,PR_LAN_SECONDS);
        pr_lan_request(s,l,PRB_TCP_LISTEN,d,sizeof d,now);
        if(s->waiting)l->detail.lan_seconds=0; /* require fresh listener state */
        return;
    }
    /* Let the ESP32 finish its own association retry before asking again. */
    if(l->remote.wifi==PRB_CONNECTING||l->remote.wifi==PRB_STARTING)return;
    if(s->tried||!pr_wifi_session_valid(wifi->data,wifi->len)){pr_lan_error(s,now,l->remote.error?l->remote.error:0x50570204u);return;}
    if(l->remote.wifi==PRB_SCANNING){pr_lan_error(s,now,0x50570205u);return;}
    pr_lan_request(s,l,PRB_WIFI_CONNECT,wifi->data,wifi->len,now);if(s->waiting)s->tried=true;
}
#endif
