#ifndef PR_IR_HW_H
#define PR_IR_HW_H
/* Header-only hardware adaptation; use the PWM and clocks targets already
 * linked by the known-good Pico SDK 2.3.0 project. No CMake modifications. */
#include "ir_logic.h"
#include "pico/stdlib.h"
#include "hardware/pwm.h"
#include "hardware/clocks.h"
#include "hardware/sync.h"

#define PR_IR_TX 21u
#define PR_IR_RX 23u
#define PR_IR_RX_EN 24u
#define IR_TX_GAP_US 50000u /* Fallback silence after an unpaced frame. */

typedef struct {
    bool tx_done;
    uint32_t last_tx, next_tx, last_signature;
    bool paced;
    bool toggle[2],toggle_valid[2];
} ir_hw_state_t;

static inline void ir_hw_idle(void) {
    /* SIO output latch and OE are set before exposing the pins. */
    gpio_init(PR_IR_TX); gpio_put(PR_IR_TX,false); gpio_set_dir(PR_IR_TX,GPIO_OUT);
    gpio_init(PR_IR_RX_EN); gpio_put(PR_IR_RX_EN,false); gpio_set_dir(PR_IR_RX_EN,GPIO_OUT);
    gpio_init(PR_IR_RX); gpio_set_dir(PR_IR_RX,GPIO_IN); gpio_disable_pulls(PR_IR_RX);
}

/* Generate carrier in hardware, gate it through GPIO override.
 * Force low before any mux/clock change and before restoring interrupts. */
static inline void ir_hw_gate(unsigned slice,bool mark) {
    if(mark) {
        pwm_set_counter(slice,0u);
        pwm_set_enabled(slice,true);
        gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
    } else {
        gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_LOW);
        pwm_set_enabled(slice,false);
    }
}
/* Diagnostic marks only: GP24 remains powered, GPIO IRQs stay enabled.
 * Each mark is at most 800 us, one-third carrier duty; hardware PWM handles
 * individual pulses. Normal protocol TX intentionally remains separate. */
static inline bool ir_hw_loop_mark(uint32_t carrier_hz,uint32_t mark_us){
    if(carrier_hz<30000u||carrier_hz>60000u||!mark_us||mark_us>800u)return false;
    uint32_t period=(clock_get_hz(clk_sys)+carrier_hz/2u)/carrier_hz;
    if(period<3u||period>65536u)return false;
    unsigned slice=pwm_gpio_to_slice_num(PR_IR_TX),channel=pwm_gpio_to_channel(PR_IR_TX);
    gpio_put(PR_IR_TX,false);gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_LOW);
    pwm_config cfg=pwm_get_default_config();
    pwm_config_set_clkdiv(&cfg,1.0f);pwm_config_set_wrap(&cfg,(uint16_t)(period-1u));
    pwm_init(slice,&cfg,false);pwm_set_chan_level(slice,channel,(uint16_t)(period/3u));
    gpio_set_function(PR_IR_TX,GPIO_FUNC_PWM);
    ir_hw_gate(slice,true);busy_wait_us_32(mark_us);ir_hw_gate(slice,false);
    gpio_set_function(PR_IR_TX,GPIO_FUNC_SIO);gpio_put(PR_IR_TX,false);
    gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
    return true;
}
static inline ir_status_t ir_hw_send_repeat(ir_hw_state_t *hw,const ir_code_t *code,ir_status_t success,bool repeat) {
    if(!ir_wave_safe(code)) return IR_TX_ERROR;
    uint32_t now=time_us_32();
    if(hw->tx_done && (hw->paced?((uint32_t)(now-hw->last_tx)<500000u&&(int32_t)(now-hw->next_tx)<0):(uint32_t)(now-hw->last_tx)<IR_TX_GAP_US))
        return IR_TX_COOLDOWN;
    /* A repeat-only waveform is meaningful only after its corresponding press.
     * Hash both waves and cadence; unrelated taps cannot inherit a repeat. */
    uint32_t signature=2166136261u;
    signature=(signature^code->carrier_hz)*16777619u;
    signature=(signature^code->initial_period)*16777619u;
    signature=(signature^code->repeat_period)*16777619u;
    signature=(signature^code->toggle_format)*16777619u;
    signature=(signature^code->count)*16777619u;
    for(unsigned i=0;i<code->count;++i)signature=(signature^code->duration[i])*16777619u;
    for(unsigned i=0;i<code->alternate_count;++i)signature=(signature^code->alternate[i])*16777619u;
    if(repeat&&(!hw->tx_done||hw->last_signature!=signature||
        (code->repeat_period&&hw->paced&&(uint32_t)(now-hw->last_tx)>500000u)))repeat=false;
    bool use_repeat=repeat&&code->repeat_period&&code->alternate_count;
    unsigned toggle_index=0;
    bool use_alt=false;
    if(code->toggle_format){
        if(code->toggle_format<2u||code->toggle_format>3u||!code->alternate_count||code->alternate_count>96u)return IR_TX_ERROR;
        toggle_index=code->toggle_format-2u;
        use_alt=hw->toggle_valid[toggle_index]?(repeat?hw->toggle[toggle_index]:!hw->toggle[toggle_index]):false;
        if(use_alt){
            uint32_t total,marks;
            if(!ir_wave_data_safe(NULL,code->alternate,code->alternate_count,code->carrier_hz,false,&total,&marks))return IR_TX_ERROR;
        }
    }
    gpio_put(PR_IR_RX_EN,false);
    gpio_put(PR_IR_TX,false);
    gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_LOW);
    unsigned slice=pwm_gpio_to_slice_num(PR_IR_TX);
    unsigned channel=pwm_gpio_to_channel(PR_IR_TX);
    uint32_t hz=clock_get_hz(clk_sys);
    uint32_t period=(hz+code->carrier_hz/2u)/code->carrier_hz;
    if(period<3u || period>65536u) {
        gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
        return IR_TX_ERROR;
    }
    pwm_config cfg=pwm_get_default_config();
    pwm_config_set_clkdiv(&cfg,1.0f);
    pwm_config_set_wrap(&cfg,(uint16_t)(period-1u));
    pwm_init(slice,&cfg,false);
    pwm_set_chan_level(slice,channel,(uint16_t)(period/3u));
    gpio_set_function(PR_IR_TX,GPIO_FUNC_PWM);
    uint32_t irq=save_and_disable_interrupts();
    bool sony_train=ir_sony_train_safe(code);
    uint32_t start=time_us_32();
    bool alternate=use_alt||use_repeat;
    unsigned count=alternate?code->alternate_count:code->count;
    for(unsigned i=0;i<count;++i) {
        uint32_t duration=alternate?code->alternate[i]:code->duration[i];
        ir_hw_gate(slice,(i&1u)==0u);
        if((use_repeat?code->repeat_extended:code->extended)&&(i&1u)&&duration>=(sony_train?6000u:IR_FRAME_GAP_US)){
            /* Carrier hard-off. Let USB and other IRQs run between packets. */
            restore_interrupts(irq);
            busy_wait_us_32(duration);
            irq=save_and_disable_interrupts();
        }else busy_wait_us_32(duration);
    }
    ir_hw_gate(slice,false);
    gpio_set_function(PR_IR_TX,GPIO_FUNC_SIO);
    gpio_put(PR_IR_TX,false);
    gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
    restore_interrupts(irq);
    hw->last_tx=time_us_32(); hw->tx_done=true;hw->last_signature=signature;
    uint32_t cadence=code->repeat_period?(repeat?code->repeat_period:code->initial_period):
        (code->toggle_format==2u?114000u:code->toggle_format==3u?107000u:0u);
    /* At least 2ms actual OFF after a frame even under interrupt latency. */
    hw->paced=cadence!=0u;
    hw->next_tx=start+cadence;
    if((int32_t)(hw->next_tx-(hw->last_tx+2000u))<0)hw->next_tx=hw->last_tx+2000u;
    if(code->toggle_format){hw->toggle[toggle_index]=use_alt;hw->toggle_valid[toggle_index]=true;}
    return success;
}
static inline ir_status_t ir_hw_send(ir_hw_state_t *hw,const ir_code_t *code,ir_status_t success){return ir_hw_send_repeat(hw,code,success,false);}
#endif
