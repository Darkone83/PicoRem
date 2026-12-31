#include "display.h"
#include "pico/stdlib.h"
#include "hardware/spi.h"
#include "hardware/pwm.h"
#include "hardware/clocks.h"
#include "hardware/dma.h"
#include <string.h>

/* Modest 24 MHz request (20.833 MHz with a 125 MHz peripheral clock).
 * Within the ST7789T3 write timing limit; ribbon/PCB signal integrity
 * still requires bench verification. The proven 8 MHz compatibility
 * path is unchanged. Restore 16000000u here if the fast mode is marginal. */
#ifndef PR_LCD_SPI_HZ
#define PR_LCD_SPI_HZ 24000000u
#endif
#ifndef PR_LCD_SAFE_DEFAULT
#define PR_LCD_SAFE_DEFAULT 0
#endif

// PicoRem schematic GPIOs, not the stock Pico default SPI pins.
enum { LCD_SCK=2, LCD_MOSI=3, LCD_DC=4, LCD_CS=5, LCD_RST=6, LCD_BL=7 };
static bool initialized, sleeping, pwm_active, touch_reset;
static bool rotated,rotation_pending;
static unsigned wanted=100, lcd_hz;
static bool lcd_safe=PR_LCD_SAFE_DEFAULT;
static void (*lcd_wait_hook)(void);
void display_set_wait_hook(void (*hook)(void)){lcd_wait_hook=hook;}
static void lcd_wait_pump(void){if(lcd_wait_hook)lcd_wait_hook();}
static void lcd_wait_delay(unsigned ms){
    uint32_t until=time_us_32()+ms*1000u;
    while((int32_t)(time_us_32()-until)<0){
        lcd_wait_pump();sleep_us(100);
    }
}
unsigned display_bus_hz(void){return lcd_hz;}
void display_use_safe_bus(bool safe){display_flush();lcd_safe=safe;if(initialized&&!sleeping)lcd_hz=spi_set_baudrate(spi0,safe?8000000u:PR_LCD_SPI_HZ);}
bool display_safe_bus(void){return lcd_safe;}
static void output(unsigned pin, bool value) {
    gpio_init(pin); gpio_put(pin, value); gpio_set_dir(pin, GPIO_OUT);
}
static void command(uint8_t cmd, const uint8_t *data, size_t len) {
    gpio_put(LCD_CS, 0);
    gpio_put(LCD_DC, 0);
    spi_write_blocking(spi0, &cmd, 1);
    if (len) {
        gpio_put(LCD_DC, 1);
        spi_write_blocking(spi0, data, len);
    }
    gpio_put(LCD_CS, 1);
}
/* Use native 16-bit SPI frames for RGB565, preserving the original wire
 * byte order. Keep the original 8-bit path in compatibility mode. The
 * synchronous fallback does not claim additional DMA channels. */
static void pixel_stream(const uint16_t *src,size_t count,bool increment){
    if(lcd_safe){
        uint8_t block[256];
        while(count){
            size_t n=count>128u?128u:count;
            for(size_t i=0;i<n;++i){uint16_t c=increment?*src++:*src;block[2*i]=(uint8_t)(c>>8);block[2*i+1]=(uint8_t)c;}
            spi_write_blocking(spi0,block,n*2u);count-=n;lcd_wait_pump();
        }
    }else if(increment){
        while(count){size_t n=count>128u?128u:count;spi_write16_blocking(spi0,src,n);src+=n;count-=n;lcd_wait_pump();}
    }
    else{
        uint16_t block[128];for(unsigned i=0;i<128;++i)block[i]=*src;
        while(count){size_t n=count>128u?128u:count;spi_write16_blocking(spi0,block,n);count-=n;lcd_wait_pump();}
    }
    while(spi_is_busy(spi0))tight_loop_contents();
}
static bool pixel_begin(unsigned x,unsigned y,unsigned w,unsigned h){
    if(sleeping||!w||!h||x>=LCD_WIDTH||y>=LCD_HEIGHT||w>LCD_WIDTH-x||h>LCD_HEIGHT-y)return false;
    unsigned x2=x+w-1,y2=y+h-1;
    uint8_t col[]={x>>8,x&255,x2>>8,x2&255},row[]={y>>8,y&255,y2>>8,y2&255};
    command(0x2A,col,4);command(0x2B,row,4);
    uint8_t cmd=0x2C;
    gpio_put(LCD_CS,0);gpio_put(LCD_DC,0);
    spi_write_blocking(spi0,&cmd,1);
    gpio_put(LCD_DC,1);
    if(!lcd_safe)spi_set_format(spi0,16,SPI_CPOL_0,SPI_CPHA_0,SPI_MSB_FIRST);
    return true;
}
static void pixel_end(void){
    gpio_put(LCD_CS,1);
    if(!lcd_safe)spi_set_format(spi0,8,SPI_CPOL_0,SPI_CPHA_0,SPI_MSB_FIRST);
}
/* Core 0 owns the draw queue. The LCD is a framebuffer; only two small
 * SRAM tiles are required. Never DMA from a caller's stack, mutable
 * renderer scratch, or XIP flash. Solid fills use a stable single pixel.
 * Paired RX DMA drains SPI's receive FIFO while TX is active. */
#define LCD_DMA_QUEUE 16u
#define LCD_DMA_TILE_PIXELS 960u
#define LCD_DMA_TILES 2u
typedef struct {
    uint16_t x,y,w,h,color;
    int8_t tile; /* -1 = nonincrementing fill */
} lcd_job_t;
static lcd_job_t lcd_jobs[LCD_DMA_QUEUE];
static uint16_t lcd_tiles[LCD_DMA_TILES][LCD_DMA_TILE_PIXELS];
static bool lcd_tile_used[LCD_DMA_TILES],lcd_dma_claimed,lcd_dma_running;
static unsigned lcd_head,lcd_count;
static int lcd_dma_tx=-1,lcd_dma_rx=-1;
static uint16_t lcd_rx_sink;
static uint32_t lcd_dma_deadline;
static bool lcd_fault;
static void display_spi_enable(void);
static bool display_dma_init(void){
    if(lcd_dma_claimed)return lcd_dma_tx>=0&&lcd_dma_rx>=0;
    lcd_dma_claimed=true;
    lcd_dma_tx=dma_claim_unused_channel(false);
    if(lcd_dma_tx<0)return false;
    lcd_dma_rx=dma_claim_unused_channel(false);
    if(lcd_dma_rx<0){dma_channel_unclaim((unsigned)lcd_dma_tx);lcd_dma_tx=-1;return false;}
    return true;
}
bool display_busy(void){return lcd_count!=0||lcd_dma_running;}
bool display_take_fault(void){bool v=lcd_fault;lcd_fault=false;return v;}
void display_service(void){
    if(lcd_dma_running){
        if(dma_channel_is_busy((unsigned)lcd_dma_tx)||dma_channel_is_busy((unsigned)lcd_dma_rx)||spi_is_busy(spi0)){
            if((int32_t)(time_us_32()-lcd_dma_deadline)<0)return;
            /* Abort before touching the SPI registers; terminate the
             * partial rectangle and retry future drawing via proven safe SPI. */
            dma_channel_abort((unsigned)lcd_dma_tx);dma_channel_abort((unsigned)lcd_dma_rx);
            gpio_put(LCD_CS,1);spi_deinit(spi0);
            lcd_dma_running=false;lcd_head=lcd_count=0;
            memset(lcd_tile_used,0,sizeof lcd_tile_used);
            lcd_fault=true;lcd_safe=true;
            display_spi_enable();return;
        }
        pixel_end();
        lcd_job_t *j=&lcd_jobs[lcd_head];
        if(j->tile>=0)lcd_tile_used[(unsigned)j->tile]=false;
        lcd_head=(lcd_head+1u)%LCD_DMA_QUEUE;--lcd_count;
        lcd_dma_running=false;
    }
    while(lcd_count&&!lcd_dma_running){
        lcd_job_t *j=&lcd_jobs[lcd_head];
        if(!pixel_begin(j->x,j->y,j->w,j->h)){
            if(j->tile>=0)lcd_tile_used[(unsigned)j->tile]=false;
            lcd_head=(lcd_head+1u)%LCD_DMA_QUEUE;--lcd_count;continue;
        }
        unsigned tx=(unsigned)lcd_dma_tx,rx=(unsigned)lcd_dma_rx;
        const uint16_t *src=j->tile>=0?lcd_tiles[(unsigned)j->tile]:&j->color;
        uint32_t n=(uint32_t)j->w*j->h;
        /* Commands use blocking SPI which drains RX. Clear stale data
         * before enabling paired channels and preserve transfer order. */
        while(spi_is_readable(spi0))(void)spi_get_hw(spi0)->dr;
        dma_channel_config tc=dma_channel_get_default_config(tx);
        channel_config_set_transfer_data_size(&tc,DMA_SIZE_16);
        channel_config_set_read_increment(&tc,j->tile>=0);
        channel_config_set_write_increment(&tc,false);
        channel_config_set_dreq(&tc,spi_get_dreq(spi0,true));
        dma_channel_config rc=dma_channel_get_default_config(rx);
        channel_config_set_transfer_data_size(&rc,DMA_SIZE_16);
        channel_config_set_read_increment(&rc,false);
        channel_config_set_write_increment(&rc,false);
        channel_config_set_dreq(&rc,spi_get_dreq(spi0,false));
        dma_channel_configure(rx,&rc,&lcd_rx_sink,&spi_get_hw(spi0)->dr,n,false);
        dma_channel_configure(tx,&tc,&spi_get_hw(spi0)->dr,src,n,false);
        lcd_dma_running=true;
        lcd_dma_deadline=time_us_32()+250000u;
        dma_start_channel_mask((1u<<tx)|(1u<<rx));
    }
}
void display_flush(void){
    while(display_busy()){display_service();if(display_busy()){lcd_wait_pump();sleep_us(25);}}
}
static void lcd_enqueue(lcd_job_t j){
    while(lcd_count==LCD_DMA_QUEUE){display_service();if(lcd_count==LCD_DMA_QUEUE){lcd_wait_pump();sleep_us(25);}}
    if(lcd_safe){
        const uint16_t *src=j.tile<0?&j.color:lcd_tiles[(unsigned)j.tile];
        if(pixel_begin(j.x,j.y,j.w,j.h)){pixel_stream(src,(size_t)j.w*j.h,j.tile>=0);pixel_end();}
        if(j.tile>=0)lcd_tile_used[(unsigned)j.tile]=false;
        return;
    }
    lcd_jobs[(lcd_head+lcd_count)%LCD_DMA_QUEUE]=j;++lcd_count;display_service();
}
static int lcd_tile(void){
    for(;;){
        for(unsigned i=0;i<LCD_DMA_TILES;++i)if(!lcd_tile_used[i]){lcd_tile_used[i]=true;return (int)i;}
        display_service();lcd_wait_pump();sleep_us(25);
    }
}
static bool lcd_valid(unsigned x,unsigned y,unsigned w,unsigned h){
    return !sleeping&&w&&h&&x<LCD_WIDTH&&y<LCD_HEIGHT&&w<=LCD_WIDTH-x&&h<=LCD_HEIGHT-y;
}
void display_fill(unsigned x,unsigned y,unsigned w,unsigned h,uint16_t rgb){
    if(!lcd_valid(x,y,w,h))return;
    /* Tiny primitives are faster synchronously when no DMA work is
     * pending. Keep the original safe 8-bit path available. */
    if(lcd_safe||!display_dma_init()||(!display_busy()&&w*h<=16u)){
        display_flush();if(!pixel_begin(x,y,w,h))return;
        pixel_stream(&rgb,(size_t)w*h,false);pixel_end();return;
    }
    lcd_enqueue((lcd_job_t){x,y,w,h,rgb,-1});
}
void display_pixels(unsigned x,unsigned y,unsigned w,unsigned h,const uint16_t *pixels){
    if(!pixels||!lcd_valid(x,y,w,h))return;
    if(lcd_safe||!display_dma_init()||(!display_busy()&&w*h<=16u)){
        display_flush();if(!pixel_begin(x,y,w,h))return;
        pixel_stream(pixels,(size_t)w*h,true);pixel_end();return;
    }
    unsigned rows=LCD_DMA_TILE_PIXELS/w;
    for(unsigned at=0;at<h;at+=rows){
        unsigned count=h-at<rows?h-at:rows;
        int tile=lcd_tile();
        memcpy(lcd_tiles[tile],pixels+(size_t)at*w,(size_t)w*count*sizeof(uint16_t));
        lcd_enqueue((lcd_job_t){x,y+at,w,count,0,(int8_t)tile});
    }
}
/* GP7 controls backlight. */
static void display_apply_bl(unsigned percent){
    unsigned slice=pwm_gpio_to_slice_num(LCD_BL);
    if(percent==0u||percent>=100u){
        output(LCD_BL,percent!=0u);
        if(pwm_active){pwm_set_enabled(slice,false);pwm_active=false;}
        return;
    }
    if(!pwm_active){
        output(LCD_BL,false);
        pwm_config cfg=pwm_get_default_config();
        pwm_config_set_clkdiv(&cfg,(float)clock_get_hz(clk_sys)/2000000.0f);
        pwm_config_set_wrap(&cfg,999u);
        pwm_init(slice,&cfg,false);
        pwm_set_chan_level(slice,pwm_gpio_to_channel(LCD_BL),(uint16_t)(percent*10u));
        gpio_set_function(LCD_BL,GPIO_FUNC_PWM);
        pwm_set_enabled(slice,true);pwm_active=true;
    }else pwm_set_chan_level(slice,pwm_gpio_to_channel(LCD_BL),(uint16_t)(percent*10u));
}
/* The LCD SPI clock is held constant by clk_peri. PWM follows clk_sys;
 * update the divider without changing duty. */
void display_clock_changed(void){
    if(pwm_active)
        pwm_set_clkdiv(pwm_gpio_to_slice_num(LCD_BL),(float)clock_get_hz(clk_sys)/2000000.0f);
}
void display_brightness(unsigned percent){
    wanted=percent>100u?100u:percent;
    display_apply_bl(sleeping?0u:wanted);
}
void display_backlight(bool on){display_brightness(on?100u:0u);}
static void display_spi_enable(void){
    lcd_hz=spi_init(spi0,lcd_safe?8000000u:PR_LCD_SPI_HZ);
    spi_set_format(spi0,8,SPI_CPOL_0,SPI_CPHA_0,SPI_MSB_FIRST);
    gpio_set_function(LCD_SCK,GPIO_FUNC_SPI);gpio_set_function(LCD_MOSI,GPIO_FUNC_SPI);
}
/* Preserve the controller's proven RGB ordering and portrait dimensions;
 * invert MX/MY only. Drain DMA first when switching a live display. */
static void display_apply_rotation(void){
    const uint8_t portrait=rotated?0x00:0xC0;
    command(0x36,&portrait,1);rotation_pending=false;
}
void display_set_rotated(bool flip){
    if(rotated==flip)return;
    rotated=flip;rotation_pending=true;
    if(initialized&&!sleeping){display_flush();display_apply_rotation();}
}
void display_touch_reset(void){
    touch_reset=true;
    /* If the LCD and TP reset nets are tied on a module variant, never
     * drive this pin high against the touch controller's asserted reset. */
    gpio_set_dir(LCD_RST,GPIO_IN);gpio_pull_up(LCD_RST);
}
void display_sleep(bool asleep){
    if(!initialized||asleep==sleeping)return;
    if(asleep){
        display_apply_bl(0u);display_flush();
        command(0x28,0,0);command(0x10,0,0);lcd_wait_delay(120);
        /* Panel supply is unswitched. Enter its internal low-power state,
           then stop SPI and leave all bus pins at defined idle levels. */
        spi_deinit(spi0);lcd_hz=0;
        output(LCD_SCK,false);output(LCD_MOSI,false);
        sleeping=true;
    }else{
        /* Keep backlight dark until panel exits sleep; main redraws first. */
        if(touch_reset)output(LCD_RST,1);
        display_spi_enable();
        command(0x11,0,0);lcd_wait_delay(120);
        if(touch_reset){
            /* The module may share reset circuitry. Restore panel format
             * and orientation before any pixels, without lighting it. */
            const uint8_t rgb565=0x55;
            command(0x3A,&rgb565,1);display_apply_rotation();
            command(0x21,0,0);command(0x13,0,0);touch_reset=false;
        }else if(rotation_pending)display_apply_rotation();
        command(0x29,0,0);lcd_wait_delay(20);sleeping=false;
    }
}
void display_init(void) {
    if (initialized) return;
    // Touch driver owns GP18; it is released before LCD initialization.
    output(LCD_BL,0); output(LCD_CS,1); output(LCD_DC,1); output(LCD_RST,1);
    display_spi_enable();
    sleep_ms(10); gpio_put(LCD_RST,0); sleep_ms(20); gpio_put(LCD_RST,1); sleep_ms(120);
    command(0x01,0,0); sleep_ms(150);
    command(0x11,0,0); sleep_ms(120);
    const uint8_t rgb565=0x55;
    command(0x3A,&rgb565,1);display_apply_rotation();
    command(0x21,0,0); command(0x13,0,0);
    display_fill(0,0,LCD_WIDTH,LCD_HEIGHT,0);display_flush();
    command(0x29,0,0); sleep_ms(20);
    initialized=true;
}
void display_pattern(void) {
    if (!initialized) display_init();
    static const uint16_t colors[]={0xF800,0x07E0,0x001F,0xFFFF,0x0000,0xFFE0};
    for (unsigned i=0;i<6;i++) display_fill(i*40,0,40,240,colors[i]);
    for (unsigned y=0;y<4;y++) for (unsigned x=0;x<12;x++)
        display_fill(x*20,240+y*20,20,20,((x+y)&1)?0xFFFF:0x0000);
    display_fill(0,0,8,8,0xFFFF); display_fill(232,0,8,8,0xF81F);
    display_fill(0,312,8,8,0x07FF); display_fill(232,312,8,8,0x07E0);
}
