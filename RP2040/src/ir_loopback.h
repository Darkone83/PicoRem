#ifndef PR_IR_LOOPBACK_H
#define PR_IR_LOOPBACK_H
#include <stdint.h>
#include <stdbool.h>
#include "ir_capture_irq.h"

#define PR_LOOP_FREQ_COUNT 6u
#define PR_LOOP_BURSTS 3u
#define PR_LOOP_CYCLES 24u
#define PR_LOOP_TAIL_US 200u
#define PR_LOOP_GAP_MS 25u
#define PR_LOOP_SETTLE_MS 120u
#define PR_LOOP_OVERVIEW 255u
static inline uint32_t pr_loop_hz(unsigned i){
    static const uint32_t frequencies[PR_LOOP_FREQ_COUNT]={30000,36000,38000,40000,56000,60000};
    return i<PR_LOOP_FREQ_COUNT?frequencies[i]:0;
}
static inline uint32_t pr_loop_mark_us(unsigned i){
    uint32_t hz=pr_loop_hz(i);
    return hz?(PR_LOOP_CYCLES*1000000u+hz/2u)/hz:0;
}
/* Report IRQ records rather than inferred waveforms. Both flags in one IRQ
 * are counted in merged and excluded from adjacent-edge interval estimates. */
typedef struct {
    uint32_t count,rise,fall,merged,low_min,low_max,high_min,high_max;
} pr_loop_metrics_t;
typedef struct {
    pr_loop_metrics_t metrics;
    uint32_t last;
    uint8_t prior;
    bool enabled;
} pr_loop_window_t;
static inline void pr_loop_window_begin(volatile pr_loop_window_t *w){
    w->metrics=(pr_loop_metrics_t){0};w->last=0;w->prior=0;w->enabled=true;
}
static inline void pr_loop_window_event(volatile pr_loop_window_t *w,uint32_t now,unsigned flags){
    flags&=3u;
    if(!w->enabled||!flags)return;
    if(flags&PR_RX_RISE)++w->metrics.rise;
    if(flags&PR_RX_FALL)++w->metrics.fall;
    if(flags==3u)++w->metrics.merged;
    if(w->metrics.count){
        uint32_t dt=now-w->last;
        if(w->prior==PR_RX_FALL&&flags==PR_RX_RISE)pr_rx_range(&w->metrics.low_min,&w->metrics.low_max,dt);
        if(w->prior==PR_RX_RISE&&flags==PR_RX_FALL)pr_rx_range(&w->metrics.high_min,&w->metrics.high_max,dt);
    }
    ++w->metrics.count;w->prior=(uint8_t)flags;w->last=now;
}
static inline pr_loop_metrics_t pr_loop_window_end(volatile pr_loop_window_t *w){
    w->enabled=false;return w->metrics;
}
static inline void pr_loop_metrics_add(pr_loop_metrics_t *a,const pr_loop_metrics_t *b){
    a->count+=b->count;a->rise+=b->rise;a->fall+=b->fall;a->merged+=b->merged;
    if(b->low_min&&(!a->low_min||b->low_min<a->low_min))a->low_min=b->low_min;
    if(b->low_max>a->low_max)a->low_max=b->low_max;
    if(b->high_min&&(!a->high_min||b->high_min<a->high_min))a->high_min=b->high_min;
    if(b->high_max>a->high_max)a->high_max=b->high_max;
}
typedef struct {
    pr_loop_metrics_t mark;
    uint32_t ambient;
    uint8_t bursts;
    bool idle_high,input_ok;
} pr_loop_result_t;
typedef enum {PR_LOOP_IDLE,PR_LOOP_RUNNING,PR_LOOP_DONE,PR_LOOP_STOPPED,PR_LOOP_ERROR} pr_loop_status_t;
typedef struct {
    pr_loop_result_t result[2][PR_LOOP_FREQ_COUNT];
    uint32_t due;
    uint8_t pass,index,detail;
    pr_loop_status_t status;
} pr_loopback_t;
/* Explicit pass selection: preserve the other pass, never run automatically. */
static inline bool pr_loop_running(const pr_loopback_t *l){return l->status==PR_LOOP_RUNNING;}
static inline void pr_loop_begin(pr_loopback_t *l,unsigned pass,uint32_t now){
    if(pass>1||pr_loop_running(l))return;
    for(unsigned i=0;i<PR_LOOP_FREQ_COUNT;++i)l->result[pass][i]=(pr_loop_result_t){0};
    l->pass=(uint8_t)pass;l->index=0;l->detail=PR_LOOP_OVERVIEW;
    l->due=now+PR_LOOP_SETTLE_MS;l->status=PR_LOOP_RUNNING;
}
static inline bool pr_loop_due(const pr_loopback_t *l,uint32_t now){
    return pr_loop_running(l)&&l->index<PR_LOOP_FREQ_COUNT&&(int32_t)(now-l->due)>=0;
}
static inline void pr_loop_record(pr_loopback_t *l,uint32_t now,const pr_loop_metrics_t *ambient,const pr_loop_metrics_t *mark,bool idle_high,bool input_ok){
    if(!pr_loop_running(l)||l->index>=PR_LOOP_FREQ_COUNT)return;
    pr_loop_result_t *r=&l->result[l->pass][l->index];
    r->ambient+=ambient->count;pr_loop_metrics_add(&r->mark,mark);
    if(!r->bursts){r->idle_high=idle_high;r->input_ok=input_ok;}
    else{r->idle_high=r->idle_high&&idle_high;r->input_ok=r->input_ok&&input_ok;}
    if(++r->bursts==PR_LOOP_BURSTS&&++l->index==PR_LOOP_FREQ_COUNT)l->status=PR_LOOP_DONE;
    l->due=now+PR_LOOP_GAP_MS;
}
#endif
