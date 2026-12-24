#ifndef PR_HID_TRANSACTION_POLICY_H
#define PR_HID_TRANSACTION_POLICY_H
/* Pure modem-owned transaction bookkeeping, no IDF or dynamic allocation. */
#include "bridge_v1.h"
#include "ble_session_policy.h"
#define PR_HID_TX_POLL_GUARD_MS 1500u
#define PR_HID_TX_PRESS_MS 30u
#define PR_HID_TX_TRIES 3u
enum {HT_SELECT,HT_WAIT_LINK,HT_PRESS_JOB,HT_RELEASE_DUE,HT_RELEASE_JOB};
typedef struct {
    uint32_t token,deadline,last_poll,due,generation;
    uint16_t handle;
    uint8_t state,reason,phase,attempts,release_attempts,len,route[16];
    bool polled,cancel;
} pr_hid_tx_t;
static inline bool pr_hid_tx_pending(const pr_hid_tx_t *t){return t->state==PRX_HID_PENDING;}
static inline bool pr_hid_tx_prepare(const pr_hid_tx_t *t){return t->len==7;}
static inline bool pr_hid_tx_route_valid(const uint8_t *p,uint8_t n){
    if(!p||(n!=7&&n!=10&&n!=16)||p[0]>3||!pr_hid_nonzero(p+1,6))return false;
    return n==7||(pr_hid_report_valid(p[7],p+8,n-8)&&pr_hid_nonzero(p+8,n-8));
}
static inline void pr_hid_tx_finish(pr_hid_tx_t *t,uint8_t state,uint8_t why){t->state=state;t->reason=why;}
static inline bool pr_hid_tx_same(const pr_hid_tx_t *t,const uint8_t*p,uint8_t n){
    return t->len==n&&!memcmp(t->route,p,n);
}
static inline bool pr_hid_tx_peer(const pr_hid_tx_t *t,const uint8_t*p){
    return pr_ble_identity_equal(t->route[0],t->route+1,p[0],p+1);
}
static inline uint8_t pr_hid_tx_begin(pr_hid_tx_t*t,uint32_t token,const uint8_t *route,uint8_t n,uint32_t now){
    if(!token||!pr_hid_tx_route_valid(route,n))return PRB_BAD_VALUE;
    if(t->token==token)return pr_hid_tx_same(t,route,n)?PRB_OK:PRB_BAD_VALUE;
    if(pr_hid_tx_pending(t)&&!pr_hid_tx_prepare(t))return PRB_BUSY;
    /* A prepare contains no report and may be superseded by a real key.
     * Keep a matching in-flight advertisement instead of restarting it. */
    bool keep=pr_hid_tx_pending(t)&&!t->cancel&&pr_hid_tx_prepare(t)&&pr_hid_tx_peer(t,route)&&t->phase==HT_WAIT_LINK;
    uint8_t tries=keep?t->attempts:0;
    *t=(pr_hid_tx_t){.token=token,.state=PRX_HID_PENDING,.phase=keep?HT_WAIT_LINK:HT_SELECT,
        .attempts=tries,.len=n,.last_poll=now,.deadline=now+(n==7?PRX_HID_PREPARE_LIMIT_MS:PRX_HID_TX_LIMIT_MS)};
    memcpy(t->route,route,n);return PRB_OK;
}
static inline void pr_hid_tx_poll(pr_hid_tx_t*t,uint32_t now){if(pr_hid_tx_pending(t)){t->polled=true;t->last_poll=now;}}
static inline bool pr_hid_tx_expired(const pr_hid_tx_t*t,uint32_t now){
    return pr_ble_due(now,t->deadline)||(!pr_hid_tx_prepare(t)&&(uint32_t)(now-t->last_poll)>=PR_HID_TX_POLL_GUARD_MS);
}
static inline bool pr_hid_tx_press_allowed(const pr_hid_tx_t*t,uint32_t now){
    return pr_hid_tx_pending(t)&&!pr_hid_tx_prepare(t)&&t->polled&&!t->cancel&&!pr_hid_tx_expired(t,now);
}
static inline void pr_hid_tx_reply(const pr_hid_tx_t*t,uint8_t*out){
    prb_put32(out,t->token);out[4]=t->state;out[5]=t->reason;
}
#endif
