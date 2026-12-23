#ifndef PR_IR_HW_H
#define PR_IR_HW_H
/* Header-only hardware adaptation; use the PWM and clocks targets already
 * linked by the known-good Pico SDK 2.3.0 project. No CMake modifications. */
#include "ir_logic.h"
#include "pico/stdlib.h"
#include "hardware/pwm.h"
#include "hardware/clocks.h"
#include "hardware/sync.h"
#include "hardware/pio.h"
#include "hardware/dma.h"
#include "ir_pio_wave.h"

#define PR_IR_TX 21u
#define PR_IR_RX 23u
#define PR_IR_RX_EN 24u
#define IR_TX_GAP_US 50000u /* Fallback silence after an unpaced frame. */

typedef struct {
    bool tx_done;
    uint32_t last_tx, next_tx, last_signature;
    bool paced;
    bool toggle[2],toggle_valid[2];
    bool running,complete,failed,attempted,available;
    uint8_t owner,toggle_index;
    bool toggle_commit,use_alt;
    uint32_t deadline,start,cadence,signature,owner_token;
    PIO pio;
    int sm,dma;
    unsigned offset;
    uint32_t words[PR_IR_PIO_WORDS];
    uint32_t async_frames,fallback_frames,timeouts;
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
static inline ir_status_t ir_hw_prepare(ir_hw_state_t *hw,const ir_code_t *code,bool repeat, bool *alternate,bool *repeat_wave,unsigned *toggle, uint32_t *sig,uint32_t *cadence) {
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
    *alternate=use_alt||use_repeat;*repeat_wave=use_repeat;*toggle=toggle_index;*sig=signature;
    *cadence=code->repeat_period?(repeat?code->repeat_period:code->initial_period):
        (code->toggle_format==2u?114000u:code->toggle_format==3u?107000u:0u);
    return IR_REPLAY_SENT;
}
static inline void ir_hw_finish(ir_hw_state_t *hw,uint32_t start,uint32_t cadence,uint32_t signature,
        bool toggle_commit,unsigned toggle_index,bool use_alt){
    hw->last_tx=time_us_32();hw->tx_done=true;hw->last_signature=signature;
    hw->paced=cadence!=0u;hw->next_tx=start+cadence;
    if((int32_t)(hw->next_tx-(hw->last_tx+2000u))<0)hw->next_tx=hw->last_tx+2000u;
    if(toggle_commit){hw->toggle[toggle_index]=use_alt;hw->toggle_valid[toggle_index]=true;}
}
/* Legacy exact-timing path for rare sub-cycle RAW data or unavailable
 * PIO resources. No fallback is attempted after asynchronous TX starts. */
static inline ir_status_t ir_hw_legacy(ir_hw_state_t *hw,const ir_code_t *code,ir_status_t success,
        bool alternate,bool use_repeat,unsigned toggle_index,uint32_t signature,uint32_t cadence) {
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
    ir_hw_finish(hw,start,cadence,signature,code->toggle_format!=0,toggle_index,alternate);
    return success;
}

/* All entry/exit and completion handling is owned by core 0. PIO is
 * responsible for both carrier and envelope; the only DMA reads are
 * from the persistent, SRAM-resident waveform buffer. A FIFO stall is
 * always side-set LOW. No IRQ handler is shared with USB/touch. */
enum {PR_IR_OWNER_NONE,PR_IR_OWNER_KEY,PR_IR_OWNER_ACTIVITY,PR_IR_OWNER_BLASTER,PR_IR_OWNER_STUDIO,PR_IR_OWNER_USB};
static inline bool ir_hw_pio_init(ir_hw_state_t *hw){
    if(hw->attempted)return hw->available;
    hw->attempted=true;
    uint16_t ins[11]={
        pio_encode_pull(false,true),pio_encode_mov(pio_x,pio_osr),
        pio_encode_jmp_not_x(10),pio_encode_jmp_x_dec(4),
        (uint16_t)(pio_encode_nop()|pio_encode_sideset(1,1)|pio_encode_delay(3)),
        (uint16_t)(pio_encode_jmp_x_dec(4)|pio_encode_delay(7)),
        pio_encode_pull(false,true),pio_encode_mov(pio_x,pio_osr),
        pio_encode_jmp_x_dec(8),pio_encode_jmp(0),pio_encode_irq_wait(true,0)
    };
    const struct pio_program program={.instructions=ins,.length=11,.origin=-1};
    for(unsigned i=0;i<2;++i){
        PIO p=i?pio1:pio0;
        int sm=pio_claim_unused_sm(p,false);
        if(sm<0)continue;
        if(!pio_can_add_program(p,&program)){pio_sm_unclaim(p,(unsigned)sm);continue;}
        int dma=dma_claim_unused_channel(false);
        if(dma<0){pio_sm_unclaim(p,(unsigned)sm);return false;}
        int offset=pio_add_program(p,&program);
        if(offset<0){dma_channel_unclaim((unsigned)dma);pio_sm_unclaim(p,(unsigned)sm);continue;}
        hw->pio=p;hw->sm=sm;hw->dma=dma;hw->offset=(unsigned)offset;
        hw->available=true;return true;
    }
    return false;
}
static inline void ir_hw_pio_stop(ir_hw_state_t *hw){
    /* Assert the pad override before touching DMA/SM: no extra carrier
     * if a timeout, user cancellation or dormant transition races. */
    gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_LOW);
    pio_sm_set_enabled(hw->pio,(unsigned)hw->sm,false);
    if(dma_channel_is_busy((unsigned)hw->dma))dma_channel_abort((unsigned)hw->dma);
    pio_sm_clear_fifos(hw->pio,(unsigned)hw->sm);
    pio_interrupt_clear(hw->pio,(unsigned)hw->sm);
    gpio_set_function(PR_IR_TX,GPIO_FUNC_SIO);gpio_put(PR_IR_TX,false);
    gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
}
static inline void ir_hw_service(ir_hw_state_t *hw){
    if(!hw->running)return;
    bool done=pio_interrupt_get(hw->pio,(unsigned)hw->sm);
    if(!done&&(int32_t)(time_us_32()-hw->deadline)<0)return;
    ir_hw_pio_stop(hw);
    hw->running=false;hw->failed=!done;hw->complete=hw->owner!=PR_IR_OWNER_NONE;
    if(done){
        ++hw->async_frames;
        ir_hw_finish(hw,hw->start,hw->cadence,hw->signature,hw->toggle_commit,hw->toggle_index,hw->use_alt);
    }else{
        ++hw->timeouts;
        /* No retry after uncertain optical output; enforce off-gap. */
        hw->last_tx=time_us_32();hw->tx_done=true;hw->paced=false;hw->last_signature=0;
        if(hw->toggle_commit)hw->toggle_valid[hw->toggle_index]=false;
    }
}
static inline bool ir_hw_owned(const ir_hw_state_t *hw,unsigned owner){
    return hw->owner==owner&&(hw->running||hw->complete);
}
static inline void ir_hw_forget(ir_hw_state_t *hw,unsigned owner){
    /* Finish an already launched optical frame without assigning its
     * eventual result to a new profile, gesture, or activity. */
    if(hw->owner==owner){hw->owner=PR_IR_OWNER_NONE;hw->complete=false;}
}
static inline ir_status_t ir_hw_send_async(ir_hw_state_t *hw,const ir_code_t *code,
        ir_status_t success,bool repeat,unsigned owner,uint32_t token){
    ir_hw_service(hw);
    if(hw->complete){
        if(hw->owner!=owner||hw->owner_token!=token)return IR_TX_COOLDOWN;
        bool failed=hw->failed;hw->complete=false;hw->owner=PR_IR_OWNER_NONE;
        return failed?IR_TX_ERROR:success;
    }
    if(hw->running)return IR_TX_COOLDOWN;
    bool alternate=false,use_repeat=false;unsigned toggle_index=0;
    uint32_t signature=0,cadence=0;
    ir_status_t ready=ir_hw_prepare(hw,code,repeat,&alternate,&use_repeat,&toggle_index,&signature,&cadence);
    if(ready!=IR_REPLAY_SENT)return ready;
    unsigned n=0;uint32_t duration=0;
    if(!ir_hw_pio_init(hw)||!pr_ir_pio_encode(code,alternate,hw->words,&n,&duration)){
        ++hw->fallback_frames;
        return ir_hw_legacy(hw,code,success,alternate,use_repeat,toggle_index,signature,cadence);
    }
    unsigned sm=(unsigned)hw->sm,dma=(unsigned)hw->dma,off=hw->offset;
    PIO p=hw->pio;
    gpio_put(PR_IR_RX_EN,false);
    gpio_put(PR_IR_TX,false);gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_LOW);
    pio_sm_set_enabled(p,sm,false);
    pio_sm_config cfg=pio_get_default_sm_config();
    sm_config_set_wrap(&cfg,off,off+10u);
    sm_config_set_sideset(&cfg,1,false,false);
    sm_config_set_sideset_pins(&cfg,PR_IR_TX);
    sm_config_set_fifo_join(&cfg,PIO_FIFO_JOIN_TX);
    sm_config_set_clkdiv(&cfg,(float)clock_get_hz(clk_sys)/(float)(code->carrier_hz*PR_IR_PIO_TICKS_PER_CARRIER));
    if(pio_sm_init(p,sm,off,&cfg)!=0||
       pio_sm_set_consecutive_pindirs(p,sm,PR_IR_TX,1,true)!=0){
        hw->available=false;gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
        ++hw->fallback_frames;
        return ir_hw_legacy(hw,code,success,alternate,use_repeat,toggle_index,signature,cadence);
    }
    pio_sm_set_pins_with_mask(p,sm,0u,1u<<PR_IR_TX);
    pio_gpio_init(p,PR_IR_TX);
    pio_interrupt_clear(p,sm);
    dma_channel_config dc=dma_channel_get_default_config(dma);
    channel_config_set_transfer_data_size(&dc,DMA_SIZE_32);
    channel_config_set_read_increment(&dc,true);
    channel_config_set_write_increment(&dc,false);
    channel_config_set_dreq(&dc,pio_get_dreq(p,sm,true));
    channel_config_set_high_priority(&dc,true);
    dma_channel_configure(dma,&dc,&p->txf[sm],hw->words,n,false);
    hw->signature=signature;hw->cadence=cadence;hw->toggle_index=(uint8_t)toggle_index;
    hw->toggle_commit=code->toggle_format!=0;hw->use_alt=alternate;
    hw->owner=(uint8_t)owner;hw->owner_token=token;hw->running=true;hw->complete=false;hw->failed=false;
    dma_start_channel_mask(1u<<dma);
    hw->start=time_us_32();hw->deadline=hw->start+duration+15000u;
    gpio_set_outover(PR_IR_TX,GPIO_OVERRIDE_NORMAL);
    pio_sm_set_enabled(p,sm,true);
    return IR_TX_COOLDOWN;
}
/* Existing synchronous external/diagnostic call contract: only acknowledge
 * a completed frame. The ordinary key/activity/blaster path never waits. */
static inline ir_status_t ir_hw_send_repeat(ir_hw_state_t *hw,const ir_code_t *code,ir_status_t success,bool repeat){
    if(hw->running||hw->complete)return IR_TX_COOLDOWN;
    ir_status_t r=ir_hw_send_async(hw,code,success,repeat,PR_IR_OWNER_STUDIO,0);
    while(r==IR_TX_COOLDOWN&&ir_hw_owned(hw,PR_IR_OWNER_STUDIO)){
        sleep_us(100);r=ir_hw_send_async(hw,code,success,repeat,PR_IR_OWNER_STUDIO,0);
    }
    return r;
}
static inline ir_status_t ir_hw_send(ir_hw_state_t *hw,const ir_code_t *code,ir_status_t success){return ir_hw_send_repeat(hw,code,success,false);}
#endif
