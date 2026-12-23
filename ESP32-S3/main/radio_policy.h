#ifndef PRB_RADIO_POLICY_H
#define PRB_RADIO_POLICY_H
#include "bridge_protocol.h"
/* Logical RGB colors are independent of the LED's physical byte order.
 * Scale only for the existing manual bright test; ordinary pulses keep
 * the original low-current component values. */
static inline void radio_led_wire(uint8_t preset,bool bright,bool grb,uint8_t wire[3]){
    static const uint8_t rgb[7][3]={{0,0,0},{24,0,0},{0,24,0},{0,0,24},{20,20,0},{20,0,20},{24,7,0}};
    if(preset>PRB_LED_ORANGE)preset=PRB_LED_OFF;
    const unsigned scale=bright?3u:1u;
    wire[0]=(uint8_t)(rgb[preset][grb?1:0]*scale);
    wire[1]=(uint8_t)(rgb[preset][grb?0:1]*scale);
    wire[2]=(uint8_t)(rgb[preset][2]*scale);
}
/* Short nonblocking status pulses; event bursts take precedence over progress.
 * Per-radio event slots prevent a Wi-Fi outcome losing a simultaneous BLE one. */
typedef struct {
    uint8_t queued[3], repeats[3], current, remaining, color, alternate;
    uint32_t due, next_progress;
    bool gap;
} radio_led_t;
static inline bool radio_due(uint32_t now,uint32_t deadline){return (int32_t)(now-deadline)>=0;}
static inline void radio_led_reset(radio_led_t *p,uint32_t now){
    memset(p,0,sizeof *p);p->due=now;p->next_progress=now;
}
static inline void radio_led_event(radio_led_t *p,unsigned slot,uint8_t color,uint8_t pulses){
    if(slot<3){p->queued[slot]=color;p->repeats[slot]=pulses;}
}
static inline uint8_t radio_led_tick(radio_led_t *p,uint32_t now,bool wifi_connecting,bool ble_connecting){
    if(!radio_due(now,p->due))return p->color;
    if(p->color){p->color=0;p->due=now+140u;p->gap=true;return 0;}
    if(p->remaining){--p->remaining;p->color=p->current;p->due=now+90u;return p->color;}
    p->gap=false;
    for(unsigned i=0;i<3;i++){
        if(!p->repeats[i])continue;
        p->current=p->queued[i];p->remaining=p->repeats[i]-1u;
        p->repeats[i]=0;p->color=p->current;p->due=now+90u;return p->color;
    }
    if((wifi_connecting||ble_connecting)&&radio_due(now,p->next_progress)){
        p->color=wifi_connecting&&(!ble_connecting||!(p->alternate++&1u))?PRB_LED_YELLOW:PRB_LED_PURPLE;
        p->next_progress=now+1000u;p->due=now+90u;return p->color;
    }
    return 0;
}
static inline bool radio_idle(uint32_t now,uint32_t activity){return (uint32_t)(now-activity)>=PRB_RADIO_IDLE_MS;}
#endif
