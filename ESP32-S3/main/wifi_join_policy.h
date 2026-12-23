#ifndef PR_WIFI_JOIN_POLICY_H
#define PR_WIFI_JOIN_POLICY_H
#include <stdint.h>
#include <stdbool.h>
/* Existing PRB1 status/error word, no command or framing ABI change.
 * Keep total recovery below Studio's 42s, route's 45s and LAN's 50s.
 * Each attempt gets a fresh phase deadline, clipped by the absolute budget. */
#define PR_WIFI_ASSOCIATING 0x50570101u
#define PR_WIFI_DHCP_WAIT 0x50570102u
#define PR_WIFI_RETRY_WAIT 0x50570103u
#define PR_WIFI_ASSOC_TIMEOUT 0x50570104u
#define PR_WIFI_DHCP_TIMEOUT 0x50570105u
#define PR_WIFI_JOIN_MS 12000u
#define PR_WIFI_DHCP_MS 14000u
#define PR_WIFI_OVERALL_MS 38000u
#define PR_WIFI_RETRY_MS 750u
#define PR_WIFI_MAX_ATTEMPTS 3u
#define PR_WIFI_SAMPLE_MS 200u
#define PR_WIFI_STABLE_MS 4000u

typedef struct {
    uint32_t deadline,overall,retry_at,last_error;
    uint8_t attempts;
    bool associated,retry,handshake_retried;
} pr_wifi_join_t;
static inline bool pr_wifi_due(uint32_t now,uint32_t at){return (int32_t)(now-at)>=0;}
static inline uint32_t pr_wifi_clip(uint32_t at,uint32_t overall){return pr_wifi_due(at,overall)?overall:at;}
static inline void pr_wifi_join_begin(pr_wifi_join_t *j,uint32_t now){
    *j=(pr_wifi_join_t){.deadline=now+PR_WIFI_JOIN_MS,.overall=now+PR_WIFI_OVERALL_MS,.attempts=1};
}
static inline void pr_wifi_join_recover(pr_wifi_join_t *j,uint32_t now){
    pr_wifi_join_begin(j,now);j->attempts=0;
}
static inline void pr_wifi_join_associated(pr_wifi_join_t *j,uint32_t now){
    if(!j->associated&&!j->retry){
        j->associated=true;j->deadline=pr_wifi_clip(now+PR_WIFI_DHCP_MS,j->overall);
    }
}
/* Duplicate disconnect notifications during backoff are ignored by the
 * caller. A timed-out phase can be retried, but never past the total budget. */
static inline bool pr_wifi_join_retry(pr_wifi_join_t *j,uint32_t now,bool transient,uint32_t reason){
    if(!transient)return false;
    if(j->retry)return true;
    uint32_t delay=PR_WIFI_RETRY_MS*(j->attempts?j->attempts:1u);
    if(j->attempts>=PR_WIFI_MAX_ATTEMPTS||pr_wifi_due(now+delay,j->overall))return false;
    j->last_error=reason;
    j->associated=false;j->retry=true;j->retry_at=now+delay;j->deadline=j->overall;
    return true;
}
static inline bool pr_wifi_join_attempt(pr_wifi_join_t *j,uint32_t now){
    if(!j->retry||!pr_wifi_due(now,j->retry_at)||pr_wifi_due(now,j->overall))return false;
    j->retry=false;++j->attempts;j->associated=false;
    j->deadline=pr_wifi_clip(now+PR_WIFI_JOIN_MS,j->overall);return true;
}
/* Handshake loss may be weak RF or a bad password. Allow one bounded
 * reattempt without changing the configured authentication requirements. */
static inline bool pr_wifi_join_handshake(pr_wifi_join_t *j){
    if(j->handshake_retried)return false;
    j->handshake_retried=true;return true;
}
static inline uint32_t pr_wifi_join_state(const pr_wifi_join_t *j){return j->retry?PR_WIFI_RETRY_WAIT:j->associated?PR_WIFI_DHCP_WAIT:PR_WIFI_ASSOCIATING;}
static inline uint32_t pr_wifi_join_timeout(const pr_wifi_join_t *j,uint32_t now){
    if(j->retry)return pr_wifi_due(now,j->overall)?(j->last_error?j->last_error:PR_WIFI_ASSOC_TIMEOUT):0u;
    return pr_wifi_due(now,j->deadline)?(j->associated?PR_WIFI_DHCP_TIMEOUT:PR_WIFI_ASSOC_TIMEOUT):0u;
}

/* One coherent callback mailbox. The UART task owns the join policy;
 * the IDF event task only posts flags under the platform's critical section.
 * IP loss is not a Wi-Fi disconnect, and a delayed IP loss must not erase
 * a subsequent association notification. Reset/disable on off and new attempt. */
typedef struct {
    bool enabled,associated,got_ip,disconnected,lost_ip;
    int reason;
} pr_wifi_events_t;
enum {PR_WIFI_EVENT_ASSOC,PR_WIFI_EVENT_IP,PR_WIFI_EVENT_DISCONNECT,PR_WIFI_EVENT_IP_LOST};
static inline void pr_wifi_events_reset(pr_wifi_events_t *e,bool enabled){*e=(pr_wifi_events_t){.enabled=enabled};}
static inline void pr_wifi_events_post(pr_wifi_events_t *e,unsigned event,int reason){
    if(!e->enabled)return;
    switch(event){
    case PR_WIFI_EVENT_ASSOC:e->associated=true;break;
    case PR_WIFI_EVENT_IP:e->got_ip=true;break;
    case PR_WIFI_EVENT_DISCONNECT:
        e->disconnected=true;e->reason=reason;e->associated=false;e->got_ip=false;break;
    case PR_WIFI_EVENT_IP_LOST:e->lost_ip=true;break;
    }
}
static inline pr_wifi_events_t pr_wifi_events_take(pr_wifi_events_t *e){
    pr_wifi_events_t snapshot=*e;pr_wifi_events_reset(e,e->enabled);return snapshot;
}
#endif
