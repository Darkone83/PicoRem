#ifndef PR_KEY_REPEAT_H
#define PR_KEY_REPEAT_H
#include <stdint.h>
#include <stdbool.h>
#include "profile_logic.h"

/* Physical matrix order is unchanged. New debounced presses are FIFO events,
 * independent of release and transmitter pacing; held volume/channel keys
 * generate at most one repeat when the queue is empty. */
#define PR_REPEAT_KEYS UINT16_C(0x5880)
#define PR_REPEAT_INITIAL_MS 230u
#define PR_REPEAT_INTERVAL_MS 80u
#define PR_REPEAT_COOLDOWN_RETRY_MS 5u
#define PR_KEY_QUEUE_CAPACITY 32u
#define PR_KEY_TOUCH 255u
typedef struct {uint8_t command,slot;bool touch_repeat,physical_repeat;} pr_key_event_t;
typedef struct {
    pr_key_event_t queue[PR_KEY_QUEUE_CAPACITY];
    uint8_t head,count,command,unmapped_slot;
    uint16_t key;
    bool sent,inflight_repeat,inflight,overflow,unmapped;
    uint32_t due,retry;
    bool retry_wait;
} pr_key_repeat_t;

static inline void pr_key_repeat_cancel(pr_key_repeat_t *r) {
    memset(r,0,sizeof *r);r->command=PDP_NO_KEY;r->unmapped_slot=PR_KEY_TOUCH;
}
static inline bool pr_key_enqueue_kind(pr_key_repeat_t *r,uint8_t command,uint8_t slot,bool touch_repeat){
    if(command==PDP_NO_KEY)return false;
    if(r->count>=PR_KEY_QUEUE_CAPACITY){r->overflow=true;return false;}
    unsigned tail=(r->head+r->count)%PR_KEY_QUEUE_CAPACITY;
    r->queue[tail]=(pr_key_event_t){.command=command,.slot=slot,.touch_repeat=touch_repeat};r->count++;
    return true;
}
static inline bool pr_key_enqueue(pr_key_repeat_t *r,uint8_t command,uint8_t slot){
    return pr_key_enqueue_kind(r,command,slot,false);
}
/* A held touchscreen repeat is queued only when the FIFO is empty. On
 * release remove the unsent repeat, never an initial tap or queued key. */
static inline void pr_key_drop_touch_repeat(pr_key_repeat_t *r){
    if(!r->inflight&&r->count&&r->queue[r->head].touch_repeat){
        r->head=(uint8_t)((r->head+1u)%PR_KEY_QUEUE_CAPACITY);--r->count;
        r->retry_wait=false;
    }
}
static inline void pr_key_hold_clear(pr_key_repeat_t *r){
    r->key=0;r->command=PDP_NO_KEY;r->sent=false;r->due=0;
}
/* Collect actual debounced presses even if the previously pressed key has
 * not released yet. Mask the unpopulated matrix position. For >2 simultaneous
 * raw/stable switches avoid inventing ghost commands; independent one-/two-key
 * presses and overlaps are accepted. No repeat ever queues up behind a tap. */
static inline unsigned pr_key_repeat_scan(pr_key_repeat_t *r,uint16_t raw,
    uint16_t stable,uint16_t presses,const uint8_t keys[PDP_KEY_COUNT],
    bool allowed,uint32_t now) {
    if(!allowed){pr_key_repeat_cancel(r);return PDP_NO_KEY;}
    raw&=UINT16_C(0x7fff);stable&=UINT16_C(0x7fff);presses&=(uint16_t)(stable&raw);
    if(r->key&&(!(stable&r->key)||keys[__builtin_ctz((unsigned)r->key)]!=r->command))pr_key_hold_clear(r);
    unsigned raw_count=(unsigned)__builtin_popcount((unsigned)raw),stable_count=(unsigned)__builtin_popcount((unsigned)stable);
    if(raw_count<=2u&&stable_count<=2u){
        for(unsigned k=0;k<PDP_KEY_COUNT;k++){
            uint16_t bit=(uint16_t)(1u<<k);if(!(presses&bit))continue;
            uint8_t cmd=keys[k];
            if(cmd==PDP_NO_KEY){r->unmapped=true;r->unmapped_slot=(uint8_t)k;continue;}
            if(pr_key_enqueue(r,cmd,(uint8_t)k)&&(bit&PR_REPEAT_KEYS)){
                /* Most recent repeatable press owns the hold, but its
                 * initial event must be transmitted before repeating. */
                r->key=bit;r->command=cmd;r->sent=false;r->due=now;
            }
        }
    }
    if(r->inflight)return PDP_NO_KEY;
    if(r->retry_wait&&(int32_t)(now-r->retry)<0)return PDP_NO_KEY;
    r->retry_wait=false;
    if(r->count){
        r->inflight=true;r->inflight_repeat=false;
        return r->queue[r->head].command;
    }
    if(r->key&&r->sent&&stable==r->key&&raw==r->key&&(int32_t)(now-r->due)>=0){
        r->inflight=true;r->inflight_repeat=true;return r->command;
    }
    return PDP_NO_KEY;
}
/* A nonblocking transport may already have sent a repeat. Move that
 * logical command into the FIFO so release/new key cannot abandon its ACK.
 * Repeats are only dispatched when the FIFO is empty. */
static inline void pr_key_repeat_pin_pending(pr_key_repeat_t *r,uint8_t slot){
    if(r->inflight&&r->inflight_repeat&&!r->count&&pr_key_enqueue(r,r->command,slot)){
        r->queue[r->head].physical_repeat=true;
        r->inflight_repeat=false;
    }
}
static inline void pr_key_repeat_result(pr_key_repeat_t *r,ir_status_t status,uint32_t finished) {
    if(!r->inflight)return;
    bool repeat=r->inflight_repeat;r->inflight=false;r->inflight_repeat=false;
    if(status==IR_TX_COOLDOWN){
        r->retry=finished+PR_REPEAT_COOLDOWN_RETRY_MS;r->retry_wait=true;return;
    }
    r->retry_wait=false;
    if(repeat){
        if(status==IR_REPLAY_SENT)r->due=finished+PR_REPEAT_INTERVAL_MS;
        else pr_key_hold_clear(r);
        return;
    }
    if(!r->count)return;
    pr_key_event_t event=r->queue[r->head];
    r->head=(uint8_t)((r->head+1u)%PR_KEY_QUEUE_CAPACITY);r->count--;
    if(event.slot<PDP_KEY_COUNT&&r->key==(uint16_t)(1u<<event.slot)&&r->command==event.command){
        if(status==IR_REPLAY_SENT){r->sent=true;r->due=finished+(event.physical_repeat?PR_REPEAT_INTERVAL_MS:PR_REPEAT_INITIAL_MS);}
        else pr_key_hold_clear(r);
    }
}
#endif
