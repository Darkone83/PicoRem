#ifndef PR_IR_PIO_WAVE_H
#define PR_IR_PIO_WAVE_H
#include <stdint.h>
#include <stdbool.h>
#include "ir_logic.h"

/* One carrier cycle = 12 PIO clocks (4 high, 8 low). The mark
 * envelope is quantized to carrier cycles; compensate that rounding
 * in the following space so the next mark starts at the requested
 * time. A zero mark word terminates the program, never emits light.
 * From the end of the mark loop to the next high edge the program
 * consumes X+8 clocks: pull, mov, (X+1) jmp, jmp, pull, mov, 2 jmp.
 * Use the proven PWM path for sub-cycle/raw shapes that cannot fit. */
#define PR_IR_PIO_TICKS_PER_CARRIER 12u
#define PR_IR_PIO_SPACE_OVERHEAD 8u
#define PR_IR_PIO_WORDS (IR_MAX_DURATIONS+2u)
static inline bool pr_ir_pio_encode(const ir_code_t *c,bool alternate,
        uint32_t *words,unsigned *used,uint32_t *duration_us){
    unsigned n=alternate?c->alternate_count:c->count;
    if(!n||n>IR_MAX_DURATIONS||!(n&1u)||c->carrier_hz<IR_MIN_HZ||c->carrier_hz>IR_MAX_HZ)return false;
    unsigned j=0;uint64_t elapsed_ticks=0;
    uint32_t hz=c->carrier_hz, tick_hz=hz*PR_IR_PIO_TICKS_PER_CARRIER;
    for(unsigned i=0;i<n;i+=2){
        uint32_t mark=alternate?c->alternate[i]:c->duration[i];
        uint32_t space=i+1u<n?(alternate?c->alternate[i+1u]:c->duration[i+1u]):0u;
        uint32_t cycles=(uint32_t)(((uint64_t)mark*hz+500000u)/1000000u);
        if(!cycles)return false;
        /* Keep total maximum marks bounded, even at the upper edge. */
        if((uint64_t)cycles*1000000u>(uint64_t)IR_MARK_LIMIT_US*hz)
            cycles=(uint32_t)(((uint64_t)mark*hz)/1000000u);
        if(!cycles)return false;
        uint32_t mark_ticks=cycles*PR_IR_PIO_TICKS_PER_CARRIER;
        words[j++]=cycles;
        if(i+1u<n){
            uint32_t pair_ticks=(uint32_t)(((uint64_t)(mark+space)*tick_hz+500000u)/1000000u);
            if(pair_ticks<mark_ticks+PR_IR_PIO_SPACE_OVERHEAD)return false;
            words[j++]=pair_ticks-mark_ticks-PR_IR_PIO_SPACE_OVERHEAD;
            elapsed_ticks+=pair_ticks;
        }else{
            words[j++]=0; /* terminal space: no following mark */
            elapsed_ticks+=mark_ticks+PR_IR_PIO_SPACE_OVERHEAD;
        }
    }
    words[j++]=0;
    *used=j;*duration_us=(uint32_t)((elapsed_ticks*1000000u+tick_hz-1u)/tick_hz);
    return true;
}
#endif
