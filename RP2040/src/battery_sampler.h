#ifndef PR_BATTERY_SAMPLER_H
#define PR_BATTERY_SAMPLER_H
#include <stdbool.h>
#include <stdint.h>
/* ADC conversion zero is discarded. Preserve the median-of-nine filter
 * from r0.20.1; feed one conversion at a time without blocking on READY. */
typedef struct { uint16_t sample[9]; uint8_t count; } pr_adc_batch_t;
static inline bool pr_adc_batch_feed(pr_adc_batch_t *b,uint16_t raw){
    if(b->count>=10u)return true;
    if(b->count++){
        unsigned i=b->count-2u;b->sample[i]=raw;
        while(i&&b->sample[i]<b->sample[i-1u]){
            uint16_t tmp=b->sample[i];b->sample[i]=b->sample[i-1u];b->sample[--i]=tmp;
        }
    }
    return b->count==10u;
}
#endif
