#ifndef PRB_SLEEP_POLICY_H
#define PRB_SLEEP_POLICY_H
#include <stdbool.h>
#include <stdint.h>
/* Preserve periodic recovery until UART wake is proven by a fresh HELLO.
 * A timer wake never constitutes proof. All deadlines are wrap-safe. */
typedef struct {
    bool verified,grace,await_hello,rx_seen;
    uint32_t grace_until,last_rx;
} prb_sleep_policy_t;
static inline uint64_t prb_recovery_us(const prb_sleep_policy_t *p){
    return (p->verified?300ULL:30ULL)*1000000ULL;
}
static inline uint32_t prb_recovery_listen_ms(const prb_sleep_policy_t *p){
    return p->verified?1000u:2000u;
}
static inline void prb_sleep_note_rx(prb_sleep_policy_t *p,uint32_t now){
    p->rx_seen=true;p->last_rx=now;
}
static inline bool prb_sleep_rx_quiet(const prb_sleep_policy_t *p,uint32_t now){
    return !p->rx_seen||(uint32_t)(now-p->last_rx)>=220u;
}
static inline void prb_sleep_woke(prb_sleep_policy_t *p,bool uart,uint32_t now){
    p->grace=true;p->await_hello=uart;p->grace_until=now+1500u;
}
static inline void prb_sleep_note_frame(prb_sleep_policy_t *p,bool hello){
    if(p->await_hello&&hello)p->verified=true;
    p->grace=false;p->await_hello=false;
}
static inline bool prb_sleep_grace_expired(prb_sleep_policy_t *p,uint32_t now){
    if(!p->grace||(int32_t)(now-p->grace_until)<0)return false;
    if(p->await_hello)p->verified=false;
    p->grace=false;p->await_hello=false;return true;
}
#endif
