#ifndef PR_IR_BLASTER_H
#define PR_IR_BLASTER_H
#include "ir_blaster_state.h"
#include "ir_blaster_db.h"
#include "ir_logic.h"
/* Original carrier and mark/space timings, without the final idle interval.
 * Zero-duration entries have no physical transitions; coalesce equal levels.
 * Never truncate or reinterpret a waveform to make it pass safety validation. */
static inline bool pr_blaster_decode(bool eu,unsigned index,ir_code_t *c,uint32_t *tail_us){
    if(index>=(eu?122u:135u))return false;
    const pr_blaster_record_t *r=(eu?pr_blaster_eu:pr_blaster_na)+index;
    memset(c,0,sizeof *c);*tail_us=0;
    if(r->hz<IR_MIN_HZ||r->hz>IR_MAX_HZ)return false;
    c->carrier_hz=r->hz;
    bool previous_mark=false;
    for(unsigned i=0;i<r->count;++i){
        uint32_t d=(uint32_t)pr_blaster_units[r->offset+i]*10u;
        bool mark=(i&1u)==0u;
        if(!d||(!c->count&&!mark))continue;
        if(c->count&&mark==previous_mark)c->duration[c->count-1u]+=d;
        else{
            /* The one trailing silent item need not occupy the TX buffer. */
            if(c->count==IR_MAX_DURATIONS){
                if(!mark&&i==r->count-1u){*tail_us=d;break;}
                return false;
            }
            c->duration[c->count++]=d;previous_mark=mark;
        }
    }
    if(c->count&&!previous_mark)*tail_us=c->duration[--c->count];
    for(unsigned i=0;i<c->count;++i){
        c->total_us+=c->duration[i];
        if(!(i&1u))c->mark_us+=c->duration[i];
    }
    return ir_validate_repeat_wave(c);
}
typedef ir_status_t (*pr_blaster_send_fn)(const ir_code_t *,void *);
typedef uint32_t (*pr_blaster_clock_fn)(void *);
static inline bool pr_blaster_step(pr_blaster_t *b,uint32_t now,ir_code_t *scratch,
        pr_blaster_send_fn send,pr_blaster_clock_fn clock_ms,void *ctx){
    if(!pr_blaster_running(b)||(int32_t)(now-b->next_at)<0)return false;
    uint32_t tail;
    if(!pr_blaster_decode(b->eu,b->processed,scratch,&tail)){
        ++b->skipped;b->next_at=now+10u;
    }else{
        ir_status_t r=send(scratch,ctx);
        if(r==IR_TX_COOLDOWN){b->next_at=clock_ms(ctx)+10u;return false;}
        if(r!=IR_REPLAY_SENT){b->status=PR_BLASTER_ERROR;return true;}
        ++b->sent;
        uint32_t gap=(tail+999u)/1000u;
        b->next_at=clock_ms(ctx)+(gap>250u?gap:250u);
    }
    if(++b->processed==pr_blaster_count(b))b->status=PR_BLASTER_DONE;
    return true;
}
#endif
