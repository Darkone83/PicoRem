#include "touch.h"
#include "pico/stdlib.h"
#include "hardware/i2c.h"
#include "hardware/regs/i2c.h"
#include <stdio.h>
#include "usb_log.h"
#include <inttypes.h>
#include <string.h>

enum { TP_SDA=16, TP_SCL=17, TP_RST=18, TP_INT=19 };
enum { TP_PROBE_TIMEOUT_US=25000, TP_SAFE_BAUD=100000, TP_FAST_BAUD=400000 };
static unsigned tp_baud=TP_SAFE_BAUD, tp_actual_baud=TP_SAFE_BAUD, fast_failures;
static const uint8_t cmd_info[4]={0xD0,0x03,0x00,0x00};
static const uint8_t cmd_report[4]={0xD0,0x07,0x00,0x00};
static const uint8_t cmd_clear[4]={0xD0,0x00,0x02,0xAB};
static volatile uint32_t irq_count;
static int last_write, last_read;
static bool bus_initialized;
static unsigned resume_baud=TP_SAFE_BAUD;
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
    poll.phase=TP_IDLE;
    // Follow the V2 driver INT-low strap across touch reset. Assert reset first
    // to avoid driving INT against a running controller. Neither signal is
    // ever actively driven high. LCD reset is still untouched at this time.
    gpio_init(TP_RST);
    gpio_pull_up(TP_RST);
    gpio_put(TP_RST, false);
    gpio_set_dir(TP_RST, GPIO_OUT);
    sleep_ms(10);

    gpio_init(TP_INT);
    gpio_pull_up(TP_INT);
    gpio_put(TP_INT, false);
    gpio_set_dir(TP_INT, GPIO_OUT);
    sleep_ms(20);
    gpio_set_dir(TP_RST, GPIO_IN);
    sleep_ms(10);
    gpio_set_dir(TP_INT, GPIO_IN);
    gpio_set_input_enabled(TP_INT,true);
    sleep_ms(150);

    tp_baud=TP_SAFE_BAUD;tp_actual_baud=i2c_init(i2c0,tp_baud);bus_initialized=true;
    gpio_set_function(TP_SDA, GPIO_FUNC_I2C);
    gpio_set_function(TP_SCL, GPIO_FUNC_I2C);
    gpio_pull_up(TP_SDA);
    gpio_pull_up(TP_SCL);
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
    last_read=0;
    last_write=i2c_write_timeout_us(i2c0, PR_TOUCH_ADDR, command, 4,
                                   true, timeout);
    if (last_write!=4) return false;
    last_read=i2c_read_timeout_us(i2c0, PR_TOUCH_ADDR, data, len,
                                 false, timeout);
    return last_read==(int)len;
}


void touch_bus_report(void) {
    printf("Touch GPIO: GP16 SDA=%u GP17 SCL=%u GP18 RST=%u GP19 INT=%u\n",
           (unsigned)gpio_get(TP_SDA),(unsigned)gpio_get(TP_SCL),
           (unsigned)gpio_get(TP_RST),(unsigned)gpio_get(TP_INT));
}

void touch_scan(void) {
    touch_poll_cancel();
    // Manual read-address probes only; no writes to unknown devices.
    touch_bus_report();
    if (!gpio_get(TP_SDA) || !gpio_get(TP_SCL)) {
        puts("I2C scan skipped: SDA/SCL not both high at idle.");
        return;
    }
    unsigned found=0;
    puts("Scanning I2C0 GP16/17 (read-address probes)...");
    for (unsigned addr=0x08u;addr<=0x77u;++addr) {
        uint8_t b;
        int rc=i2c_read_timeout_us(i2c0,(uint8_t)addr,&b,1,false,2000);
        if (rc==1) {
            printf("I2C ACK: 0x%02X%s\n",addr,
                   addr==PR_TOUCH_ADDR?" (CST3530 expected)":"");
            ++found;
        }
    }
    printf("Scan complete: %u read-responsive address(es). A device can NACK a standalone read.\n",
           found);
}

bool touch_probe(void) {
    touch_poll_cancel();
    touch_bus_report();
    if (!gpio_get(TP_SDA) || !gpio_get(TP_SCL) || !gpio_get(TP_RST)) {
        puts("CST3530 probe skipped: SDA/SCL/RST must be high at idle.");
        return false;
    }
    touch_set_bus(TP_SAFE_BAUD);
    uint8_t info[50];
    for (unsigned attempt=0;attempt<5u;++attempt) {
        if (command_read(cmd_info,info,sizeof info,TP_PROBE_TIMEOUT_US)) {
            if (info[2]==0xCAu && info[3]==0xCAu) {
                uint32_t id=(uint32_t)info[0]|((uint32_t)info[1]<<8)|
                    ((uint32_t)info[2]<<16)|((uint32_t)info[3]<<24);
                unsigned width=(unsigned)info[28]|((unsigned)info[29]<<8);
                unsigned height=(unsigned)info[30]|((unsigned)info[31]<<8);
                uint32_t fw=(uint32_t)info[32]|((uint32_t)info[33]<<8)|
                    ((uint32_t)info[34]<<16)|((uint32_t)info[35]<<24);
                printf("CST3530 ID=%08" PRIX32 " native=%ux%u FW=%08" PRIX32 "\n",
                       id,width,height,fw);
                /* Verify the stable ID, dimensions and version in three INFO
                 * reports at fast speed. Retain proven slow mode if any
                 * checked field differs. No undocumented touch registers. */
                uint8_t check[50];bool fast_ok=true;
                touch_set_bus(TP_FAST_BAUD);
                for(unsigned i=0;i<3;++i){
                    if(!command_read(cmd_info,check,sizeof check,TP_PROBE_TIMEOUT_US)||
                       check[2]!=0xCAu||check[3]!=0xCAu||
                       memcmp(info,check,4)||memcmp(info+28,check+28,8)){fast_ok=false;break;}
                }
                if(!fast_ok)touch_set_bus(TP_SAFE_BAUD);
                printf("Touch bus %u Hz\n",tp_actual_baud);
                return true;
            }
            printf("CST3530 info signature %02X %02X (expected CA CA)\n",
                   (unsigned)info[2],(unsigned)info[3]);
        } else {
            printf("CST3530 INFO attempt %u: write=%d/4 read=%d/50\n",
                   attempt+1u,last_write,last_read);
        }
        sleep_ms(10);
    }
    return false;
}

/* Reset the I2C peripheral on an uncertain transaction, releasing SDA/SCL.
 * SDK init resets restart_on_next too, so manual diagnostics can still use
 * the blocking SDK calls independently of this FIFO state machine. */
static void touch_bus_recover(void){
    i2c_deinit(i2c0);
    tp_actual_baud=i2c_init(i2c0,tp_baud);
}
bool touch_poll_busy(void){return poll.phase!=TP_IDLE;}
void touch_poll_cancel(void){
    if(touch_poll_busy()){poll.phase=TP_IDLE;touch_bus_recover();}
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
    resume_baud=tp_baud;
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
    gpio_put(TP_RST,false);gpio_disable_pulls(TP_RST);gpio_set_dir(TP_RST,GPIO_OUT);
}
void touch_resume(void){
    touch_hw_prepare();
    touch_set_bus(resume_baud);
    gpio_acknowledge_irq(TP_INT,GPIO_IRQ_EDGE_FALL);
}

uint32_t touch_irq_count(void) { return irq_count; }
