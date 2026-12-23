#ifndef PR_IR_LOGIC_H
#define PR_IR_LOGIC_H
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

/* Bounded TX envelope. Long OFF intervals are allowed in uploaded raw
 * sequences. */
#define IR_MAX_GROUPS 128u
#define IR_MAX_DURATIONS (IR_MAX_GROUPS*2u-1u)
#define IR_FRAME_GAP_US 18000u
#define IR_FRAME_LIMIT_US 120000u
#define IR_MARK_LIMIT_US 12000u
#define IR_SEQUENCE_LIMIT_US 500000u
#define IR_SEQUENCE_MARK_LIMIT_US 90000u
#define IR_SEQUENCE_GAP_LIMIT_US 150000u
#define IR_MARK_TOTAL_LIMIT_US 45000u
#define IR_MIN_HZ 30000u
#define IR_MAX_HZ 60000u

/* Retain status numeric values for compatibility with existing TX handling. */
typedef enum {
    IR_IDLE=0, IR_LISTENING, IR_LEARNED, IR_REPLAYING, IR_REPLAY_SENT,
    IR_TX_TEST_SENT, IR_CLEARED, IR_NO_SIGNAL, IR_RX_NO_IDLE,
    IR_CAPTURE_TIMEOUT, IR_OVERFLOW, IR_BAD_CARRIER, IR_BAD_FRAME,
    IR_NO_CODE, IR_TX_COOLDOWN, IR_TX_ERROR
} ir_status_t;

typedef enum { IR_PROTO_RAW=0, IR_PROTO_NEC, IR_PROTO_NEC_EXT } ir_protocol_t;

/* Portable representation: durations alternate mark, space, mark, in us.
 * count always odd; carrier is shared across the entire frame. */
typedef struct {
    uint32_t duration[IR_MAX_DURATIONS];
    bool extended;
    uint8_t toggle_format,alternate_count;
    uint16_t alternate[IR_MAX_DURATIONS];
    uint32_t initial_period,repeat_period;
    bool repeat_extended;
    uint16_t count;
    uint32_t carrier_hz, total_us, mark_us, pulses;
    uint8_t confidence;
    ir_protocol_t protocol;
    uint16_t address;
    uint8_t command;
} ir_code_t;

/* Validate all timings before PWM is armed. */
static inline bool ir_wave_data_safe(const uint32_t *wide,const uint16_t *narrow,
        unsigned count,uint32_t hz,bool extended,uint32_t *out_total,uint32_t *out_marks) {
    if(!count||count>IR_MAX_DURATIONS||!(count&1u)||hz<IR_MIN_HZ||hz>IR_MAX_HZ)return false;
    uint32_t total=0,mark=0,packet=0,packet_marks=0;
    unsigned boundaries=0;
    for(unsigned i=0;i<count;++i){
        uint32_t d=wide?wide[i]:narrow[i];
        if(!d||d>(extended?IR_SEQUENCE_GAP_LIMIT_US:65535u))return false;
        if(!(i&1u)){
            if(d>IR_MARK_LIMIT_US)return false;
            mark+=d;packet_marks+=d;
        }
        total+=d;
        if(extended&&(i&1u)&&d>=IR_FRAME_GAP_US){++boundaries;packet=0;packet_marks=0;}
        else packet+=d;
        if(packet>IR_FRAME_LIMIT_US||packet_marks>IR_MARK_TOTAL_LIMIT_US)return false;
        if(total>(extended?IR_SEQUENCE_LIMIT_US:IR_FRAME_LIMIT_US)||mark>(extended?IR_SEQUENCE_MARK_LIMIT_US:IR_MARK_TOTAL_LIMIT_US))return false;
    }
    if(extended&&(!boundaries||mark*2u>total))return false;
    *out_total=total;*out_marks=mark;return true;
}
static inline bool ir_sony_train_safe(const ir_code_t *c){
    if(!c->extended||c->carrier_hz!=40000u||c->count<3u)return false;
    unsigned n=(c->count-2u)/3u;
    if((n!=25u&&n!=31u&&n!=41u)||c->count!=3u*n+2u||c->duration[0]!=2400u)return false;
    uint32_t total=0,marks=0;
    for(unsigned i=0;i<n;++i){
        uint32_t d=c->duration[i];
        if(i&&((i&1u)?d!=600u:(d!=600u&&d!=1200u)))return false;
        if(d!=c->duration[n+1u+i]||d!=c->duration[2u*n+2u+i])return false;
        total+=d;if(!(i&1u))marks+=d;
    }
    if(total>39000u)return false;
    uint32_t gap=45000u-total;
    return c->duration[n]==gap&&c->duration[2u*n+1u]==gap&&c->total_us==90000u+total&&
        c->mark_us==3u*marks&&c->mark_us<=IR_SEQUENCE_MARK_LIMIT_US&&c->mark_us*2u<=c->total_us;
}
static inline bool ir_wave_safe(const ir_code_t *code){
    uint32_t total,mark;
    return (ir_wave_data_safe(code->duration,NULL,code->count,code->carrier_hz,code->extended,&total,&mark)&&total==code->total_us&&mark==code->mark_us)||ir_sony_train_safe(code);
}
/* Repeat periods are verified against the actual envelope, including idle. */
static inline bool ir_period_safe(uint32_t total,uint32_t marks,uint32_t period){
    return period>=30000u&&period<=500000u&&period>=total+2000u&&marks*2u<=period;
}
static inline bool ir_repeat_period_safe(const ir_code_t *c,uint32_t period){
    return ir_period_safe(c->total_us,c->mark_us,period);
}
static inline bool ir_validate_repeat_wave(ir_code_t *c){
    c->extended=false;
    if(ir_wave_safe(c))return true;
    c->extended=true;
    return ir_wave_safe(c);
}
#endif
