#ifndef PR_BLE_SESSION_POLICY_H
#define PR_BLE_SESSION_POLICY_H
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

/* One explicitly requested BLE session. Retry only when GAP confirms that
 * an attempt ended; never retry a GATT write or a pairing rejection. */
enum {PR_BLE_RETRY_NONE,PR_BLE_RETRY_CENTRAL,PR_BLE_RETRY_HID};
#define PR_BLE_RETRY_MAX 3u
#define PR_BLE_STABLE_MS 5000u
#define PR_HID_HOLD_MAX_MS 2000u
#define PR_HID_RELEASE_RETRY_MS 50u
#define PR_HID_RELEASE_MAX 5u
typedef struct {uint8_t kind,attempts;bool pending,connected;uint32_t due,connected_at;} pr_ble_retry_t;
static inline bool pr_ble_due(uint32_t now,uint32_t due){return (int32_t)(now-due)>=0;}
static inline void pr_ble_retry_reset(pr_ble_retry_t *s,uint8_t kind){*s=(pr_ble_retry_t){.kind=kind};}
static inline void pr_ble_retry_connected(pr_ble_retry_t *s,uint32_t now){s->connected=true;s->connected_at=now;s->pending=false;}
static inline bool pr_ble_retry_schedule(pr_ble_retry_t *s,uint32_t now){
    if(s->pending)return true;
    if(s->kind==PR_BLE_RETRY_NONE)return false;
    if(s->connected&&(uint32_t)(now-s->connected_at)>=PR_BLE_STABLE_MS)s->attempts=0;
    s->connected=false;
    if(s->attempts>=PR_BLE_RETRY_MAX)return false;
    s->due=now+(500u<<s->attempts);++s->attempts;s->pending=true;return true;
}
static inline bool pr_ble_retry_take(pr_ble_retry_t *s,uint32_t now){
    if(!s->pending||!pr_ble_due(now,s->due))return false;
    s->pending=false;return true;
}
static inline bool pr_ble_identity_equal(uint8_t at,const uint8_t *a,uint8_t bt,const uint8_t *b){
    return at<=3u&&bt<=3u&&(at&1u)==(bt&1u)&&!memcmp(a,b,6u);
}
/* Preserve the published report format: 8-byte keyboard and 2-byte
 * consumer report, report ID carried separately by the bridge. */
static inline unsigned pr_hid_report_size(unsigned i){return i==0?8u:i==1?2u:0u;}
static inline bool pr_hid_report_valid(unsigned i,const uint8_t *p,unsigned n){
    if(!p||!pr_hid_report_size(i)||n!=pr_hid_report_size(i))return false;
    if(i==1)return ((unsigned)p[0]|((unsigned)p[1]<<8))<=0x3ffu;
    if(p[1])return false;
    for(unsigned k=2;k<8;++k)if(p[k]>0x65u)return false;
    return true;
}
static inline bool pr_hid_nonzero(const uint8_t *p,unsigned n){for(unsigned k=0;k<n;++k)if(p[k])return true;return false;}
typedef struct {bool held;uint8_t attempts;uint32_t due;} pr_hid_guard_t;
static inline void pr_hid_report_note(pr_hid_guard_t *g,const uint8_t *p,unsigned n,uint32_t now){
    *g=(pr_hid_guard_t){.held=pr_hid_nonzero(p,n),.due=now+PR_HID_HOLD_MAX_MS};
}
static inline bool pr_hid_release_due(const pr_hid_guard_t *g,uint32_t now){return g->held&&pr_ble_due(now,g->due);}
/* Return false after the final failed release so caller can disconnect
 * safely rather than retry a held key indefinitely. */
static inline bool pr_hid_release_retry(pr_hid_guard_t *g,uint32_t now){
    if(++g->attempts>=PR_HID_RELEASE_MAX)return false;
    g->due=now+PR_HID_RELEASE_RETRY_MS;return true;
}
#endif
