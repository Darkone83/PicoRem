#ifndef PR_IR_CAPTURE_IRQ_H
#define PR_IR_CAPTURE_IRQ_H
#include <stdint.h>
#include <stdbool.h>
/* One continuous GP23 IRQ diagnostic. These are digital edge-service
 * timestamps, never analog voltage, decoded codes or hardware timestamps.
 * Two banks retain the strongest burst and an in-progress burst in the
 * same 8192-word raw storage budget as the former first-edge capture. */
#define PR_RX_EVENTS 8192u
#define PR_RX_BANK_EVENTS (PR_RX_EVENTS/2u)
#define PR_RX_SETTLE_US 100000u
#define PR_RX_WAIT_US 60000000u
#define PR_RX_RECORD_US 200000u
#define PR_RX_BURST_GAP_US 10000u
#define PR_RX_GRAPH 216u
#define PR_RX_FALL 1u
#define PR_RX_RISE 2u
typedef enum {
    PR_RX_IDLE, PR_RX_SETTLING, PR_RX_WAIT, PR_RX_RECORD,
    PR_RX_DONE, PR_RX_NO_EDGE, PR_RX_FULL, PR_RX_STOPPED
} pr_rx_phase_t;
typedef struct {
    uint32_t first,last,count,stored;
    uint32_t low_min,low_max,high_min,high_max;
    uint8_t prior_flags;
    uint8_t graph[PR_RX_GRAPH],detail[PR_RX_GRAPH];
    uint32_t event[PR_RX_BANK_EVENTS];
} pr_rx_burst_t;
typedef struct {
    uint32_t started,ended;
    uint32_t startup_rise,startup_fall,rise,fall,coalesced,count,bursts;
    bool initial_high,armed_high,armed_known;
    pr_rx_phase_t phase;
    uint8_t current,best;
    pr_rx_burst_t bank[2];
} pr_rx_capture_t;
static inline void pr_rx_burst_clear(volatile pr_rx_burst_t *b){
    b->first=b->last=b->count=b->stored=0;
    b->low_min=b->low_max=b->high_min=b->high_max=0;b->prior_flags=0;
    /* Never clear the large event array in an ISR. Stored bounds validity. */
    for(unsigned i=0;i<PR_RX_GRAPH;++i)b->graph[i]=b->detail[i]=0;
}
static inline void pr_rx_begin(volatile pr_rx_capture_t *c,uint32_t now,bool high){
    c->started=now;c->ended=0;
    c->startup_rise=c->startup_fall=c->rise=c->fall=c->coalesced=c->count=c->bursts=0;
    c->initial_high=c->armed_high=high;c->armed_known=false;c->phase=PR_RX_SETTLING;
    c->current=0;c->best=1;
    pr_rx_burst_clear(&c->bank[0]);pr_rx_burst_clear(&c->bank[1]);
}
static inline bool pr_rx_active(pr_rx_phase_t p){
    return p==PR_RX_SETTLING||p==PR_RX_WAIT||p==PR_RX_RECORD;
}
static inline const volatile pr_rx_burst_t *pr_rx_peak(const volatile pr_rx_capture_t *c){
    return c->bank[c->current].count>c->bank[c->best].count?&c->bank[c->current]:&c->bank[c->best];
}
static inline void pr_rx_finish_burst(volatile pr_rx_capture_t *c){
    if(!c->bank[c->current].count)return;
    if(c->bank[c->current].count>c->bank[c->best].count){
        uint8_t prev=c->best;c->best=c->current;c->current=prev;
    }
    pr_rx_burst_clear(&c->bank[c->current]);
}
/* A 10-ms quiet interval separates display/export bursts, not accepted
 * frequencies. Even a single edge or merged flag is counted and retained. */
static inline void pr_rx_advance(volatile pr_rx_capture_t *c,uint32_t now,bool high){
    if(!pr_rx_active(c->phase))return;
    uint32_t age=now-c->started;
    if(c->phase==PR_RX_SETTLING&&age>=PR_RX_SETTLE_US){
        c->armed_high=high;c->armed_known=true;c->phase=PR_RX_WAIT;
    }
    const volatile pr_rx_burst_t *b=&c->bank[c->current];
    if(b->count&&now-b->last>=PR_RX_BURST_GAP_US)pr_rx_finish_burst(c);
    if(age>=PR_RX_SETTLE_US+PR_RX_WAIT_US){
        pr_rx_finish_burst(c);c->phase=c->count?PR_RX_DONE:PR_RX_NO_EDGE;c->ended=now;
    }
}
static inline void pr_rx_range(volatile uint32_t *min,volatile uint32_t *max,uint32_t width){
    /* Zero service-time interval cannot reliably measure pulse width. */
    if(!width)return;
    if(!*min||width<*min)*min=width;
    if(width>*max)*max=width;
}
static inline void pr_rx_event(volatile pr_rx_capture_t *c,uint32_t now,unsigned flags){
    flags&=3u;if(!flags||!pr_rx_active(c->phase))return;
    if(c->phase==PR_RX_SETTLING&&now-c->started<PR_RX_SETTLE_US){
        if(flags&PR_RX_RISE)++c->startup_rise;
        if(flags&PR_RX_FALL)++c->startup_fall;
        return;
    }
    bool settling=c->phase==PR_RX_SETTLING;
    pr_rx_advance(c,now,flags==PR_RX_FALL);
    if(settling&&flags==3u)c->armed_known=false;
    if(!pr_rx_active(c->phase))return;
    c->phase=PR_RX_RECORD;
    if(flags&PR_RX_RISE)++c->rise;
    if(flags&PR_RX_FALL)++c->fall;
    if(flags==3u)++c->coalesced;
    ++c->count;
    volatile pr_rx_burst_t *b=&c->bank[c->current];
    if(!b->count){b->first=now;++c->bursts;}
    else{
        uint32_t width=now-b->last;
        if(b->prior_flags==PR_RX_FALL&&flags==PR_RX_RISE)pr_rx_range(&b->low_min,&b->low_max,width);
        if(b->prior_flags==PR_RX_RISE&&flags==PR_RX_FALL)pr_rx_range(&b->high_min,&b->high_max,width);
    }
    ++b->count;b->last=now;b->prior_flags=(uint8_t)flags;
    uint32_t t=now-b->first;
    if(b->stored<PR_RX_BANK_EVENTS)b->event[b->stored++]=(t<<2)|flags;
    if(t<PR_RX_RECORD_US)b->graph[t*PR_RX_GRAPH/PR_RX_RECORD_US]|=(uint8_t)flags;
    if(t<1000u)b->detail[t*PR_RX_GRAPH/1000u]|=(uint8_t)flags;
}
/* O(216) snapshot of graph accumulated in IRQ. No scan of thousands of
 * timestamps under IRQ exclusion; both flags preserve unknown ordering. */
static inline void pr_rx_graph(const volatile pr_rx_capture_t *c,uint32_t span,uint8_t *bins){
    const volatile pr_rx_burst_t *b=pr_rx_peak(c);
    for(unsigned i=0;i<PR_RX_GRAPH;++i)bins[i]=span==1000u?b->detail[i]:b->graph[i];
}
#endif
