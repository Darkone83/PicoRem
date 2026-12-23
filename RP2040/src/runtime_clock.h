#ifndef PR_RUNTIME_CLOCK_H
#define PR_RUNTIME_CLOCK_H
#include "runtime_power.h"
/* Production uses only the clock divider; leave PLL_SYS, PLL_USB, XOSC
 * and clk_ref alone. Reparent clk_peri before SPI/UART initialization so
 * peripheral baud rates do not change on scaling. Fail closed if boot
 * clocks differ from the standard Pico clock tree. */
#if defined(PICO_RP2040) && PICO_RP2040
#include "hardware/clocks.h"
#include "hardware/structs/clocks.h"
#include "hardware/regs/clocks.h"
#include "hardware/sync.h"
static inline void pr_cpu_hw_init(pr_cpu_state_t *s){
    s->boot_hz=clock_get_hz(clk_sys);s->current_hz=s->boot_hz;
    s->available=false;s->reduced=false;s->low_entries=0;
    const uint32_t src=clocks_hw->clk[clk_sys].ctrl;
    const uint32_t want=(CLOCKS_CLK_SYS_CTRL_SRC_VALUE_CLKSRC_CLK_SYS_AUX<<CLOCKS_CLK_SYS_CTRL_SRC_LSB)|
        (CLOCKS_CLK_SYS_CTRL_AUXSRC_VALUE_CLKSRC_PLL_SYS<<CLOCKS_CLK_SYS_CTRL_AUXSRC_LSB);
    if(!pr_cpu_can_scale(s->boot_hz)||
       (src&(CLOCKS_CLK_SYS_CTRL_SRC_BITS|CLOCKS_CLK_SYS_CTRL_AUXSRC_BITS))!=want||
       clocks_hw->clk[clk_sys].div!=(1u<<CLOCKS_CLK_SYS_DIV_INT_LSB)||
       clock_get_hz(clk_peri)!=s->boot_hz)return;
    s->available=clock_configure(clk_peri,0,CLOCKS_CLK_PERI_CTRL_AUXSRC_VALUE_CLKSRC_PLL_SYS,s->boot_hz,s->boot_hz);
}
static inline bool pr_cpu_hw_apply(pr_cpu_state_t *s,bool reduce){
    if(!s->available||s->reduced==reduce)return false;
    const uint32_t div=reduce?2u:1u;
    uint32_t irq=save_and_disable_interrupts();
    /* No source mux changes, no PLL retuning, no transient 12 MHz clock. */
    clocks_hw->clk[clk_sys].div=div<<CLOCKS_CLK_SYS_DIV_INT_LSB;
    s->current_hz=s->boot_hz/div;
    clock_set_reported_hz(clk_sys,s->current_hz);
    s->reduced=reduce;if(reduce)++s->low_entries;
    restore_interrupts(irq);
    return true;
}
#else
/* Host-only model. Target register branch is exercised separately using
 * mock RP2040 clock registers, not a claim of hardware validation. */
static inline void pr_cpu_hw_init(pr_cpu_state_t *s){
    *s=(pr_cpu_state_t){.boot_hz=125000000u,.current_hz=125000000u,.available=true};
}
static inline bool pr_cpu_hw_apply(pr_cpu_state_t *s,bool reduce){
    if(!s->available||s->reduced==reduce)return false;
    s->current_hz=s->boot_hz/(reduce?2u:1u);s->reduced=reduce;if(reduce)++s->low_entries;return true;
}
#endif
#endif
