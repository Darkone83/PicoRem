#ifndef PR_RUNTIME_POWER_H
#define PR_RUNTIME_POWER_H
#include <stdbool.h>
#include <stdint.h>
#include "power_policy.h"

/* CPU policy is independent of the display timeout policy. All clock users
 * must run at the normal speed during a session; reduced mode never stops
 * USB, PLLs, timers or GPIO. RP2040 standard Pico boots at 125 MHz. */
typedef struct {
    uint32_t boot_hz, current_hz, low_entries;
    bool available, reduced;
} pr_cpu_state_t;
static inline bool pr_cpu_can_scale(uint32_t boot_hz){
    return boot_hz>=100000000u&&boot_hz<=133000000u;
}
static inline bool pr_cpu_want_reduce(pr_screen_stage_t screen,bool fixed,bool busy){
    return !fixed&&!busy&&screen>=PR_POWER_IDLE;
}
/* Require a genuine quiet interval before reducing the shared system clock.
 * Boost immediately for work; retain the old fixed-clock preference. */
#define PR_CPU_QUIET_MS 100u
typedef struct { bool quiet; uint32_t since; } pr_cpu_gate_t;
static inline bool pr_cpu_gate_reduce(pr_cpu_gate_t *g,pr_screen_stage_t screen,bool fixed,bool busy,uint32_t now){
    if(!pr_cpu_want_reduce(screen,fixed,busy)){g->quiet=false;return false;}
    if(!g->quiet){g->quiet=true;g->since=now;}
    return (uint32_t)(now-g->since)>=PR_CPU_QUIET_MS;
}
/* Keep the network worker's wire service deadline short while a frame is
 * in flight. An armed listener without data needs only a bounded idle tick. */
static inline uint32_t pr_net_wait_us(bool work){return work?200u:1000u;}
static inline uint32_t pr_power_key_period(pr_screen_stage_t screen){
    return screen>=PR_POWER_LIGHT_SLEEP?10u:5u;
}
static inline uint32_t pr_power_touch_period(pr_screen_stage_t screen){
    /* Light sleep normally wakes from the GPIO interrupt. A 200ms
       fallback reads a missed touch report, without constant I2C traffic.
       Deep sleep has no touch polling (the MCU is dormant). */
    return screen==PR_POWER_DEEP_SLEEP?0u:screen==PR_POWER_LIGHT_SLEEP?200u:12u;
}
static inline uint32_t pr_power_adc_period(pr_screen_stage_t screen,bool service){
    if(service||screen<PR_POWER_LIGHT_SLEEP)return 1000u;
    return screen==PR_POWER_DEEP_SLEEP?15000u:5000u;
}
static inline uint32_t pr_power_wait_us(pr_screen_stage_t screen,bool service){
    if(service)return 250u;
    if(screen==PR_POWER_DEEP_SLEEP)return 5000u;
    if(screen==PR_POWER_LIGHT_SLEEP)return 10000u;
    if(screen==PR_POWER_IDLE)return 1500u;
    return 500u;
}
#endif
