#ifndef PR_BRIDGE_BAUD_H
#define PR_BRIDGE_BAUD_H
#include "bridge_link.h"
/* The fixed ESP32 bridge ACKs PRX_UART at the old speed, then switches
 * after 60 ms. A framed HELLO must confirm within its 3 s watchdog.
 * This host state machine never retries a mutating application command. */
enum {PR_BAUD_IDLE,PR_BAUD_INFO,PR_BAUD_ACK,PR_BAUD_SETTLE,PR_BAUD_CONFIRM,
      PR_BAUD_REVERT_WAIT,PR_BAUD_BASE_PROBE,PR_BAUD_TARGET_PROBE,PR_BAUD_SILENCE,PR_BAUD_FINAL_BASE,PR_BAUD_RECOVER,PR_BAUD_ATTACH};
#define PR_BAUD_HIGH 921600u
#define PR_BAUD_MID 460800u
#define PR_BAUD_ACK_MS 1000u
#define PR_BAUD_PROBE_MS 1100u
typedef void (*pr_baud_set_fn)(uint32_t rate);
static inline uint32_t prb_current_baud(const prb_link_t *l){return l->baud?l->baud:PRB_BAUD;}
static inline uint32_t prb_desired_baud(const prb_link_t *l){return l->baud_limit==0?PR_BAUD_HIGH:l->baud_limit==1?PR_BAUD_MID:PRB_BAUD;}
static inline void prb_baud_wire(prb_link_t *l,uint32_t rate,pr_baud_set_fn set){
    if(l->wire_baud!=rate){set(rate);l->wire_baud=rate;}
    memset(&l->parser,0,sizeof l->parser);
}
static inline void prb_baud_abort(prb_link_t *l){
    l->pending=false;l->online=false;l->tx_n=l->tx_pos=l->wake_phase=0;
    l->baud_reply_len=0;memset(l->tx,0,sizeof l->tx);memset(&l->parser,0,sizeof l->parser);
}
static inline bool prb_baud_ack(const prb_link_t *l,uint8_t op){
    return !l->pending&&l->online&&l->baud_reply_seq==l->seq&&l->baud_reply_op==op&&
           l->baud_reply_len>=PRB_STATUS_SIZE&&l->baud_reply[0]==PRB_OK;
}
static inline bool prb_baud_wait(prb_link_t *l,uint32_t now){
    if(!l->pending)return false;
    if(!prb_due(now,l->baud_deadline))return true;
    prb_baud_abort(l);return false;
}
static inline void prb_baud_probe(prb_link_t *l,uint8_t phase,uint32_t now){
    l->baud_phase=phase;l->baud_deadline=now+PR_BAUD_PROBE_MS;
    (void)prb_request_raw(l,PRB_HELLO,NULL,0,now);
}
static inline void prb_baud_switch(prb_link_t *l,uint32_t rate,uint32_t now){
    uint8_t d[5]={PRX_UART};prb_put32(d+1,rate);
    l->baud_phase=PR_BAUD_ACK;l->baud_target=rate;l->baud_tries=0;l->baud_attempt_at=now;
    l->baud_deadline=now+PR_BAUD_ACK_MS;
    (void)prb_request_raw(l,PRB_EXT,d,sizeof d,now);
}
static inline void prb_baud_finish(prb_link_t *l,uint32_t rate,bool done){
    l->baud=rate;l->wire_baud=rate;l->baud_phase=PR_BAUD_IDLE;l->baud_done=done;
}
static inline void prb_baud_lower_limit(prb_link_t *l,uint32_t failed){
    ++l->baud_failures;
    if(failed>=PR_BAUD_HIGH&&l->baud_limit<1)l->baud_limit=1;
    else if(failed==PR_BAUD_MID)l->baud_limit=2;
}
static inline void prb_baud_revert(prb_link_t *l,uint32_t now){
    /* Wait long enough for the S3 unconfirmed-rate watchdog, even when
       the original switch ACK was lost. */
    prb_baud_abort(l);l->baud_phase=PR_BAUD_REVERT_WAIT;
    l->baud_deadline=now+3400u;
}
/* True means the negotiation owns the UART for this pass. Only called
 * by the hardware pump, after consuming received frames. */
static inline bool prb_baud_tick(prb_link_t *l,uint32_t now,bool fast,pr_baud_set_fn set){
    if(!l->enabled)return false;
    if(!l->wire_baud)l->wire_baud=PRB_BAUD;
    if(!l->baud)l->baud=PRB_BAUD;
    switch(l->baud_phase){
    case PR_BAUD_IDLE:
        if(l->pending||l->sleeping)return false;
        if(!l->online&&l->wire_baud!=PRB_BAUD){
            l->baud_target=l->wire_baud;l->baud_tries=0;
            prb_baud_lower_limit(l,l->wire_baud);
            prb_baud_probe(l,PR_BAUD_RECOVER,now);return true;
        }
        if(!l->online||l->remote.power!=PRB_ACTIVE)return false;
        /* One capability exchange per powered link, even for BLE-only
           use. Keep the established baud policy independent of modem mode. */
        if(!l->ext_checked&&!l->queued_op&&!l->close_requested&&(fast||l->baud_limit>=2)){
            uint8_t op=PRX_INFO;l->baud_phase=PR_BAUD_INFO;l->baud_deadline=now+PR_BAUD_ACK_MS;
            (void)prb_request_raw(l,PRB_EXT,&op,1,now);return true;
        }
        if(prb_modem_available(l)&&!l->modem&&!l->modem_attempted&&!l->queued_op&&!l->close_requested){
            uint8_t op=PRX_MODEM_ATTACH;l->modem_attempted=true;
            l->baud_phase=PR_BAUD_ATTACH;l->baud_deadline=now+PR_BAUD_ACK_MS;
            (void)prb_request_raw(l,PRB_EXT,&op,1,now);return true;
        }
        if(!fast){
            if(l->wire_baud!=PRB_BAUD){prb_baud_switch(l,PRB_BAUD,now);return true;}
            l->baud_done=false;return false;
        }
        if(l->baud_done||l->queued_op)return false;
        if(!l->ext_v1||!(l->ext_features&PRX_F_BAUD)||prb_desired_baud(l)==l->wire_baud){
            l->baud_done=true;return false;
        }
        prb_baud_switch(l,prb_desired_baud(l),now);return true;
    case PR_BAUD_INFO:
        if(prb_baud_wait(l,now))return true;
        /* Legacy/unsupported bridge: never change its rate. Probe base
           again only if the information request actually timed out. */
        if(!l->online){l->baud_done=true;l->ext_checked=true;l->ext_v1=false;prb_baud_probe(l,PR_BAUD_FINAL_BASE,now);return true;}
        if(!prb_baud_ack(l,PRB_EXT)||!l->ext_v1||!(l->ext_features&PRX_F_BAUD)){
            l->baud_done=true;l->baud_phase=PR_BAUD_IDLE;return true;
        }
        l->baud_phase=PR_BAUD_IDLE;return true;
    case PR_BAUD_ATTACH:
        if(prb_baud_wait(l,now))return true;
        if(!l->online){prb_baud_probe(l,PR_BAUD_FINAL_BASE,now);return true;}
        if(prb_baud_ack(l,PRB_EXT)&&l->baud_reply_len==15u&&l->baud_reply[14]==PRX_MODEM_ATTACH){
            l->modem=true;l->detail_polled=now-PRX_MODEM_HEALTH_MS;
        }
        l->baud_phase=PR_BAUD_IDLE;return true;
    case PR_BAUD_ACK:
        if(prb_baud_wait(l,now))return true;
        if(prb_baud_ack(l,PRB_EXT)&&l->baud_reply_len==23u&&l->baud_reply[14]==PRX_UART&&
           prb_u32(l->baud_reply+15)==l->baud_target&&prb_u16(l->baud_reply+19)==60u&&prb_u16(l->baud_reply+21)==3000u){
            l->baud_phase=PR_BAUD_SETTLE;l->baud_deadline=now+140u;return true;
        }
        if(l->online&&l->baud_reply_len>=PRB_STATUS_SIZE&&l->baud_reply[0]!=PRB_OK&&l->baud_target!=PRB_BAUD){
            prb_baud_lower_limit(l,l->baud_target);l->baud_phase=PR_BAUD_IDLE;return true;
        }
        prb_baud_lower_limit(l,l->baud_target);prb_baud_revert(l,now);return true;
    case PR_BAUD_SETTLE:
        if(!prb_due(now,l->baud_deadline))return true;
        prb_baud_wire(l,l->baud_target,set);prb_baud_probe(l,PR_BAUD_CONFIRM,now);return true;
    case PR_BAUD_CONFIRM:
    case PR_BAUD_RECOVER:
        if(prb_baud_wait(l,now))return true;
        if(prb_baud_ack(l,PRB_HELLO)){
            /* A recovered high-speed link is known but not necessarily
               stable; request the next lower speed before new traffic. */
            bool recovered=l->baud_phase==PR_BAUD_RECOVER;
            prb_baud_finish(l,l->wire_baud,!recovered);return true;
        }
        if(!l->baud_tries++){prb_baud_probe(l,l->baud_phase,now);return true;}
        prb_baud_lower_limit(l,l->baud_target);prb_baud_revert(l,now);return true;
    case PR_BAUD_REVERT_WAIT:
        if(!prb_due(now,l->baud_deadline))return true;
        prb_baud_wire(l,PRB_BAUD,set);prb_baud_probe(l,PR_BAUD_BASE_PROBE,now);return true;
    case PR_BAUD_BASE_PROBE:
        if(prb_baud_wait(l,now))return true;
        if(prb_baud_ack(l,PRB_HELLO)){prb_baud_finish(l,PRB_BAUD,l->baud_limit>=2);return true;}
        /* The S3 might have accepted HELLO but its ACK got lost. Try
           its last target once, then allow the entire bridge lease to
           elapse with no traffic, forcing the peer back to 115200. */
        if(l->baud_target!=PRB_BAUD){prb_baud_wire(l,l->baud_target,set);prb_baud_probe(l,PR_BAUD_TARGET_PROBE,now);return true;}
        l->baud_phase=PR_BAUD_SILENCE;l->baud_deadline=now+PRB_LEASE_MS+1000u;return true;
    case PR_BAUD_TARGET_PROBE:
        if(prb_baud_wait(l,now))return true;
        if(prb_baud_ack(l,PRB_HELLO)){prb_baud_finish(l,l->wire_baud,false);return true;}
        l->baud_phase=PR_BAUD_SILENCE;l->baud_deadline=now+PRB_LEASE_MS+1000u;return true;
    case PR_BAUD_SILENCE:
        if(!prb_due(now,l->baud_deadline))return true;
        l->baud_limit=2;prb_baud_wire(l,PRB_BAUD,set);prb_baud_probe(l,PR_BAUD_FINAL_BASE,now);return true;
    case PR_BAUD_FINAL_BASE:
        if(prb_baud_wait(l,now))return true;
        if(!prb_baud_ack(l,PRB_HELLO)){l->online=false;l->timed_out=true;}
        prb_baud_finish(l,PRB_BAUD,true);return true;
    default:l->baud_phase=PR_BAUD_IDLE;return false;
    }
}
#endif
