#ifndef PR_MODEM_POWER_POLICY_H
#define PR_MODEM_POWER_POLICY_H
#include <stdbool.h>
#include <stdint.h>
/* The live bridge lease is independent of radio traffic. Never fall asleep
 * behind an attached host's back. Failed explicit/expiry shutdowns retry
 * promptly after the host releases the transport, with capped backoff. */
typedef struct { bool pending; uint32_t due,delay; } prb_suspend_retry_t;
static inline void prb_suspend_clear(prb_suspend_retry_t *r){
    r->pending=false;r->delay=0;
}
static inline void prb_suspend_fail(prb_suspend_retry_t *r,uint32_t now){
    r->delay=r->delay?(r->delay<8000u?r->delay*2u:8000u):1000u;
    r->due=now+r->delay;r->pending=true;
}
static inline bool prb_suspend_due(const prb_suspend_retry_t *r,uint32_t now){
    return r->pending&&(int32_t)(now-r->due)>=0;
}
/* Hold max CPU clock for a short, wrap-safe tail after actual UART work;
 * status polling never refreshes Wi-Fi or BLE radio leases. */
typedef struct { bool seen;uint32_t at; } prb_cpu_tail_t;
static inline void prb_cpu_note(prb_cpu_tail_t *t,uint32_t now){t->seen=true;t->at=now;}
static inline bool prb_cpu_tail(const prb_cpu_tail_t *t,uint32_t now){
    return t->seen&&(uint32_t)(now-t->at)<120u;
}
#endif
