#include "touch.h"
#include "pico/stdlib.h"
#include "hardware/i2c.h"
#include "hardware/regs/i2c.h"
#include <string.h>

enum { TP_SDA=16, TP_SCL=17, TP_RST=18, TP_INT=19 };
enum { TP_PROBE_TIMEOUT_US=25000, TP_SAFE_BAUD=100000, TP_FAST_BAUD=400000 };
static unsigned tp_baud=TP_SAFE_BAUD, tp_actual_baud=TP_SAFE_BAUD, fast_failures;
static const uint8_t cmd_info[4]={0xD0,0x03,0x00,0x00};
static const uint8_t cmd_report[4]={0xD0,0x07,0x00,0x00};
static const uint8_t cmd_clear[4]={0xD0,0x00,0x02,0xAB};
static volatile uint32_t irq_count;
static bool bus_initialized,reset_held;
static const char *last_check="not probed";
const char *touch_check_text(void){return last_check;}
enum { TP_IDLE, TP_REPORT, TP_CLEAR };
static struct {
    uint8_t phase,written,issued,received;
    bool read_ok;
    uint32_t progress;
    uint8_t frame[32];
} poll;

static void touch_irq(unsigned gpio, uint32_t events) {
    if (gpio==TP_INT && (events&GPIO_IRQ_EDGE_FALL)) ++irq_count;
}

void touch_hw_prepare(void) {
    memset(&poll,0,sizeof poll);
    gpio_set_irq_enabled(TP_INT,GPIO_IRQ_EDGE_FALL,false);
    // Follow the V2 driver INT-low strap across touch reset. Assert reset first
    // to avoid driving INT against a running controller. Neither signal is
    // ever actively driven high. LCD reset is still untouched at this time.
    /* A dormant reset is already asserted. Do not briefly release it
     * with gpio_init before applying the INT-low startup strap. */
    if(!reset_held)gpio_init(TP_RST);
    gpio_set_input_enabled(TP_RST,true);
    gpio_pull_up(TP_RST);
    gpio_put(TP_RST, false);
    gpio_set_dir(TP_RST, GPIO_OUT);
    sleep_ms(10);

    gpio_init(TP_INT);
    gpio_pull_up(TP_INT);
    gpio_put(TP_INT, false);
    gpio_set_dir(TP_INT, GPIO_OUT);
    sleep_ms(20);
    gpio_set_dir(TP_RST, GPIO_IN);reset_held=false;
    sleep_ms(10);
    gpio_set_dir(TP_INT, GPIO_IN);
    gpio_set_input_enabled(TP_INT,true);
    sleep_ms(150);

    tp_baud=TP_SAFE_BAUD;tp_actual_baud=i2c_init(i2c0,tp_baud);bus_initialized=true;
    gpio_set_function(TP_SDA, GPIO_FUNC_I2C);
    gpio_set_function(TP_SCL, GPIO_FUNC_I2C);
    // Dormant explicitly disables both pads. Restore their input receivers.
    gpio_set_input_enabled(TP_SDA,true);
    gpio_set_input_enabled(TP_SCL,true);
    gpio_pull_up(TP_SDA);
    gpio_pull_up(TP_SCL);
    fast_failures=0;
    gpio_acknowledge_irq(TP_INT,GPIO_IRQ_EDGE_FALL);
    gpio_set_irq_enabled_with_callback(TP_INT, GPIO_IRQ_EDGE_FALL,
                                       true, touch_irq);
}

/* I2C follows clk_sys. Reapply the selected mode after CPU scaling/wake. */
static void touch_set_bus(unsigned baud){tp_baud=baud;tp_actual_baud=i2c_set_baudrate(i2c0,baud);fast_failures=0;}
void touch_clock_changed(void){if(bus_initialized&&!touch_poll_busy())tp_actual_baud=i2c_set_baudrate(i2c0,tp_baud);}
unsigned touch_bus_hz(void){return tp_actual_baud;}
static unsigned report_timeout(void){return tp_baud==TP_FAST_BAUD?8000u:25000u;}
static bool command_read(const uint8_t command[4], uint8_t *data, size_t len,unsigned timeout) {
    // CST3530 takes a big-endian 32-bit command; the response must be read
    // after a repeated START, without a STOP between write and read.
    int last_write=i2c_write_timeout_us(i2c0, PR_TOUCH_ADDR, command, 4,
                                   true, timeout);
    if (last_write!=4) return false;
    int last_read=i2c_read_timeout_us(i2c0, PR_TOUCH_ADDR, data, len,
                                 false, timeout);
    return last_read==(int)len;
}


static bool touch_bus_released(void){
    return bus_initialized&&gpio_get(TP_SDA)&&gpio_get(TP_SCL)&&gpio_get(TP_RST);
}

static void touch_bus_recover(void);
/* INFO alone cannot prove that the touch report/ACK path works. This
 * is a bounded commissioning transaction, never a normal input event.
 * A successfully transferred empty report is legitimate idle data. */
static bool touch_verify_report(void){
    uint8_t frame[32];touch_sample_t sample={0};
    bool read=command_read(cmd_report,frame,sizeof frame,TP_PROBE_TIMEOUT_US);
    if(!read)touch_bus_recover(); /* Clear restart-on-next after a failed read. */
    bool ack=i2c_write_timeout_us(i2c0,PR_TOUCH_ADDR,cmd_clear,sizeof cmd_clear,
                                  false,TP_PROBE_TIMEOUT_US)==(int)sizeof cmd_clear;
    if(!read){last_check="report read failed";return false;}
    if(!ack){last_check="report ACK failed";return false;}
    if(touch_decode_cst3530(frame,sizeof frame,&sample)<TOUCH_NONE){
        last_check="malformed report";return false;
    }
    last_check="INFO/report/ACK OK";return true;
}
static bool touch_verify_info(uint8_t info[50]){
    if(!command_read(cmd_info,info,50,TP_PROBE_TIMEOUT_US)){
        last_check="INFO read failed";return false;
    }
    if(info[2]!=0xCAu||info[3]!=0xCAu){last_check="INFO ID invalid";return false;}
    return true;
}
static bool touch_probe_end(bool ready){
    gpio_acknowledge_irq(TP_INT,GPIO_IRQ_EDGE_FALL);
    gpio_set_irq_enabled(TP_INT,GPIO_IRQ_EDGE_FALL,ready);
    return ready;
}
bool touch_probe(void) {
    touch_poll_cancel();
    gpio_set_irq_enabled(TP_INT,GPIO_IRQ_EDGE_FALL,false);
    if (!touch_bus_released()) {
        last_check="SDA/SCL/reset not released";return touch_probe_end(false);
    }
    touch_set_bus(TP_SAFE_BAUD);
    uint8_t info[50];
    for (unsigned attempt=0;attempt<5u;++attempt) {
        if(touch_verify_info(info)&&touch_verify_report()){
            /* Verify the stable ID, dimensions and version as before,
             * plus report/ACK traffic at the selected bus speed. */
            uint8_t check[50];bool fast_ok=true;
            touch_set_bus(TP_FAST_BAUD);
            for(unsigned i=0;i<3;++i){
                if(!touch_verify_info(check)||memcmp(info,check,4)||
                   memcmp(info+28,check+28,8)){fast_ok=false;break;}
            }
            if(fast_ok)fast_ok=touch_verify_report();
            if(!fast_ok)return touch_recover_safe();
            return touch_probe_end(true);
        }
        /* Do not carry SDK restart/abort state into the next attempt. */
        touch_bus_recover();
        sleep_ms(10);
    }
    return touch_probe_end(false);
}

/* Reset the I2C peripheral on an uncertain transaction, releasing SDA/SCL.
 * SDK init resets restart_on_next too, so probe/retry can still use
 * the blocking SDK calls independently of this FIFO state machine. */
static void touch_bus_recover(void){
    i2c_deinit(i2c0);
    tp_actual_baud=i2c_init(i2c0,tp_baud);
}
bool touch_poll_busy(void){return poll.phase!=TP_IDLE;}
void touch_poll_cancel(void){
    if(touch_poll_busy()){poll.phase=TP_IDLE;touch_bus_recover();}
}
void touch_quarantine(void){
    touch_poll_cancel();
    gpio_set_irq_enabled(TP_INT,GPIO_IRQ_EDGE_FALL,false);
    gpio_acknowledge_irq(TP_INT,GPIO_IRQ_EDGE_FALL);
}
static void touch_begin_phase(uint8_t phase){
    i2c_hw_t *hw=i2c_get_hw(i2c0);
    hw->enable=0;
    hw->tar=PR_TOUCH_ADDR;
    (void)hw->clr_tx_abrt;(void)hw->clr_stop_det;
    hw->enable=1;
    poll.phase=phase;poll.written=0;poll.issued=0;poll.received=0;
    poll.progress=time_us_32();
}
bool touch_poll_start(void){
    if(!bus_initialized||touch_poll_busy())return false;
    poll.read_ok=false;
    touch_begin_phase(TP_REPORT);
    return true;
}
/* The DW_apb_i2c controller generates START, repeated START, ACK/NACK and
 * STOP. The software only fills/drains its 16-word FIFOs. At most 32
 * received bytes and 16 queued words are serviced per application pass.
 * Cap outstanding reads at FIFO depth so a delayed MCU cannot overrun RX.
 * A missing/stuck device is recovered after a no-progress deadline. */
bool touch_poll_service(touch_sample_t *sample,touch_result_t *result){
    if(!touch_poll_busy())return false;
    i2c_hw_t *hw=i2c_get_hw(i2c0);
    const bool report=poll.phase==TP_REPORT;
    bool failed=(hw->raw_intr_stat&I2C_IC_RAW_INTR_STAT_TX_ABRT_BITS)!=0;
    bool progress=false;
    if(!failed){
        while(report&&poll.received<sizeof poll.frame&&i2c_get_read_available(i2c0)){
            poll.frame[poll.received++]=(uint8_t)hw->data_cmd;progress=true;
        }
        size_t room=i2c_get_write_available(i2c0);
        while(room&&poll.written<4u){
            const uint8_t *cmd=report?cmd_report:cmd_clear;
            uint32_t word=cmd[poll.written++];
            if(!report&&poll.written==4u)word|=I2C_IC_DATA_CMD_STOP_BITS;
            hw->data_cmd=word;--room;progress=true;
        }
        while(report&&room&&poll.written==4u&&poll.issued<sizeof poll.frame&&
              (unsigned)(poll.issued-poll.received)<16u){
            uint32_t word=I2C_IC_DATA_CMD_CMD_BITS;
            if(!poll.issued)word|=I2C_IC_DATA_CMD_RESTART_BITS;
            if(++poll.issued==sizeof poll.frame)word|=I2C_IC_DATA_CMD_STOP_BITS;
            hw->data_cmd=word;--room;progress=true;
        }
        const uint32_t flags=hw->raw_intr_stat;
        failed=(flags&I2C_IC_RAW_INTR_STAT_TX_ABRT_BITS)!=0;
        /* STOP_DET can arrive before the final RX word crosses the APB.
         * Leave it latched until all report bytes have been consumed. */
        if(!failed&&(flags&I2C_IC_RAW_INTR_STAT_STOP_DET_BITS)&&
           (report?poll.received==sizeof poll.frame:poll.written==4u)){
            (void)hw->clr_stop_det;
            if(report){poll.read_ok=true;touch_begin_phase(TP_CLEAR);return false;}
            *result=poll.read_ok?touch_decode_cst3530(poll.frame,sizeof poll.frame,sample):TOUCH_IO_ERROR;
            goto done;
        }
        if(progress)poll.progress=time_us_32();
        else if((uint32_t)(time_us_32()-poll.progress)>=report_timeout())failed=true;
    }
    if(!failed)return false;
    touch_bus_recover();
    if(report){
        /* Preserve the established ACK contract even after a bad read. */
        poll.read_ok=false;touch_begin_phase(TP_CLEAR);return false;
    }
    *result=TOUCH_IO_ERROR;
done:
    poll.phase=TP_IDLE;
    if(*result==TOUCH_IO_ERROR||*result==TOUCH_BAD_FRAME){
        if(tp_baud==TP_FAST_BAUD&&++fast_failures>=2u)touch_set_bus(TP_SAFE_BAUD);
    }else fast_failures=0;
    return true;
}
void touch_suspend(void){
    touch_poll_cancel();
    gpio_set_irq_enabled(TP_INT,GPIO_IRQ_EDGE_FALL,false);
    gpio_acknowledge_irq(TP_INT,GPIO_IRQ_EDGE_FALL);
    if(bus_initialized)i2c_deinit(i2c0);
    bus_initialized=false;tp_actual_baud=0;
    /* Release the bus: never sink current through external bus pull-ups. */
    gpio_init(TP_SDA);gpio_set_dir(TP_SDA,GPIO_IN);gpio_disable_pulls(TP_SDA);
    gpio_init(TP_SCL);gpio_set_dir(TP_SCL,GPIO_IN);gpio_disable_pulls(TP_SCL);
    gpio_disable_pulls(TP_INT);
    gpio_set_input_enabled(TP_SDA,false);gpio_set_input_enabled(TP_SCL,false);
    gpio_set_input_enabled(TP_INT,false);
    /* No guessed controller sleep opcodes. Hold its known active-low
     * hardware reset until a physical key wakes the MCU. */
    gpio_put(TP_RST,false);gpio_disable_pulls(TP_RST);gpio_set_dir(TP_RST,GPIO_OUT);reset_held=true;
}
bool touch_resume(void){
    /* A reset controller is a new bus session. Start with the same strap,
     * settling time and INFO/report/ACK validation used at boot; never trust old baud. */
    touch_hw_prepare();
    return touch_probe();
}
bool touch_recover_safe(void){
    /* Bounded retry: reset I2C0 only. Keep the shared reset untouched.
     * Safe-speed INFO, report and ACK must all succeed before going live. */
    if(!bus_initialized){last_check="I2C not initialized";return false;}
    touch_poll_cancel();
    gpio_set_irq_enabled(TP_INT,GPIO_IRQ_EDGE_FALL,false);
    tp_baud=TP_SAFE_BAUD;
    touch_bus_recover();
    fast_failures=0;
    if(!touch_bus_released()){last_check="SDA/SCL/reset not released";return touch_probe_end(false);}
    uint8_t info[50];
    return touch_probe_end(touch_verify_info(info)&&touch_verify_report());
}

uint32_t touch_irq_count(void) { return irq_count; }
