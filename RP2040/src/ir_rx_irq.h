#ifndef PR_IR_RX_IRQ_H
#define PR_IR_RX_IRQ_H
#include "ir_capture_irq.h"
#include "ir_loopback.h"
#include "ir_hw.h"
#include "hardware/irq.h"
#include "hardware/sync.h"

/* GP19 touch keeps the core's default GPIO callback. Register an independent
 * raw handler for GP23 only; never replace that callback or disable BANK0. */
#define PR_RX_IRQ_MASK (GPIO_IRQ_EDGE_FALL|GPIO_IRQ_EDGE_RISE)
static volatile pr_rx_capture_t pr_rx_log;
static bool pr_rx_installed;
static volatile pr_loop_window_t pr_rx_window;
static void __isr pr_rx_gpio_irq(void){
    unsigned events=gpio_get_irq_event_mask(PR_IR_RX)&PR_RX_IRQ_MASK;
    if(!events)return;
    uint32_t now=time_us_32();
    gpio_acknowledge_irq(PR_IR_RX,events);
    unsigned flags=((events&GPIO_IRQ_EDGE_FALL)?PR_RX_FALL:0u)|
                   ((events&GPIO_IRQ_EDGE_RISE)?PR_RX_RISE:0u);
    pr_loop_window_event(&pr_rx_window,now,flags);
    pr_rx_event(&pr_rx_log,now,flags);
    /* A full sample bank never disarms capture. Only the session deadline
     * stops this GPIO handler; the foreground removes it and powers off. */
    if(!pr_rx_active(pr_rx_log.phase))gpio_set_irq_enabled(PR_IR_RX,PR_RX_IRQ_MASK,false);
}
static inline void pr_rx_hw_start(void){
    if(pr_rx_installed)return;
    gpio_put(PR_IR_TX,false);gpio_put(PR_IR_RX_EN,false);
    gpio_init(PR_IR_RX);gpio_set_dir(PR_IR_RX,GPIO_IN);
    gpio_set_input_enabled(PR_IR_RX,true);gpio_disable_pulls(PR_IR_RX);
    gpio_set_input_hysteresis_enabled(PR_IR_RX,true);
    gpio_set_irqover(PR_IR_RX,GPIO_OVERRIDE_NORMAL);
    uint32_t irq=save_and_disable_interrupts();
    gpio_set_irq_enabled(PR_IR_RX,PR_RX_IRQ_MASK,false);
    gpio_add_raw_irq_handler(PR_IR_RX,pr_rx_gpio_irq);
    gpio_acknowledge_irq(PR_IR_RX,PR_RX_IRQ_MASK);
    pr_rx_window.enabled=false;
    pr_rx_begin(&pr_rx_log,time_us_32(),gpio_get(PR_IR_RX));
    pr_rx_installed=true;
    gpio_set_irq_enabled(PR_IR_RX,PR_RX_IRQ_MASK,true);
    irq_set_enabled(IO_IRQ_BANK0,true);
    gpio_put(PR_IR_RX_EN,true);
    restore_interrupts(irq);
}
static inline void pr_rx_hw_stop(void){
    uint32_t irq=save_and_disable_interrupts();
    pr_rx_window.enabled=false;
    if(pr_rx_installed){
        gpio_set_irq_enabled(PR_IR_RX,PR_RX_IRQ_MASK,false);
        gpio_acknowledge_irq(PR_IR_RX,PR_RX_IRQ_MASK);
        gpio_remove_raw_irq_handler(PR_IR_RX,pr_rx_gpio_irq);
        pr_rx_installed=false;
    }
    if(pr_rx_active(pr_rx_log.phase)){pr_rx_finish_burst(&pr_rx_log);pr_rx_log.phase=PR_RX_STOPPED;pr_rx_log.ended=time_us_32();}
    gpio_put(PR_IR_RX_EN,false);
    restore_interrupts(irq);
}
/* Short measurement windows share the same GP23 IRQ owner; no RX mux
 * change and no interrupts masked while acquiring actual carrier pulses. */
static inline void pr_rx_window_begin(void){
    uint32_t irq=save_and_disable_interrupts();pr_loop_window_begin(&pr_rx_window);restore_interrupts(irq);
}
static inline pr_loop_metrics_t pr_rx_window_end(void){
    uint32_t irq=save_and_disable_interrupts();pr_loop_metrics_t v=pr_loop_window_end(&pr_rx_window);restore_interrupts(irq);return v;
}
#endif
