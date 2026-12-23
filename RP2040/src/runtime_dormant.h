#ifndef PR_RUNTIME_DORMANT_H
#define PR_RUNTIME_DORMANT_H

#include "runtime_power.h"

/* GP8..11 matrix rows have low output latches. They are inputs during
 * normal scanning and are all driven LOW only for dormant wake detection.
 * GP12..15 columns are active low. Power sense is checked only on entry.
 * Touch is deliberately not a wake source in screen-off mode.
 * No polling timer runs in dormant; wake is by external GPIO alone. */
enum { PR_WAKE_KEY=1u, PR_WAKE_TOUCH=2u, PR_WAKE_USB=4u };

typedef enum {
    PR_DORMANT_READY, PR_DORMANT_UNSUPPORTED, PR_DORMANT_USB,
    PR_DORMANT_TOUCH_OFFLINE, PR_DORMANT_BUSY, PR_DORMANT_INPUT,
    PR_DORMANT_MODEM, PR_DORMANT_STORAGE
} pr_dormant_status_t;

typedef struct {
    uint32_t entries;
    uint8_t last_wake;
    pr_dormant_status_t status;
} pr_dormant_info_t;

static inline pr_dormant_status_t pr_dormant_eligible(bool clock_ok,
        bool battery_only,bool busy,bool input_down) {
    if(!clock_ok)return PR_DORMANT_UNSUPPORTED;
    if(!battery_only)return PR_DORMANT_USB;
    if(busy)return PR_DORMANT_BUSY;
    if(input_down)return PR_DORMANT_INPUT;
    return PR_DORMANT_READY;
}

static inline const char *pr_dormant_status_text(pr_dormant_status_t status){
    switch(status){
        case PR_DORMANT_READY:return "ready";
        case PR_DORMANT_UNSUPPORTED:return "clock unavailable";
        case PR_DORMANT_USB:return "USB/power not battery-only";
        case PR_DORMANT_TOUCH_OFFLINE:return "touch offline (legacy)";
        case PR_DORMANT_BUSY:return "service busy";
        case PR_DORMANT_INPUT:return "key held / wake column low";
        case PR_DORMANT_MODEM:return "modem draining";
        case PR_DORMANT_STORAGE:return "settings pending";
        default:return "unknown";
    }
}
static inline const char *pr_dormant_wake_text(uint8_t wake){
    if(wake==PR_WAKE_KEY)return "Key";
    if(wake==PR_WAKE_TOUCH)return "Touch";
    if(wake==PR_WAKE_USB)return "USB";
    if(wake)return "Multiple";
    return "Unknown";
}

#if defined(PICO_RP2040) && PICO_RP2040
#include "pico/stdlib.h"
#include "hardware/clocks.h"
#include "hardware/rtc.h" /* RTC_CLOCK_FREQ_HZ (SDK 2.3.1 RP2040) */
#include "hardware/pll.h"
#include "hardware/xosc.h"
#include "hardware/sync.h"
#include "hardware/structs/clocks.h"
#include "hardware/structs/io_bank0.h"
#include "hardware/structs/rosc.h"
#include "hardware/regs/clocks.h"
#include "hardware/regs/rosc.h"

/* Use the SDK 2.3.1 clock APIs already provided transitively by
 * hardware_clocks. No pico-extras, new CMake target or board definition. */
static inline bool pr_dormant_hw_supported(const pr_cpu_state_t *cpu){
    return cpu->available && cpu->boot_hz==SYS_CLK_HZ &&
        SYS_CLK_HZ==125000000u && XOSC_HZ==12000000u &&
        clock_get_hz(clk_ref)==XOSC_HZ &&
        (clocks_hw->clk[clk_ref].ctrl&CLOCKS_CLK_REF_CTRL_SRC_BITS)==
        CLOCKS_CLK_REF_CTRL_SRC_VALUE_XOSC_CLKSRC &&
        clock_get_hz(clk_peri)==SYS_CLK_HZ &&
        clock_get_hz(clk_usb)==USB_CLK_HZ &&
        clock_get_hz(clk_adc)==USB_CLK_HZ &&
        clock_get_hz(clk_rtc)==RTC_CLOCK_FREQ_HZ;
}

#define PR_DORMANT_EVENTS (GPIO_IRQ_LEVEL_LOW | GPIO_IRQ_EDGE_FALL)
static const uint8_t pr_wake_pins[]={12,13,14,15};
static inline uint8_t pr_dormant_pin_kind(unsigned pin){
    return pin<=15u?PR_WAKE_KEY:PR_WAKE_USB;
}
static inline uint8_t pr_dormant_pending(void){
    uint8_t wake=0;
    for(unsigned i=0;i<sizeof pr_wake_pins;++i){
        unsigned pin=pr_wake_pins[i];
        uint32_t events=PR_DORMANT_EVENTS<<(4u*(pin%8u));
        if(!gpio_get(pin)||(io_bank0_hw->dormant_wake_irq_ctrl.ints[pin/8u]&events))
            wake|=pr_dormant_pin_kind(pin);
    }
    return wake;
}
static inline void pr_dormant_rows(bool driven){
    for(unsigned pin=8;pin<=11;++pin){
        gpio_put(pin,false);
        gpio_set_dir(pin,driven?GPIO_OUT:GPIO_IN);
    }
}
static inline bool pr_dormant_columns_clear(void){
    pr_dormant_rows(true);busy_wait_us_32(50);
    bool clear=gpio_get(12)&&gpio_get(13)&&gpio_get(14)&&gpio_get(15);
    pr_dormant_rows(false);return clear;
}
/* Returns true only if the XOSC dormant instruction was executed. On a
 * pre-existing or racing input, restore the normal matrix and abort.
 * IRQs are masked across clock switching; GPIO dormant wake is independent
 * of the Cortex NVIC/PRIMASK. Preserve normal GPIO IRQ configuration. */
static inline bool pr_dormant_hw_wait(pr_cpu_state_t *cpu,uint8_t *wake){
    *wake=0;
    if(!pr_dormant_hw_supported(cpu)||cpu->reduced)return false;
    uint32_t irq=save_and_disable_interrupts();
    pr_dormant_rows(true);
    busy_wait_us_32(50);
    for(unsigned i=0;i<sizeof pr_wake_pins;++i){
        /* Normal scanning leaves falling-edge latches on columns. Clear
         * those only after the rows settle; LOW remains armed as well. */
        gpio_acknowledge_irq(pr_wake_pins[i],GPIO_IRQ_EDGE_FALL);
        gpio_set_dormant_irq_enabled(pr_wake_pins[i],PR_DORMANT_EVENTS,true);
    }
    *wake=pr_dormant_pending();
    bool entered=false;
    if(!gpio_get(25)||!gpio_get(20)||!gpio_get(22))*wake|=PR_WAKE_USB;
    if(!*wake){
        /* clk_ref already uses XOSC. Move every PLL consumer before
         * stopping the PLLs. Leave ref/tick settings unchanged. */
        clock_configure_undivided(clk_sys,CLOCKS_CLK_SYS_CTRL_SRC_VALUE_CLK_REF,0,XOSC_HZ);
        clock_configure_undivided(clk_peri,0,CLOCKS_CLK_PERI_CTRL_AUXSRC_VALUE_CLK_SYS,XOSC_HZ);
        clock_stop(clk_usb);
        clock_stop(clk_adc);
        clock_configure_int_divider(clk_rtc,0,CLOCKS_CLK_RTC_CTRL_AUXSRC_VALUE_XOSC_CLKSRC,
                                    XOSC_HZ,XOSC_HZ/RTC_CLOCK_FREQ_HZ);
        pll_deinit(pll_sys);
        pll_deinit(pll_usb);
        const uint32_t rosc_ctrl=rosc_hw->ctrl;
        rosc_hw->ctrl=(rosc_ctrl&~ROSC_CTRL_ENABLE_BITS)|
            (ROSC_CTRL_ENABLE_VALUE_DISABLE<<ROSC_CTRL_ENABLE_LSB);
        uint32_t rosc_at=time_us_32();
        while((rosc_hw->status&(ROSC_STATUS_STABLE_BITS|ROSC_STATUS_ENABLED_BITS))&&
              (uint32_t)(time_us_32()-rosc_at)<1000u)tight_loop_contents();
        bool rosc_stopped=!(rosc_hw->status&(ROSC_STATUS_STABLE_BITS|ROSC_STATUS_ENABLED_BITS));
        /* Last check rejects an input that arrived during clock changes.
         * Falling-edge latches remain armed across the subsequent stop. */
        *wake=pr_dormant_pending();
        if(!gpio_get(25)||!gpio_get(20)||!gpio_get(22))*wake|=PR_WAKE_USB;
        if(!*wake&&rosc_stopped){
            entered=true;
            xosc_dormant(); /* CPU, system timer, XOSC and peripherals stop. */
            *wake=pr_dormant_pending();
        }
        /* XOSC is stable on return. Restore PLLs before any USB/ADC/SPI
         * service or ordinary interrupt can run. Recreate the boot clock
         * tree, retaining the governor's PLL_SYS-fed peripheral clock. */
        rosc_hw->ctrl=rosc_ctrl;
        pll_init(pll_sys,PLL_SYS_REFDIV,PLL_SYS_VCO_FREQ_HZ,PLL_SYS_POSTDIV1,PLL_SYS_POSTDIV2);
        pll_init(pll_usb,PLL_USB_REFDIV,PLL_USB_VCO_FREQ_HZ,PLL_USB_POSTDIV1,PLL_USB_POSTDIV2);
        clock_configure_undivided(clk_sys,CLOCKS_CLK_SYS_CTRL_SRC_VALUE_CLKSRC_CLK_SYS_AUX,
                                  CLOCKS_CLK_SYS_CTRL_AUXSRC_VALUE_CLKSRC_PLL_SYS,SYS_CLK_HZ);
        clock_configure_undivided(clk_peri,0,CLOCKS_CLK_PERI_CTRL_AUXSRC_VALUE_CLKSRC_PLL_SYS,SYS_CLK_HZ);
        clock_configure_undivided(clk_usb,0,CLOCKS_CLK_USB_CTRL_AUXSRC_VALUE_CLKSRC_PLL_USB,USB_CLK_HZ);
        clock_configure_undivided(clk_adc,0,CLOCKS_CLK_ADC_CTRL_AUXSRC_VALUE_CLKSRC_PLL_USB,USB_CLK_HZ);
        clock_configure_int_divider(clk_rtc,0,CLOCKS_CLK_RTC_CTRL_AUXSRC_VALUE_CLKSRC_PLL_USB,
                                    USB_CLK_HZ,USB_CLK_HZ/RTC_CLOCK_FREQ_HZ);
        cpu->current_hz=cpu->boot_hz;cpu->reduced=false;
        *wake|=pr_dormant_pending();
    }
    /* Capture wake reason BEFORE SDK disables/acknowledges the latches.
     * Return all rows to inputs (never drive them high). */
    for(unsigned i=0;i<sizeof pr_wake_pins;++i)
        gpio_set_dormant_irq_enabled(pr_wake_pins[i],PR_DORMANT_EVENTS,false);
    pr_dormant_rows(false);
    restore_interrupts(irq);
    return entered;
}
#else
static inline bool pr_dormant_columns_clear(void){return false;}
static inline bool pr_dormant_hw_supported(const pr_cpu_state_t *cpu){(void)cpu;return false;}
static inline bool pr_dormant_hw_wait(pr_cpu_state_t *cpu,uint8_t *wake){(void)cpu;*wake=0;return false;}
#endif
#endif
