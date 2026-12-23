#include "display.h"
#include "pico/stdlib.h"
#include "hardware/spi.h"
#include "hardware/pwm.h"
#include "hardware/clocks.h"

/* Conservative 16 MHz request (15.625 MHz on the standard 125 MHz clock).
 * The ST7789T3 is rated for faster writes, but cable/PCB signal quality
 * must be verified. Set PR_LCD_SAFE_DEFAULT=1 in source for the proven bench fallback. */
#ifndef PR_LCD_SPI_HZ
#define PR_LCD_SPI_HZ 16000000u
#endif
#ifndef PR_LCD_SAFE_DEFAULT
#define PR_LCD_SAFE_DEFAULT 0
#endif

// PicoRem schematic GPIOs, not the stock Pico default SPI pins.
enum { LCD_SCK=2, LCD_MOSI=3, LCD_DC=4, LCD_CS=5, LCD_RST=6, LCD_BL=7 };
static bool initialized, sleeping, pwm_active;
static unsigned wanted=100, lcd_hz;
static bool lcd_safe=PR_LCD_SAFE_DEFAULT;
unsigned display_bus_hz(void){return lcd_hz;}
void display_use_safe_bus(bool safe){lcd_safe=safe;if(initialized&&!sleeping)lcd_hz=spi_set_baudrate(spi0,safe?8000000u:PR_LCD_SPI_HZ);}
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
 * byte order. Keep the original 8-bit path in compatibility mode. No DMA
 * channels are claimed, so IR capture resource ownership is unchanged. */
static void pixel_stream(const uint16_t *src,size_t count,bool increment){
    if(lcd_safe){
        uint8_t block[256];
        while(count){
            size_t n=count>128u?128u:count;
            for(size_t i=0;i<n;++i){uint16_t c=increment?*src++:*src;block[2*i]=(uint8_t)(c>>8);block[2*i+1]=(uint8_t)c;}
            spi_write_blocking(spi0,block,n*2u);count-=n;
        }
    }else if(increment)spi_write16_blocking(spi0,src,count);
    else{
        uint16_t block[128];for(unsigned i=0;i<128;++i)block[i]=*src;
        while(count){size_t n=count>128u?128u:count;spi_write16_blocking(spi0,block,n);count-=n;}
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
void display_fill(unsigned x,unsigned y,unsigned w,unsigned h,uint16_t rgb){
    if(!pixel_begin(x,y,w,h))return;
    pixel_stream(&rgb,(size_t)w*h,false);
    pixel_end();
}
void display_pixels(unsigned x,unsigned y,unsigned w,unsigned h,const uint16_t *pixels){
    if(!pixels||!pixel_begin(x,y,w,h))return;
    pixel_stream(pixels,(size_t)w*h,true);
    pixel_end();
}
/* GP7 controls backlight; GP23 uses GPIO input IRQs, never PWM. */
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
void display_sleep(bool asleep){
    if(!initialized||asleep==sleeping)return;
    if(asleep){
        display_apply_bl(0u);
        command(0x28,0,0);command(0x10,0,0);sleep_ms(120);
        /* Panel supply is unswitched. Enter its internal low-power state,
           then stop SPI and leave all bus pins at defined idle levels. */
        spi_deinit(spi0);lcd_hz=0;
        output(LCD_SCK,false);output(LCD_MOSI,false);
        sleeping=true;
    }else{
        /* Keep backlight dark until panel exits sleep; main redraws first. */
        display_spi_enable();
        command(0x11,0,0);sleep_ms(120);
        command(0x29,0,0);sleep_ms(20);sleeping=false;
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
    const uint8_t rgb565=0x55, portrait=0xC0;
    command(0x3A,&rgb565,1); command(0x36,&portrait,1);
    command(0x21,0,0); command(0x13,0,0);
    display_fill(0,0,LCD_WIDTH,LCD_HEIGHT,0);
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
