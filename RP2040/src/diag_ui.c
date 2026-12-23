#include "osk.h"
#include "pdp4_render.h"
#include "pdp4_demo.h"
#include "diag_ui.h"
#include "profile_controls.h"
#include "display.h"
#include "touch.h"
#include "ui_assets.h"
#include "boot_art.h"
#include "lan_session.h"
#include "bridge_baud.h"
#include "update_image.h"
#include "storage_view.h"
#include "settings_record.h"
#include "pico/stdlib.h"
#include <stdio.h>
#include <string.h>
#include <inttypes.h>

#define RGB(r,g,b) ((uint16_t)((((r)&248u)<<8)|(((g)&252u)<<3)|((b)>>3)))
/* Launcher design, four complete RGB565 palettes. Semantic state colours
 * retain their meaning; Daylight uses darker contrast-safe accents. */
typedef struct {
    uint16_t bg,bar,panel,panel2,edge,fg,muted,accent,green,green_bg,amber,red,grid,accent_bg;
} ui_palette_t;
static const ui_palette_t palettes[PR_THEME_COUNT]={
    {RGB(16,18,22),RGB(25,29,36),RGB(32,38,48),RGB(37,46,60),RGB(52,62,76),RGB(245,246,250),RGB(155,167,184),RGB(168,199,255),RGB(139,229,186),RGB(36,67,55),RGB(248,195,122),RGB(255,135,137),RGB(35,44,57),RGB(40,68,108)},
    {RGB(24,19,33),RGB(42,32,59),RGB(47,36,64),RGB(57,43,78),RGB(88,69,117),RGB(246,240,255),RGB(186,172,207),RGB(200,165,255),RGB(115,231,178),RGB(29,65,56),RGB(255,200,117),RGB(255,145,165),RGB(60,45,80),RGB(62,42,85)},
    {RGB(26,22,17),RGB(47,38,30),RGB(54,43,32),RGB(65,49,35),RGB(105,83,58),RGB(253,245,223),RGB(198,178,151),RGB(255,193,87),RGB(123,229,169),RGB(36,66,49),RGB(255,217,132),RGB(255,136,122),RGB(65,51,36),RGB(79,53,25)},
    {RGB(236,240,244),RGB(220,228,236),RGB(250,251,253),RGB(222,232,240),RGB(155,173,188),RGB(18,29,40),RGB(70,86,102),RGB(0,86,116),RGB(0,106,59),RGB(200,236,216),RGB(142,85,0),RGB(169,26,45),RGB(186,203,218),RGB(198,225,235)}
};
static const ui_palette_t *pal=&palettes[0];
void diag_ui_set_theme(unsigned theme){pal=&palettes[theme<PR_THEME_COUNT?theme:0];}
#define BG (pal->bg)
#define BAR (pal->bar)
#define PANEL (pal->panel)
#define PANEL2 (pal->panel2)
#define EDGE (pal->edge)
#define WHITE (pal->fg)
#define MUTED (pal->muted)
#define CYAN (pal->accent)
#define GREEN (pal->green)
#define GREEN_BG (pal->green_bg)
#define AMBER (pal->amber)
#define RED (pal->red)
#define GRID (pal->grid)
#define ACCENT_BG (pal->accent_bg)
static ui_page_t page=UI_HOME, color_return=UI_DISPLAY, settings_return=UI_HOME;
static unsigned profile_page,profile_selected=PDP_NO_KEY,profile_pages=1;
static bool profile_all;
static unsigned profile_category;
static unsigned library_page,library_pages=1,library_count;
static uint8_t library_slots[4];
static bool library_manage;
static char library_query[PR_OSK_CAP],command_query[PR_OSK_CAP];
static pr_osk_t keyboard;
static unsigned keyboard_purpose;
static ui_page_t keyboard_return;
static uint16_t keyboard_error;
enum {OSK_LIBRARY,OSK_COMMANDS,OSK_RENAME};
const char *diag_ui_osk_text(void){return keyboard.text;}
static uint8_t quick_slots[2]={PDP_NO_KEY,PDP_NO_KEY};
static ui_delete_target_t activity_choice; /* slot and identity captured, verified on choice */
static ui_delete_target_t delete_target;
static uint16_t delete_error;
const ui_delete_target_t *diag_ui_delete_target(void){return &delete_target;}
typedef struct {uint16_t x,y,w,h;uint8_t index;bool accent;} profile_hit_t;
static profile_hit_t profile_hits[13];
static unsigned profile_hit_count;
static bool library_accent[4];
static profile_hit_t touch_outline;
static bool touch_outline_active;
static pdp4_view_t preview;
static unsigned preview_page;
static int preview_pressed=PDP4_HIT_NONE;
static bool preview_ram,preview_runtime;
static uint32_t preview_crc,preview_generation;
static unsigned layout_feedback=255;
static bool preview_activity_active,preview_activity_running,preview_activity_stopping;
static bool preview_load_runtime(const diag_state_t *s,bool reset){
    if(!s->profile||!s->profile->version4||profile_all){preview_runtime=false;return false;}
    if(!preview_runtime||reset||preview_crc!=s->profile->crc||preview_generation!=s->profile->generation||
       preview.base!=s->profile->blob+PDP4_HEADER_BYTES){
        preview=(pdp4_view_t){0};
        preview_runtime=pdp4_parse(s->profile->blob,s->profile->len,&preview);
        if(preview_runtime){preview_crc=s->profile->crc;preview_generation=s->profile->generation;preview_page=preview.initial_page;}
        preview_pressed=PDP4_HIT_NONE;
    }
    return preview_runtime;
}

static void preview_feedback(uint16_t x,uint16_t y,bool on);

static void touch_border(profile_hit_t h,uint16_t c){
    display_fill(h.x+3,h.y,h.w-6,1,c);
    display_fill(h.x+3,h.y+h.h-1,h.w-6,1,c);
    display_fill(h.x,h.y+3,1,h.h-6,c);
    display_fill(h.x+h.w-1,h.y+3,1,h.h-6,c);
}
/* Only repaint an existing border: no full screen redraw on finger down. */
void diag_ui_touch_feedback(uint16_t x,uint16_t y,bool on){
    if(page==UI_LAYOUT_PREVIEW||(page==UI_PROFILE&&preview_runtime)){preview_feedback(x,y,on);return;}
    if(touch_outline_active){touch_border(touch_outline,touch_outline.accent?CYAN:EDGE);touch_outline_active=false;}
    if(!on)return;
    if(page==UI_PROFILE){
        for(unsigned i=0;i<profile_hit_count;++i){profile_hit_t h=profile_hits[i];
            if(x>=h.x&&x<h.x+h.w&&y>=h.y&&y<h.y+h.h){touch_outline=h;touch_outline_active=true;break;}
        }
    }else if(page==UI_DEVICES||page==UI_ACTIVITIES){
        for(unsigned i=0;i<library_count;++i){unsigned top=79+43*i;
            if(x>=10&&x<230&&y>=top&&y<top+39){touch_outline=(profile_hit_t){10,top,220,39,0,library_accent[i]};touch_outline_active=true;break;}
        }
    }
    if(touch_outline_active)touch_border(touch_outline,WHITE);
}
static uint16_t pixels[240u*40u];  // one text/tile buffer, not a framebuffer
static const pr_wall_entry_t *active_wall(const diag_state_t *s);
static uint16_t shown_stable,shown_tested,shown_released;
static battery_state_t shown_battery;
static bool battery_cache_valid;
static rx_probe_view_t shown_rx;
static bool rx_probe_cache_valid;
static ui_page_t power_return=UI_POWER_MENU;
static ui_page_t brightness_return=UI_APPEARANCE, ir_return=UI_DIAGNOSTICS;
static unsigned theme_selected, mapping_page, wall_page, wall_selected;
static unsigned storage_offset;
static pr_storage_view_t storage_cache;
unsigned diag_ui_wall_selected(void){return wall_selected;}
unsigned diag_ui_theme_selected(void){return theme_selected;}
static const char *const names[16]={"1","2","3","Pwr","4","5","6","Vol+","7","8","9","Vol-","Ch+","0","Ch-","--"};

static uint16_t mix(uint16_t bg,uint16_t fg,unsigned a) {
    unsigned r=(((bg>>11)&31u)*(15u-a)+((fg>>11)&31u)*a+7u)/15u;
    unsigned g=(((bg>>5)&63u)*(15u-a)+((fg>>5)&63u)*a+7u)/15u;
    unsigned b=((bg&31u)*(15u-a)+(fg&31u)*a+7u)/15u;
    return (uint16_t)((r<<11)|(g<<5)|b);
}
/* Wallpaper is screen-aligned RGB565 in the existing flash slot. Alpha
 * is the tile's opacity (0..15); wallpaper is never read back from the LCD.
 * Full-width backgrounds stream directly, partial/blended rectangles use
 * the existing <= 40-line-at-full-width scratch, not a new framebuffer. */
enum {CONTROL_TILE_ALPHA=11u,CONTROL_PAD_ALPHA=10u};
static uint16_t control_surface(const pr_wall_entry_t *wall,unsigned x,unsigned y,uint16_t color,unsigned alpha){
    if(!wall||alpha==15u||x>=LCD_WIDTH||y>=LCD_HEIGHT)return color;
    return mix(wall->pixels[y*LCD_WIDTH+x],color,alpha);
}
static void control_rect(unsigned x,unsigned y,unsigned w,unsigned h,uint16_t color,unsigned alpha,const pr_wall_entry_t *wall){
    if(!w||!h||x>=LCD_WIDTH||y>=LCD_HEIGHT||w>LCD_WIDTH-x||h>LCD_HEIGHT-y)return;
    if(!wall||alpha==15u){display_fill(x,y,w,h,color);return;}
    if(!alpha&&x==0&&w==LCD_WIDTH){display_pixels(x,y,w,h,wall->pixels+y*LCD_WIDTH);return;}
    unsigned rows=(unsigned)(sizeof pixels/sizeof pixels[0])/w;
    for(unsigned at=0;at<h;at+=rows){
        unsigned n=h-at<rows?h-at:rows;
        for(unsigned j=0;j<n;++j)for(unsigned i=0;i<w;++i)
            pixels[j*w+i]=control_surface(wall,x+i,y+at+j,color,alpha);
        display_pixels(x,y+at,w,n,pixels);
    }
}
static unsigned alpha_at(const uint8_t *mask,unsigned i) {
    return (i&1u)?(mask[i/2u]&15u):(mask[i/2u]>>4);
}
static unsigned idx(char c) { return c>=32 && c<=126?(unsigned)(c-32):31u; }
static unsigned width(const pr_font_t *f,const char *s) {
    unsigned w=0; while(*s) w+=f->advance[idx(*s++)]; return w;
}
static void fit_text(char *out,size_t n,const char *in,const pr_font_t *f,unsigned limit){
    if(!n)return;
    size_t i=0;unsigned w=0;
    while(in[i]&&i+1<n&&w+f->advance[idx(in[i])]<=limit){out[i]=in[i];w+=f->advance[idx(in[i])];++i;}
    if(in[i]&&n>=4){
        unsigned ell=width(f,"...");
        while(i&&(i+4>n||w+ell>limit)){--i;w-=f->advance[idx(out[i])];}
        if(w+ell<=limit&&i+4<=n){memcpy(out+i,"...",3);i+=3;}
    }
    out[i]=0;
}
static void txt_clip_surface(unsigned x,int y,const pr_font_t *f,const char *s,uint16_t fg,uint16_t bg,int top,int bottom,
        const pr_wall_entry_t *wall,unsigned alpha) {
    if(x>=LCD_WIDTH || y+(int)f->h<=top || y>=bottom || !*s) return;
    unsigned w=width(f,s)+2u;
    if(w>LCD_WIDTH-x) w=LCD_WIDTH-x;
    if(w*f->h>sizeof pixels/sizeof pixels[0]) return;
    if(wall&&alpha<15u){
        for(unsigned j=0;j<f->h;++j)for(unsigned i=0;i<w;++i)
            pixels[j*w+i]=control_surface(wall,x+i,(unsigned)(y+(int)j),bg,alpha);
    }else for(unsigned i=0;i<w*f->h;++i) pixels[i]=bg;
    unsigned offset=0;
    for(;*s && offset<w;++s) {
        unsigned g=idx(*s);
        const uint8_t *mask=f->mask+g*(unsigned)f->w*f->h/2u;
        for(unsigned j=0;j<f->h;++j) for(unsigned i=0;i<f->w && i+offset<w;++i) {
            unsigned a=alpha_at(mask,j*f->w+i);
            if(a) {
                unsigned p=j*w+offset+i;
                pixels[p]=mix(pixels[p],fg,a);
            }
        }
        offset+=f->advance[g];
    }
    unsigned first=y<top?(unsigned)(top-y):0u,end=y+(int)f->h>bottom?(unsigned)(bottom-y):f->h;
    if(end>first)display_pixels(x,(unsigned)(y+(int)first),w,end-first,pixels+first*w);
}
static void txt_clip(unsigned x,int y,const pr_font_t *f,const char *s,uint16_t fg,uint16_t bg,int top,int bottom){
    txt_clip_surface(x,y,f,s,fg,bg,top,bottom,NULL,15u);
}
static void txt_control(unsigned x,unsigned y,const pr_font_t *f,const char *s,uint16_t fg,uint16_t bg,
        const pr_wall_entry_t *wall,unsigned alpha){
    txt_clip_surface(x,(int)y,f,s,fg,bg,0,LCD_HEIGHT,wall,alpha);
}
static void txt(unsigned x,unsigned y,const pr_font_t *f,const char *s,uint16_t fg,uint16_t bg){
    txt_clip(x,(int)y,f,s,fg,bg,0,LCD_HEIGHT);
}
static void centered(unsigned cx,unsigned y,const pr_font_t *f,const char *s,uint16_t fg,uint16_t bg) {
    unsigned w=width(f,s); txt(cx>w/2u?cx-w/2u:0u,y,f,s,fg,bg);
}
static void image(unsigned x,unsigned y,unsigned d,const uint8_t *mask,uint16_t fg,uint16_t bg) {
    if(d*d>sizeof pixels/sizeof pixels[0] || x+d>LCD_WIDTH || y+d>LCD_HEIGHT) return;
    for(unsigned i=0;i<d*d;++i) pixels[i]=mix(bg,fg,alpha_at(mask,i));
    display_pixels(x,y,d,d,pixels);
}
static void icon_small(unsigned x,unsigned y,const uint8_t *mask,uint16_t fg,uint16_t bg){
    for(unsigned j=0;j<18;++j)for(unsigned i=0;i<18;++i)
        pixels[j*18+i]=mix(bg,fg,alpha_at(mask,(j*28/18)*28+i*28/18));
    display_pixels(x,y,18,18,pixels);
}
static void box(unsigned x,unsigned y,unsigned w,unsigned h,uint16_t c) {
    // Stepped 4px corners, drawn with five non-overlapping bands.
    if(w<10 || h<10) { display_fill(x,y,w,h,c); return; }
    display_fill(x+3,y,w-6,1,c);
    display_fill(x+1,y+1,w-2,2,c);
    display_fill(x,y+3,w,h-6,c);
    display_fill(x+1,y+h-3,w-2,2,c);
    display_fill(x+3,y+h-1,w-6,1,c);
}
static void control_box(unsigned x,unsigned y,unsigned w,unsigned h,uint16_t color,unsigned alpha,const pr_wall_entry_t *wall){
    if(!wall||alpha==15u){box(x,y,w,h,color);return;}
    if(w<10||h<10){control_rect(x,y,w,h,color,alpha,wall);return;}
    control_rect(x+3,y,w-6,1,color,alpha,wall);
    control_rect(x+1,y+1,w-2,2,color,alpha,wall);
    control_rect(x,y+3,w,h-6,color,alpha,wall);
    control_rect(x+1,y+h-3,w-2,2,color,alpha,wall);
    control_rect(x+3,y+h-1,w-6,1,color,alpha,wall);
}
static void battery_icon(unsigned level,bool known,bool charging,bool low) {
    // 22 x 12 outline and terminal; no filled segments for unknown cell.
    const uint16_t fg=low?AMBER:(known?CYAN:MUTED);
    display_fill(208,6,20,1,fg);
    display_fill(208,17,20,1,fg);
    display_fill(208,7,1,10,fg);
    display_fill(227,7,1,10,fg);
    display_fill(229,9,2,6,fg);
    if(known) {
        unsigned bars=level?((level*4u+99u)/100u):0;
        for(unsigned i=0;i<bars;++i) display_fill(210+i*4,8,3,8,charging?GREEN:fg);
    }
}
static bool charging(const battery_state_t *b) {
    return battery_estimate_valid(b) && b->pins_valid &&
        battery_usb_present(b)&&(b->pins&(PR_POWER_CHRG|PR_POWER_STDBY))==PR_POWER_CHRG;
}
static void status(const diag_state_t *s) {
    const battery_state_t *b=&s->battery;
    display_fill(0,0,240,24,BAR);
    if(page==UI_LAYOUT_PREVIEW||(page==UI_PROFILE&&preview_runtime)){
        char name[49],fit[49];
        const uint8_t *p=pdp4_page(&preview,preview_page);
        if(preview_runtime&&s->profile_uploading)snprintf(name,sizeof name,"Syncing");
        else if(preview_runtime&&(s->profile_key_notice||s->profile_tx_status==IR_TX_ERROR||s->profile_tx_status==IR_NO_CODE))
            snprintf(name,sizeof name,s->profile_key_notice==1?"Unmapped":s->profile_key_notice?"Please wait":"Send failed");
        else if(preview_runtime&&s->activity_running)snprintf(name,sizeof name,s->activity_stopping?"Ending...":"Starting...");
        else if(p&&preview_runtime)snprintf(name,sizeof name,"%.*s",(int)p[6],(const char*)preview.labels+prm_get16(p+4));
        else if(p)snprintf(name,sizeof name,"%s %.*s",preview_ram?"RAM":"Demo",(int)p[6],(const char*)preview.labels+prm_get16(p+4));
        else snprintf(name,sizeof name,"Preview");
        fit_text(fit,sizeof fit,name,&font_small,86);
        txt(5,4,&font_small,fit,CYAN,BAR);
    }else txt(9,2,&font_label,"PicoRem",CYAN,BAR);
    const char *usb=battery_usb_present(b)?(charging(b)?"USB CHG":"USB"):(!b->pins_valid?"...":"");
    if(*usb) { unsigned w=width(&font_small,usb); txt(125u-w/2u,4,&font_small,usb,charging(b)?GREEN:WHITE,BAR); }
    bool known=battery_estimate_valid(b), low=known&&b->level<=10;
    char estimate[12];
    if(known) snprintf(estimate,sizeof estimate,"~%u%%",(unsigned)b->level);
    else snprintf(estimate,sizeof estimate,"--");
    unsigned w=width(&font_small,estimate);
    txt(204u-w-2u,4,&font_small,estimate,low?AMBER:WHITE,BAR);
    battery_icon(b->level,known,charging(b),low);
}
/* PDP4 canvas: wallpaper is visible between and through control tiles.
 * Decorations and protected chrome remain opaque. No second framebuffer. */
static const uint8_t *const preview_masks[]={NULL,icon_home,icon_devices,icon_settings,icon_diag,
    icon_touch,icon_keypad,icon_info,icon_sparkle,icon_back,icon_film,icon_music,icon_activities};
static const pr_font_t *const preview_fonts[]={&font_small,&font_body,&font_label,&font_title};
static void preview_border(pdp4_rect_t r,uint16_t c){
    display_fill(r.x,r.y,r.w,1,c);display_fill(r.x,r.y+r.h-1,r.w,1,c);
    display_fill(r.x,r.y,1,r.h,c);display_fill(r.x+r.w-1,r.y,1,r.h,c);
}
static void preview_icon(unsigned id,unsigned cx,unsigned y,unsigned maxw,unsigned maxh,uint16_t fg,uint16_t bg,
        const pr_wall_entry_t *wall,unsigned alpha){
    if(!id||!maxw||!maxh)return;
    unsigned sw=28,sh=28;
    if(id>=PDP4_CUSTOM_ICON){
        const uint8_t *a=preview.icons+(id-PDP4_CUSTOM_ICON)*PDP4_ICON_BYTES;
        sw=a[0];sh=a[1];
    }
    unsigned w=sw,h=sh;
    if(w>maxw){h=h*maxw/w;w=maxw;}
    if(h>maxh){w=w*maxh/h;h=maxh;}
    if(!w||!h)return;
    for(unsigned j=0;j<h;++j)for(unsigned i=0;i<w;++i){
        unsigned sx=i*sw/w,sy=j*sh/h;
        uint16_t ground=control_surface(wall,cx-w/2u+i,y+j,bg,alpha);
        pixels[j*w+i]=id<PDP4_CUSTOM_ICON?
            mix(ground,fg,alpha_at(preview_masks[id],sy*sw+sx)):
            pdp4_icon_pixel(&preview,id-PDP4_CUSTOM_ICON,sx,sy,ground);
    }
    display_pixels(cx-w/2u,y,w,h,pixels);
}
static unsigned preview_connection(const diag_state_t *s){
    return (s->wireless.online&&s->wireless.remote.wifi==PRB_CONNECTED?1u:0u)|
           (s->wireless.online&&s->wireless.remote.ble==PRB_CONNECTED?2u:0u);
}
static unsigned preview_battery(const diag_state_t *s){
    return battery_estimate_valid(&s->battery)?s->battery.level:255u;
}
static unsigned preview_last_conn,preview_last_battery;
static void preview_widget(const uint8_t *w,const diag_state_t *s,const pr_wall_entry_t *wall){
    pdp4_rect_t r=pdp4_rect(w);
    unsigned type=w[0],id=prm_get16(w+8);
    uint16_t bg=prm_get16(w+10),fg=prm_get16(w+12),edge=prm_get16(w+14);
    unsigned alpha=type==PDP4_TOUCHPAD?CONTROL_PAD_ALPHA:pdp4_interactive(type)?CONTROL_TILE_ALPHA:15u;
    control_rect(r.x,r.y,r.w,r.h,bg,alpha,wall);
    if(preview_runtime&&(type==PDP4_ACTIVITY_START||type==PDP4_ACTIVITY_STOP)){
        bool active=s->directory&&s->activity_active_slot==s->directory->selected;
        if(s->activity_running||((type==PDP4_ACTIVITY_START)==active))fg=mix(bg,fg,7);
    }
    if(type==PDP4_SEPARATOR){display_fill(r.x,r.y+r.h/2,r.w,1,edge);return;}
    if(pdp4_interactive(type))preview_border(r,edge);
    char label[64],fit[64];
    memcpy(label,preview.labels+prm_get16(w+18),w[17]);label[w[17]]=0;
    if(type==PDP4_BATTERY){
        unsigned level=preview_battery(s);
        snprintf(label+w[17],sizeof label-w[17],"%s%s",w[17]?": ":"",level==255?"--":"");
        if(level!=255)snprintf(label+strlen(label),sizeof label-strlen(label),"%u%%",level);
    }else if(type==PDP4_CONNECTION){
        unsigned c=preview_connection(s);
        snprintf(label+w[17],sizeof label-w[17],"%s%s",w[17]?": ":"",c==3?"WiFi+BT":c==1?"WiFi":c==2?"BT":"Offline");
    }else if(type==PDP4_TOUCHPAD&&!w[17]&&!id)strcpy(label,"Touchpad");
    const pr_font_t *font=preview_fonts[w[16]];
    if(r.w<=6||r.h<=6)return;
    fit_text(fit,sizeof fit,label,font,r.w-6);
    bool text=*fit&&r.h>=font->h+4u;
    unsigned availw=r.w-4,availh=r.h-4;
    if(id&&text&&availh>=font->h+10u){
        unsigned ih=availh-font->h-4u;if(ih>48u)ih=48u;
        preview_icon(id,r.x+r.w/2,r.y+(r.h-font->h-ih-4u)/2,availw,ih,fg,bg,wall,alpha);
        txt_control(r.x+(r.w-width(font,fit))/2,r.y+(r.h-font->h-ih-4u)/2+ih+4u,font,fit,fg,bg,wall,alpha);
    }else if(id&&(!text||type==PDP4_ICON)){
        unsigned ih=availh>48u?48u:availh;
        preview_icon(id,r.x+r.w/2,r.y+(r.h-ih)/2,availw,ih,fg,bg,wall,alpha);
    }else if(text)txt_control(r.x+(r.w-width(font,fit))/2,r.y+(r.h-font->h)/2,font,fit,fg,bg,wall,alpha);
}
static void preview_canvas(const diag_state_t *s){
    const pr_wall_entry_t *wall=active_wall(s);
    control_rect(0,PDP4_HEADER_PX,240,PDP4_ROWS*PDP4_GRID,BG,0u,wall);
    const uint8_t *p=pdp4_page(&preview,preview_page);
    if(!p)return;
    unsigned first=prm_get16(p);
    for(unsigned pass=0;pass<2;++pass)for(unsigned i=0;i<p[2];++i){
        const uint8_t *w=pdp4_widget(&preview,first+i);
        if(pdp4_interactive(w[0])==(pass!=0))preview_widget(w,s,wall);
    }
    if(preview_pressed>=0){
        const uint8_t *w=pdp4_widget(&preview,(unsigned)preview_pressed);
        if(w)preview_border(pdp4_rect(w),WHITE);
    }
    preview_last_conn=preview_connection(s);preview_last_battery=preview_battery(s);
    preview_activity_active=s->directory&&s->activity_active_slot==s->directory->selected;
    preview_activity_running=s->activity_running;preview_activity_stopping=s->activity_stopping;
}
static bool preview_has_widget(unsigned type){
    const uint8_t *p=pdp4_page(&preview,preview_page);
    if(!p)return false;
    unsigned first=prm_get16(p);
    for(unsigned i=0;i<p[2];++i)if(pdp4_widget(&preview,first+i)[0]==type)return true;
    return false;
}
static void preview_refresh_live(const diag_state_t *s){
    unsigned conn=preview_connection(s),battery=preview_battery(s);
    if((conn!=preview_last_conn&&preview_has_widget(PDP4_CONNECTION))||
       (battery!=preview_last_battery&&preview_has_widget(PDP4_BATTERY)))preview_canvas(s);
    else{preview_last_conn=conn;preview_last_battery=battery;}
}
static void preview_draw(const diag_state_t *s){
    preview_canvas(s);
    display_fill(0,288,240,32,BAR);
    display_fill(0,288,240,1,EDGE);
    if(preview_runtime){
        for(unsigned i=1;i<4;++i)display_fill(i*60-1,289,1,31,EDGE);
        centered(30,296,&font_small,"Home",WHITE,BAR);
        centered(90,296,&font_small,"Prev",preview_page?CYAN:MUTED,BAR);
        centered(150,296,&font_small,"Next",preview_page+1u<preview.page_count?CYAN:MUTED,BAR);
        centered(210,296,&font_small,"All",CYAN,BAR);
    }else{
        display_fill(79,289,1,31,EDGE);display_fill(159,289,1,31,EDGE);
        centered(40,296,&font_small,"Exit",WHITE,BAR);
        centered(120,296,&font_small,"< Prev",preview_page?CYAN:MUTED,BAR);
        centered(200,296,&font_small,"Next >",preview_page+1u<preview.page_count?CYAN:MUTED,BAR);
    }
}
int diag_ui_preview_hit(uint16_t x,uint16_t y){
    return (page==UI_LAYOUT_PREVIEW||(page==UI_PROFILE&&preview_runtime))?pdp4_hit(&preview,preview_page,x,y):PDP4_HIT_NONE;
}
static void preview_feedback(uint16_t x,uint16_t y,bool on){
    if(preview_pressed>=0){
        const uint8_t *w=pdp4_widget(&preview,(unsigned)preview_pressed);
        if(w)preview_border(pdp4_rect(w),prm_get16(w+14));
    }
    preview_pressed=on?diag_ui_preview_hit(x,y):PDP4_HIT_NONE;
    if(preview_pressed>=0){
        const uint8_t *w=pdp4_widget(&preview,(unsigned)preview_pressed);
        preview_border(pdp4_rect(w),WHITE);
    }
}
void diag_ui_preview_release(uint16_t x0,uint16_t y0,uint16_t x,uint16_t y,const diag_state_t *s){
    if(page!=UI_LAYOUT_PREVIEW)return;
    int hit=diag_ui_preview_hit(x0,y0);
    if(hit!=diag_ui_preview_hit(x,y))return;
    if(hit==PDP4_HIT_EXIT){diag_ui_open(UI_DIAGNOSTICS,s);return;}
    if(hit==PDP4_HIT_PREV)--preview_page;
    else if(hit==PDP4_HIT_NEXT)++preview_page;
    else return; /* widget/gesture dispatch is deliberately disabled */
    diag_ui_open(UI_LAYOUT_PREVIEW,s);
}
bool diag_ui_layout_active(void){return page==UI_PROFILE&&preview_runtime;}
int diag_ui_layout_hit(uint16_t x,uint16_t y){
    if(!diag_ui_layout_active()||x>=240u||y>=320u)return PDP4_HIT_NONE;
    if(y>=288u){
        if(x<60u)return PDP4_HIT_EXIT;
        if(x<120u)return preview_page?PDP4_HIT_PREV:PDP4_HIT_NONE;
        if(x<180u)return preview_page+1u<preview.page_count?PDP4_HIT_NEXT:PDP4_HIT_NONE;
        return PDP4_HIT_ALL;
    }
    return diag_ui_preview_hit(x,y);
}
bool diag_ui_layout_widget(int hit,uint8_t record[32]){
    const uint8_t *w=diag_ui_layout_active()&&hit>=0?pdp4_widget(&preview,(unsigned)hit):NULL;
    if(!w)return false;
    memcpy(record,w,PDP4_WIDGET_BYTES);return true;
}
ui_action_t diag_ui_layout_release(int hit,uint16_t x,uint16_t y,const diag_state_t *s){
    if(!diag_ui_layout_active()||hit!=diag_ui_layout_hit(x,y)||s->profile_uploading)return UI_ACTION_NONE;
    if(hit==PDP4_HIT_EXIT){diag_ui_open(UI_HOME,s);return UI_ACTION_NONE;}
    if(s->activity_running)return UI_ACTION_NONE;
    if(hit==PDP4_HIT_ALL){profile_all=true;profile_page=0;profile_category=PDP_GROUP_ALL;command_query[0]=0;diag_ui_profile_refresh(s,false);return UI_ACTION_NONE;}
    if(hit==PDP4_HIT_PREV)--preview_page;
    else if(hit==PDP4_HIT_NEXT)++preview_page;
    else if(hit>=0){
        const uint8_t *w=pdp4_widget(&preview,(unsigned)hit);
        if(!w)return UI_ACTION_NONE;
        if(w[0]==PDP4_PAGE_LINK)preview_page=prm_get16(w+6);
        else if(w[0]==PDP4_ACTIVITY_START)return UI_ACTION_LAYOUT_ACTIVITY_START;
        else if(w[0]==PDP4_ACTIVITY_STOP)return UI_ACTION_LAYOUT_ACTIVITY_STOP;
        else return UI_ACTION_NONE;
    }else return UI_ACTION_NONE;
    preview_pressed=PDP4_HIT_NONE;
    status(s);preview_draw(s);return UI_ACTION_NONE;
}
static void heading(const char *title,const char *subtitle) {
    txt(12,29,&font_title,title,WHITE,BG);
    if(subtitle) txt(13,61,&font_small,subtitle,MUTED,BG);
}
static void nested_heading(const char *title,const char *subtitle) {
    image(9,31,28,icon_back,CYAN,BG);
    const pr_font_t *font=width(&font_title,title)<=196u?&font_title:&font_label;
    char t[64];fit_text(t,sizeof t,title,font,196u);
    txt(42,font==&font_title?29u:33u,font,t,WHITE,BG);
    if(subtitle) txt(13,61,&font_small,subtitle,MUTED,BG);
}
/* Retained dirty regions: compare the actual visible strings and flags.
 * Region IDs are local to the current page; a page/theme/wake redraw
 * invalidates every region. No 153600-byte framebuffer is needed. */
typedef struct {
    unsigned id;
    uint16_t style;
    char first[80],second[80];
} pr_dirty_region_t;
static pr_dirty_region_t dirty_regions[20];
static bool dirty_changed(unsigned id,const char *a,const char *b,uint16_t style){
    if(!a)a="";
    if(!b)b="";
    for(unsigned i=0;i<sizeof dirty_regions/sizeof dirty_regions[0];++i){
        pr_dirty_region_t *r=&dirty_regions[i];
        if(r->id==id&&r->style==style&&!strcmp(r->first,a)&&!strcmp(r->second,b))return false;
        if(r->id==id||!r->id){
            r->id=id;r->style=style;
            snprintf(r->first,sizeof r->first,"%s",a);snprintf(r->second,sizeof r->second,"%s",b);
            return true;
        }
    }
    return true;
}
enum { DIRTY_ROW=1,DIRTY_CARD=321,DIRTY_PAIR=641,DIRTY_TEXT=961,DIRTY_FOOTER=1281,DIRTY_PROGRESS };
static void dirty_text(unsigned y,unsigned h,const pr_font_t *f,const char *value,uint16_t color){
    if(!dirty_changed(DIRTY_TEXT+y,value,NULL,color))return;
    display_fill(10,y,220,h,BG);
    char fitted[80];fit_text(fitted,sizeof fitted,value,f,214u);
    txt(13,y,f,fitted,color,BG);
}
static void list_card(unsigned y,unsigned h,const char *title,const char *sub,bool enabled,bool accent) {
    const uint16_t border=accent?CYAN:EDGE;
    box(10,y,220,h,border);
    box(11,y+1,218,h-2,accent?ACCENT_BG:PANEL);
    uint16_t bg=accent?ACCENT_BG:PANEL;
    char t[64];
    fit_text(t,sizeof t,title,&font_body,enabled?186u:204u);
    txt(20,y+(sub?2u:(h-22u)/2u),&font_body,t,enabled?WHITE:MUTED,bg);
    if(sub){fit_text(t,sizeof t,sub,&font_small,204u);txt(20,y+22,&font_small,t,MUTED,bg);}
    if(enabled) txt(212,y+(sub?10u:(h-22u)/2u),&font_body,">",CYAN,bg);
}
static void dirty_card(unsigned y,unsigned h,const char *title,const char *sub,bool enabled,bool accent){
    if(dirty_changed(DIRTY_CARD+y,title,sub,(uint16_t)(enabled|(accent<<1))))list_card(y,h,title,sub,enabled,accent);
}
static void menu_card(unsigned y,const char *label,const char *subtitle,const uint8_t *mask){
    box(10,y,220,40,EDGE);box(11,y+1,218,38,PANEL);
    icon_small(19,y+11,mask,CYAN,PANEL);
    char t[49];fit_text(t,sizeof t,label,&font_body,164);
    txt(43,y+3,&font_body,t,WHITE,PANEL);
    fit_text(t,sizeof t,subtitle,&font_small,164);
    txt(43,y+21,&font_small,t,MUTED,PANEL);
    txt(214,y+9,&font_small,">",CYAN,PANEL);
}
static void footer(const char *right) {
    display_fill(0,282,240,38,BAR);
    display_fill(0,282,240,1,EDGE);
    image(9,287,28,icon_back,CYAN,BAR);
    txt(42,291,&font_label,"Back",WHITE,BAR);
    if(right) {
        display_fill(119,288,1,24,EDGE);
        centered(180,291,&font_label,right,CYAN,BAR);
    }
}
static void osk_start(unsigned purpose,const char *initial,ui_page_t back,const diag_state_t *s){
    keyboard_purpose=purpose;keyboard_return=back;keyboard_error=0;
    pr_osk_begin(&keyboard,initial,PR_OSK_CAP-1u);
    diag_ui_open(UI_OSK,s);
}
static void osk_key(unsigned x,unsigned y,unsigned w,unsigned h,const char *caption,bool accent){
    uint16_t bg=accent?ACCENT_BG:PANEL;
    box(x,y,w,h,EDGE);box(x+1,y+1,w-2,h-2,bg);
    centered(x+w/2,y+(h-font_small.h)/2,&font_small,caption,accent?CYAN:WHITE,bg);
}
static void osk_field_draw(void){
    box(6,65,228,49,PANEL);
    char line[PR_OSK_CAP+2],visible[PR_OSK_CAP+2];
    unsigned pos=keyboard.cursor,begin=0;
    memcpy(line,keyboard.text,pos);line[pos]='|';strcpy(line+pos+1,keyboard.text+pos);
    char prefix[PR_OSK_CAP+2];memcpy(prefix,line,pos+1);prefix[pos+1]=0;
    while(width(&font_body,prefix+begin)>206u&&begin<pos)++begin;
    fit_text(visible,sizeof visible,line+begin,&font_body,212);
    txt(12,72,&font_body,visible,WHITE,PANEL);
    char count[36];snprintf(count,sizeof count,"%u/%u%s",(unsigned)strlen(keyboard.text),(unsigned)keyboard.limit,keyboard_error==PRM_BUSY?"  Busy":keyboard_error==PRM_BAD_ARGUMENT?"  Check name":keyboard_error==PRM_BAD_STATE?"  Profile changed":keyboard_error?"  Save failed":"");
    txt(12,95,&font_small,count,keyboard_error?AMBER:MUTED,PANEL);
}
static void osk_keys_draw(void){
    for(unsigned r=0;r<3;++r){
        const unsigned starts[]={5,16,40},counts[]={10,9,7};
        for(unsigned c=0;c<counts[r];++c){
            char label[2]={pr_osk_char(&keyboard,r,c),0};
            osk_key(starts[r]+23*c,120+40*r,21,36,label,false);
        }
    }
    osk_key(5,200,33,36,keyboard.mode==PR_OSK_SYMBOLS?"ABC":keyboard.shift?"UP":"Shift",keyboard.shift);
    osk_key(202,200,33,36,"Del",false);
    osk_key(5,240,42,36,keyboard.mode==PR_OSK_SYMBOLS?"ABC":"123",false);
    osk_key(49,240,30,36,"<",false);
    osk_key(81,240,78,36,"Space",false);
    osk_key(161,240,30,36,">",false);
    osk_key(193,240,42,36,"Clear",false);
}
static void osk_draw(void){
    nested_heading(keyboard_purpose==OSK_RENAME?"Rename":keyboard_purpose==OSK_COMMANDS?"Search commands":"Search library",NULL);
    osk_field_draw();osk_keys_draw();
    footer(keyboard_purpose==OSK_RENAME?"Save":"Search");
}
static void row_status(unsigned y,const char *label,const char *value,uint16_t color) {
    if((page==UI_WIRELESS||page==UI_SYSTEM||page==UI_WIFI_INFO||page==UI_POWER||page==UI_USB||page==UI_BATTERY_CAL)&&!dirty_changed(DIRTY_ROW+y,label,value,color))return;
    display_fill(12,y,216,24,PANEL);
    char l[48],v[48];
    fit_text(v,sizeof v,value,&font_small,126);
    unsigned w=width(&font_small,v);
    fit_text(l,sizeof l,label,&font_small,192u-w);
    txt(20,y+3,&font_small,l,MUTED,PANEL);
    txt(220u-w,y+3,&font_small,v,color,PANEL);
}
static void matrix_summary(const diag_state_t *s) {
    char str[36];
    display_fill(12,79,216,21,BG);
    unsigned n=key_passed(&s->keys);
    snprintf(str,sizeof str,"%u/15 press + release passed",n);
    txt(13,81,&font_small,str,n==15 && !((s->keys.stable|s->keys.tested)&0x8000u)?GREEN:CYAN,BG);
    if((s->keys.stable|s->keys.tested)&0x8000u) {
        display_fill(12,258,216,17,BG);
        txt(13,258,&font_small,"Spare cell triggered - inspect",RED,BG);
    } else {
        display_fill(12,258,216,17,BG);
        txt(13,258,&font_small,"Accent: held   Green: passed",MUTED,BG);
    }
}
static void key_cell(unsigned i,const key_matrix_t *k) {
    unsigned x=12+(i%4u)*55u,y=103+(i/4u)*38u;
    uint16_t b=(uint16_t)(1u<<i);
    bool held=(k->stable&b)!=0;
    bool pass=(k->tested&k->released&b)!=0;
    uint16_t bg=i==15?((held||(k->tested&b))?RED:BAR):(held?CYAN:(pass?GREEN_BG:PANEL));
    uint16_t fg=((held||(i==15&&(k->tested&b)))?BG:(pass?GREEN:(i==15?MUTED:WHITE)));
    display_fill(x,y,51,34,BG);
    box(x,y,51,34,bg);
    centered(x+25,y+7,&font_label,names[i],fg,bg);
}
static void touch_grid(void) {
    display_fill(12,121,216,153,PANEL);
    for(unsigned x=12;x<=227;x+=27) display_fill(x,121,1,153,GRID);
    for(unsigned y=121;y<=273;y+=19) display_fill(12,y,216,1,GRID);
    display_fill(227,121,1,153,GRID);
    display_fill(12,273,216,1,GRID);
}
void diag_ui_clear_touch(void) { if(page==UI_TOUCH) touch_grid(); }
void diag_ui_mark(uint16_t x,uint16_t y) {
    if(page!=UI_TOUCH || x<15 || x>224 || y<124 || y>270) return;
    display_fill(x-2,y-2,5,5,CYAN);
    display_fill(x,y,1,1,WHITE);
}
static void touch_data(const diag_state_t *s) {
    char a[42],b[42],c[42];
    display_fill(12,59,216,58,BG);
    if(s->have_sample) {
        snprintf(a,sizeof a,"Raw %u,%u   Points %u",(unsigned)s->sample.x,(unsigned)s->sample.y,(unsigned)s->sample.count);
        if(s->mapped) snprintf(b,sizeof b,"Mapped %u,%u   %s",(unsigned)s->x,(unsigned)s->y,s->down?"DOWN":"UP");
        else snprintf(b,sizeof b,"Outside bounds");
    } else {
        snprintf(a,sizeof a,"Tap or drag in the grid");
        snprintf(b,sizeof b,"No sample yet");
    }
    snprintf(c,sizeof c,"IRQ %" PRIu32 "   Errors %" PRIu32,s->irq_count,s->errors);
    txt(13,61,&font_small,a,WHITE,BG);
    txt(13,79,&font_small,b,s->down?CYAN:MUTED,BG);
    txt(13,97,&font_small,c,s->touch_ready?MUTED:RED,BG);
}
static void system_network(const diag_state_t *s){
    const prb_link_t *l=&s->wireless;
    char url[64],remaining[64];
    uint16_t top=MUTED,bottom=MUTED;
    if(l->online&&l->remote.wifi==PRB_CONNECTED&&l->detail.lan_seconds){
        const uint8_t *ip=l->detail.ip;
        snprintf(url,sizeof url,"http://%u.%u.%u.%u",ip[0],ip[1],ip[2],ip[3]);top=CYAN;
        if(s->lan_key)snprintf(remaining,sizeof remaining,"Studio code: %08lX",(unsigned long)s->lan_key);else snprintf(remaining,sizeof remaining,"Wi-Fi connected");
    }else if(l->online&&l->remote.wifi==PRB_CONNECTED&&(l->detail.ip[0]||l->detail.ip[1]||l->detail.ip[2]||l->detail.ip[3])){
        const uint8_t *ip=l->detail.ip;snprintf(url,sizeof url,"IP: %u.%u.%u.%u",ip[0],ip[1],ip[2],ip[3]);top=CYAN;
        snprintf(remaining,sizeof remaining,"LAN page off");
    }else{
        snprintf(url,sizeof url,"Network page: offline");
        snprintf(remaining,sizeof remaining,"%s",s->wifi_saved?"Connect in Wi-Fi settings":"Join Wi-Fi using Studio");bottom=WHITE;
    }
    if(page==UI_WIFI_INFO){
        if(s->lan_stage==PR_LAN_FAILED){snprintf(remaining,sizeof remaining,"Network error %08lX",(unsigned long)s->lan_error);bottom=RED;}
        else if(s->wifi_save_status==2){snprintf(remaining,sizeof remaining,"Network save failed");bottom=RED;}
    }
    dirty_text(209,19,&font_small,url,top);
    dirty_text(228,21,&font_small,remaining,bottom);
}
static bool wifi_forget_confirm;
static bool wifi_lan_active(const diag_state_t *s){return s->wireless.online&&s->wireless.remote.wifi==PRB_CONNECTED&&s->wireless.detail.lan_seconds;}
static bool wifi_joining(const diag_state_t *s){return s->lan_stage==PR_LAN_JOIN||s->lan_stage==PR_LAN_LISTEN||s->lan_stage==PR_LAN_STOP||s->lan_stage==PR_LAN_RECOVER;}
static bool update_ready_power(const diag_state_t *s){return (s->wifi_saved||wifi_lan_active(s))&&s->flash_ok&&s->policy_persistent&&s->update_power&&!s->wireless.studio_owner&&!s->update_block;}
/* Routine DETAIL replies include changing lease seconds. They do not
 * warrant repainting 45k pixels when the visible Wi-Fi state is unchanged. */
typedef struct {
    uint32_t error,key;
    uint8_t ip[4],stage,save_status;
    bool online,connected,active,joining,saved,owner,update_ready,forget;
    char name[33];
} wifi_view_t;
static wifi_view_t wifi_view_cache;
static void wifi_view_make(wifi_view_t *v,const diag_state_t *s){
    memset(v,0,sizeof *v);
    v->error=s->lan_error;v->key=s->lan_key;v->stage=s->lan_stage;v->save_status=s->wifi_save_status;
    memcpy(v->ip,s->wireless.detail.ip,4);memcpy(v->name,s->wifi_name,sizeof v->name);
    v->online=s->wireless.online;v->connected=s->wireless.remote.wifi==PRB_CONNECTED;
    v->active=wifi_lan_active(s);v->joining=wifi_joining(s);v->saved=s->wifi_saved;
    v->owner=s->wireless.studio_owner;v->update_ready=update_ready_power(s);v->forget=wifi_forget_confirm;
}
static bool wifi_view_changed(const diag_state_t *s){
    wifi_view_t v;wifi_view_make(&v,s);return memcmp(&v,&wifi_view_cache,sizeof v)!=0;
}
static void wifi_info_draw(const diag_state_t *s){
    wifi_view_make(&wifi_view_cache,s);
    bool active=wifi_lan_active(s),joining=wifi_joining(s);
    dirty_card(79,45,active||joining?"Disconnect":"Connect",
        s->wifi_saved?s->wifi_name:"Set up Wi-Fi in Studio",s->wifi_saved&&!s->wireless.studio_owner,false);
    const char *status=s->wireless.studio_owner?"Studio connected":s->lan_stage==PR_LAN_FAILED?"Connection failed":s->lan_stage==PR_LAN_STOP?"Disconnecting":s->lan_stage==PR_LAN_RECOVER?"Reconnecting":joining?"Connecting":active?"Connected":s->wifi_saved?"Saved / radio off":"Not configured";
    row_status(129,"Wi-Fi",status,active?GREEN:s->lan_stage==PR_LAN_FAILED?RED:MUTED);
    dirty_card(153,45,"Firmware update",update_ready_power(s)?"Connect and prepare":"Check requirements",true,false);
    system_network(s);
    dirty_card(250,29,wifi_forget_confirm?"Tap again to forget":"Forget saved network",NULL,s->wifi_saved&&!s->wireless.studio_owner,wifi_forget_confirm);
}
static const char *update_error_label(const char *err){
    if(!err)return "";
    if(!strcmp(err,"usb_power_lost"))return "USB power was lost";
    if(!strcmp(err,"wifi_unavailable"))return "Wi-Fi connection failed";
    if(!strcmp(err,"expired"))return "Update session timed out";
    if(!strcmp(err,"staging_unavailable"))return "Staging area unavailable";
    if(!strcmp(err,"staging_write"))return "Flash staging write failed";
    if(!strcmp(err,"image_crc"))return "Image checksum mismatch";
    if(!strcmp(err,"boot2_crc"))return "Invalid boot checksum";
    if(!strcmp(err,"firmware_identity"))return "Wrong firmware / layout";
    if(!strcmp(err,"install_drain_timeout"))return "Network did not become idle";
    return err;
}
static void update_info_draw(const diag_state_t *s){
    char code[44]="",progress[48]="";
    bool active=s->update_connecting||(s->update_state>=PR_UPDATE_ARMED&&s->update_state<=PR_UPDATE_READY);
    const char *status=s->update_installing?"Preparing installation":s->update_connecting?"Connecting to Wi-Fi":s->update_state==PR_UPDATE_ARMED?"Waiting for package":s->update_state==PR_UPDATE_RECEIVING?"Receiving firmware":s->update_state==PR_UPDATE_READY?"Verified - ready":s->update_state==PR_UPDATE_FAILED?"Update failed":"Wireless update";
    dirty_text(82,28,&font_body,status,s->update_state==PR_UPDATE_FAILED?RED:WHITE);
    if(s->update_token)snprintf(code,sizeof code,"Update code: %08lX",(unsigned long)s->update_token);
    const char *detail=s->update_installing?"Do not disconnect power":s->update_state==PR_UPDATE_FAILED?update_error_label(s->update_error):!active?(s->update_block?s->update_block:"Ready to prepare"):code;
    dirty_text(111,28,&font_small,detail,s->update_state==PR_UPDATE_FAILED?RED:CYAN);
    unsigned pct=0;
    if(s->update_total){
        pct=(unsigned)(s->update_received*100u/s->update_total);if(pct>100u)pct=100u;
        snprintf(progress,sizeof progress,"%u%%  |  %lu / %lu KiB",pct,(unsigned long)(s->update_received/1024u),(unsigned long)(s->update_total/1024u));
    }else if(!active&&s->update_block&&s->update_state==PR_UPDATE_FAILED)snprintf(progress,sizeof progress,"%s",s->update_block);
    dirty_text(141,19,&font_small,progress,WHITE);
    if(dirty_changed(DIRTY_PROGRESS,s->update_total?"visible":"hidden",NULL,(uint16_t)pct)){
        display_fill(13,161,214,10,s->update_total?PANEL:BG);
        if(pct)display_fill(13,161,214*pct/100u,10,CYAN);
    }
    dirty_text(181,19,&font_small,s->update_power?"Keep USB power connected":"Connect USB power",s->update_power?MUTED:RED);
    const prb_link_t *l=&s->wireless;
    char url[64]="Network page: offline";
    if(l->online&&l->remote.wifi==PRB_CONNECTED&&l->detail.lan_seconds)
        snprintf(url,sizeof url,"http://%u.%u.%u.%u/update",l->detail.ip[0],l->detail.ip[1],l->detail.ip[2],l->detail.ip[3]);
    dirty_text(209,19,&font_small,url,CYAN);
    dirty_text(228,21,&font_small,s->update_installing?"Waiting for network to drain":s->update_state==PR_UPDATE_READY?"Confirm install on PicoRem":s->update_state==PR_UPDATE_RECEIVING?"Keep this screen open":s->update_state==PR_UPDATE_ARMED?"Open address on your PC":"Use a PicoRem .pru package",MUTED);
    bool ready=s->update_state==PR_UPDATE_READY&&s->update_power;
    dirty_card(250,29,s->update_installing?"Preparing - please wait":ready?"Install and restart":active?"Cancel update":"Prepare wireless update",NULL,!s->update_installing&&(active||update_ready_power(s)),ready);
}
static void system_data(const diag_state_t *s) {
    char str[36];
    box(12,81,216,126,PANEL);
    snprintf(str,sizeof str,"%02X %02X %02X",(unsigned)s->jedec[0],(unsigned)s->jedec[1],(unsigned)s->jedec[2]);
    row_status(81,"JEDEC",str,s->flash_ok?GREEN:AMBER);
    snprintf(str,sizeof str,"%" PRIu32 " MiB",s->flash_bytes/(1024u*1024u));
    row_status(106,"Flash",str,s->flash_ok?GREEN:AMBER);
    row_status(131,"Touch CST3530",s->touch_ready?"Online":"Offline",s->touch_ready?GREEN:RED);
    row_status(156,"LCD","240 x 320",WHITE);
    row_status(181,"Keypad","4 x 4 / 15 keys",WHITE);
}
static const char *usb_power_text(const battery_state_t *b){
    switch(battery_usb_state(b)){
        case PR_USB_HOST:return "Host active";
        case PR_USB_CHARGER:return "Charger";
        case PR_USB_BATTERY:return "Absent";
        case PR_USB_UNVERIFIED:return "Unverified";
        default:return "Checking";
    }
}
static void notice_at(const diag_state_t *s,unsigned y);
static void action_pair(unsigned y,const char *left,const char *right);
static unsigned cal_meter_mv=3800u;
unsigned diag_ui_battery_meter_mv(void){return cal_meter_mv;}
static unsigned cal_clamp(int value){
    if(value<(int)PR_CAL_MIN_METER_MV)return PR_CAL_MIN_METER_MV;
    if(value>(int)PR_CAL_MAX_METER_MV)return PR_CAL_MAX_METER_MV;
    return (unsigned)value;
}
static void battery_cal_data(const battery_state_t *b){
    char value[32];uint16_t gain=0;
    if(b->adc_ok)snprintf(value,sizeof value,"%u.%03u V",b->mv/1000u,b->mv%1000u);
    else snprintf(value,sizeof value,"ADC error");
    row_status(79,"Live voltage",value,b->adc_ok?WHITE:RED);
    if(b->adc_ok)snprintf(value,sizeof value,"%u / 4095",(unsigned)b->raw);
    else snprintf(value,sizeof value,"--");
    row_status(103,"ADC3 (GP29)",value,WHITE);
    snprintf(value,sizeof value,"%u.%03u V",cal_meter_mv/1000u,cal_meter_mv%1000u);
    row_status(128,"Meter voltage",value,CYAN);
    bool ready=battery_calibration_ready(b);
    bool valid=ready&&battery_meter_gain(b->raw,cal_meter_mv,&gain);
    display_fill(12,245,216,35,BG);
    const char *hint=!b->confirmed?"Confirm cell fitted first":battery_usb_state(b)!=PR_USB_BATTERY?"Unplug USB / charger first":!b->adc_ok?"ADC unavailable":!valid?"Correction outside +/-10%":"Match meter, then apply";
    txt(12,248,&font_small,hint,valid?MUTED:AMBER,BG);
    if(b->gain_permille)snprintf(value,sizeof value,"Applied gain: %u / 1000",(unsigned)b->gain_permille);
    else snprintf(value,sizeof value,"Factory scale (unverified)");
    txt(12,263,&font_small,value,MUTED,BG);
    footer(valid?"Apply":NULL);
}

static void power_page_data(const battery_state_t *b) {
    char value[32];
    if(b->adc_ok) snprintf(value,sizeof value,"%u.%03u V",(unsigned)b->mv/1000u,(unsigned)b->mv%1000u);
    else snprintf(value,sizeof value,"ADC error");
    row_status(81,"Cell voltage",value,b->adc_ok?WHITE:RED);
    if(b->adc_ok) snprintf(value,sizeof value,"%u / 4095",(unsigned)b->raw);
    else snprintf(value,sizeof value,"--");
    row_status(105,"ADC3 (GP29)",value,WHITE);
    row_status(129,"USB power",usb_power_text(b),battery_usb_state(b)==PR_USB_UNVERIFIED?AMBER:WHITE);
    snprintf(value,sizeof value,"%u / %u",(unsigned)!(b->raw_pins&PR_POWER_CHRG),(unsigned)!(b->raw_pins&PR_POWER_STDBY));
    row_status(153,"CHRG# / STDBY#",value,WHITE);
    const char *state=battery_charge_text(b);
    row_status(177,"Charge state",state,charging(b)?GREEN:MUTED);
    row_status(204,"Battery fitted (tap)",b->confirmed?"Yes":"Unconfirmed",b->confirmed?GREEN:AMBER);
    dirty_card(230,31,b->gain_permille?"Voltage calibrated":"Calibrate voltage",NULL,true,b->gain_permille!=0);
}
static void usb_page_data(const battery_state_t *b) {
    row_status(79,"GP25 VBUS_N",b->raw_pins&PR_POWER_USB?"LOW":"HIGH",WHITE);
    row_status(104,"USB frames",b->usb_sof_active?"Active":"Idle",b->usb_sof_active?GREEN:MUTED);
    row_status(129,"Power source",usb_power_text(b),battery_usb_state(b)==PR_USB_UNVERIFIED?AMBER:WHITE);
    char value[16];
    snprintf(value,sizeof value,"%u / %u",(unsigned)!(b->raw_pins&PR_POWER_CHRG),(unsigned)!(b->raw_pins&PR_POWER_STDBY));
    row_status(154,"CHRG# / STDBY#",value,WHITE);
}
static bool battery_equal(const battery_state_t *a,const battery_state_t *b) {
    return a->gain_permille==b->gain_permille && a->raw==b->raw && a->mv==b->mv && a->pins==b->pins && a->raw_pins==b->raw_pins &&
        a->level==b->level && a->pins_valid==b->pins_valid && a->adc_ok==b->adc_ok && a->confirmed==b->confirmed&&a->usb_sof_active==b->usb_sof_active;
}
void diag_ui_power(const diag_state_t *s) {
    const battery_state_t *b=&s->battery;
    if(page==UI_COLOR||page==UI_WALL_PREVIEW) return;
    if(page==UI_LAYOUT_PREVIEW||(page==UI_PROFILE&&preview_runtime))preview_refresh_live(s);
    if(battery_cache_valid && battery_equal(b,&shown_battery)) return;
    bool known=battery_estimate_valid(b), old_known=battery_estimate_valid(&shown_battery);
    if(!battery_cache_valid || known!=old_known || b->pins_valid!=shown_battery.pins_valid ||
       battery_usb_state(b)!=battery_usb_state(&shown_battery) || charging(b)!=charging(&shown_battery) ||
       (known && b->level!=shown_battery.level)) status(s);
    if(page==UI_POWER){power_page_data(b);notice_at(s,263);}
    if(page==UI_USB) usb_page_data(b);
    if(page==UI_BATTERY_CAL)battery_cal_data(b);
    shown_battery=*b; battery_cache_valid=true;
}
/* One IR receiver page. These are detected edge events, not sampled
 * voltage or a reconstructed carrier waveform. Both flags are displayed
 * without inventing their ordering. Graph retains the busiest burst. */
#define RX_GRAPH_H 38u
static uint16_t rx_graph_pixels[PR_RX_GRAPH*RX_GRAPH_H];
static void rx_graph(const rx_probe_view_t *d){
    const uint8_t *bins=d->detail_view?d->detail:d->graph;
    display_fill(12,80,216,15,BG);
    txt(12,80,&font_small,d->detail_view?"Peak burst / first 1 ms":"Peak burst / first 200 ms",MUTED,BG);
    for(unsigned y=0;y<RX_GRAPH_H;++y)
        for(unsigned x=0;x<PR_RX_GRAPH;++x){
            uint8_t flags=bins[x];
            bool top=y>=3u&&y<=13u&&(flags&PR_RX_RISE);
            bool bottom=y>=23u&&y<=33u&&(flags&PR_RX_FALL);
            rx_graph_pixels[y*PR_RX_GRAPH+x]=top?GREEN:bottom?CYAN:(y==18u||x%36u==0)?EDGE:PANEL;
        }
    display_pixels(12,95,PR_RX_GRAPH,RX_GRAPH_H,rx_graph_pixels);
}
static void rx_width_text(char *b,size_t size,uint32_t lo,uint32_t hi){
    if(!lo)snprintf(b,size,"--");
    else snprintf(b,size,"%lu / %lu",(unsigned long)lo,(unsigned long)hi);
}
static void rx_mode_button(bool loop,bool active){
    const char *label=loop?"Monitor":"Loopback";
    if(!dirty_changed(DIRTY_CARD+27,label,NULL,active))return;
    box(162,28,68,27,active?EDGE:CYAN);box(163,29,66,25,PANEL);
    centered(196,35,&font_small,label,active?MUTED:WHITE,PANEL);
}
static void loop_value(unsigned center,unsigned y,const char *value,uint16_t fg){
    char fit[32];fit_text(fit,sizeof fit,value,&font_small,66);
    centered(center,y,&font_small,fit,fg,PANEL);
}
static void loop_result_text(char *b,size_t n,const pr_loop_result_t *r,unsigned metric){
    if(!r->bursts){snprintf(b,n,"--");return;}
    switch(metric){
        case 0:snprintf(b,n,"%lu%s",(unsigned long)r->mark.count,r->bursts<PR_LOOP_BURSTS?"*":"");break;
        case 1:snprintf(b,n,"%lu/%lu",(unsigned long)r->mark.count,(unsigned long)r->ambient);break;
        case 2:snprintf(b,n,"%lu/%lu",(unsigned long)r->mark.rise,(unsigned long)r->mark.fall);break;
        case 3:snprintf(b,n,"%lu",(unsigned long)r->mark.merged);break;
        case 4:rx_width_text(b,n,r->mark.low_min,r->mark.low_max);break;
        case 5:rx_width_text(b,n,r->mark.high_min,r->mark.high_max);break;
        case 6:snprintf(b,n,"%c %s",r->idle_high?'H':'L',r->input_ok?"OK":"CHK");break;
        default:snprintf(b,n,"%u/%u",r->bursts,PR_LOOP_BURSTS);break;
    }
}
static void loop_row(unsigned y,const char *label,const pr_loop_result_t *open,const pr_loop_result_t *cover,unsigned metric){
    char av[32],bv[32],both[80];
    loop_result_text(av,sizeof av,open,metric);loop_result_text(bv,sizeof bv,cover,metric);
    snprintf(both,sizeof both,"%s|%s",av,bv);
    uint16_t flags=(uint16_t)((open->bursts?1u:0u)|(cover->bursts?2u:0u)|
        (open->mark.count?4u:0u)|(cover->mark.count?8u:0u));
    if(!dirty_changed(DIRTY_ROW+y,label,both,flags))return;
    display_fill(12,y,216,21,PANEL);
    char fit[24];fit_text(fit,sizeof fit,label,&font_small,77);txt(18,y+4,&font_small,fit,MUTED,PANEL);
    loop_value(123,y+4,av,open->bursts?(metric==0&&open->mark.count?GREEN:WHITE):MUTED);
    loop_value(195,y+4,bv,cover->bursts?(metric==0&&cover->mark.count?AMBER:WHITE):MUTED);
}
static void loop_refresh(const diag_state_t *s){
    const pr_loopback_t *l=&s->loop;
    bool running=pr_loop_running(l),detail=l->detail<PR_LOOP_FREQ_COUNT;
    char b[48];
    rx_mode_button(true,s->rx_probe.active);
    if(detail)snprintf(b,sizeof b,"%lu kHz / IRQ timing",(unsigned long)(pr_loop_hz(l->detail)/1000u));
    else if(running)snprintf(b,sizeof b,"%s: %lu kHz / %u of 3",l->pass?"Cover":"Open",(unsigned long)(pr_loop_hz(l->index)/1000u),(unsigned)l->result[l->pass][l->index].bursts+1u);
    else if(l->status==PR_LOOP_DONE)snprintf(b,sizeof b,"%s scan complete",l->pass?"Cover":"Open");
    else if(l->status==PR_LOOP_STOPPED)snprintf(b,sizeof b,"Scan stopped - partial results");
    else if(l->status==PR_LOOP_ERROR)snprintf(b,sizeof b,"TX or RX config error");
    else snprintf(b,sizeof b,"Reflect TX toward receiver");
    if(dirty_changed(DIRTY_TEXT+60,b,NULL,l->status)){
        display_fill(12,59,216,17,BG);
        txt(12,61,&font_small,b,l->status==PR_LOOP_ERROR?AMBER:CYAN,BG);
    }
    if(dirty_changed(DIRTY_TEXT+78,detail?"Detail":"Frequency",NULL,0)){
        display_fill(12,78,216,14,BG);
        txt(18,78,&font_small,detail?"Metric":"Carrier",MUTED,BG);
        centered(123,78,&font_small,"Open",MUTED,BG);centered(195,78,&font_small,"Cover",MUTED,BG);
    }
    if(detail){
        static const char *labels[]={"Mark/quiet","Rise/fall","Merged","Low us","High us","GP23 idle","Bursts"};
        for(unsigned i=0;i<7u;++i)loop_row(92+i*22u,labels[i],&l->result[0][l->detail],&l->result[1][l->detail],i+1u);
    }else{
        for(unsigned i=0;i<PR_LOOP_FREQ_COUNT;++i){
            snprintf(b,sizeof b,"%lu kHz",(unsigned long)(pr_loop_hz(i)/1000u));
            loop_row(92+i*22u,b,&l->result[0][i],&l->result[1][i],0);
        }
        if(dirty_changed(DIRTY_TEXT+228,running?"Scanning":"Tap frequency",NULL,0)){
            display_fill(12,225,216,17,BG);
            txt(12,228,&font_small,running?"Short carrier bursts only":"IRQ records | * partial",MUTED,BG);
        }
    }
    if(dirty_changed(DIRTY_CARD+251,detail?"Overview":running?"Stop":"Start passes",NULL,l->status)){
        display_fill(10,249,220,29,BG);
        if(detail||running){
            box(10,251,220,27,CYAN);box(11,252,218,25,PANEL);
            centered(120,257,&font_small,detail?"Overview":"Stop / freeze",WHITE,PANEL);
        }else{
            box(10,251,107,27,CYAN);box(11,252,105,25,PANEL);
            box(123,251,107,27,CYAN);box(124,252,105,25,PANEL);
            centered(63,257,&font_small,"Run open",WHITE,PANEL);
            centered(176,257,&font_small,"Run covered",WHITE,PANEL);
        }
        footer(NULL);
    }
}
void diag_ui_rx_probe(const diag_state_t *s){
    if(page!=UI_IR)return;
    if(s->loop_view){loop_refresh(s);return;}
    rx_mode_button(false,s->rx_probe.active);
    const rx_probe_view_t *d=&s->rx_probe,*old=&shown_rx;
    bool full=!rx_probe_cache_valid,mode=d->detail_view!=old->detail_view;
    char b[48];
    if(full||d->phase!=old->phase||d->remaining_s!=old->remaining_s||d->active!=old->active){
        uint16_t fg=CYAN;
        switch(d->phase){
            case PR_RX_SETTLING:snprintf(b,sizeof b,"Powering receiver...");break;
            case PR_RX_WAIT:snprintf(b,sizeof b,"Monitor: %us - no edges",(unsigned)d->remaining_s);break;
            case PR_RX_RECORD:snprintf(b,sizeof b,"Monitor: %us - activity",(unsigned)d->remaining_s);fg=GREEN;break;
            case PR_RX_DONE:snprintf(b,sizeof b,"Frozen - activity latched");fg=GREEN;break;
            case PR_RX_NO_EDGE:snprintf(b,sizeof b,"No edges in 60 s");fg=AMBER;break;
            case PR_RX_STOPPED:snprintf(b,sizeof b,d->count?"Frozen - activity latched":"Stopped - no edges");fg=d->count?GREEN:MUTED;break;
            default:snprintf(b,sizeof b,"Ready - tap Start");break;
        }
        display_fill(10,59,220,20,BG);txt(12,61,&font_small,b,fg,BG);
    }
    if(full||mode||memcmp(d->graph,old->graph,sizeof d->graph)||memcmp(d->detail,old->detail,sizeof d->detail))rx_graph(d);
    if(d->detail_view){
        if(full||mode||d->low_min!=old->low_min||d->low_max!=old->low_max){
            rx_width_text(b,sizeof b,d->low_min,d->low_max);row_status(136,"Low us min/max",b,WHITE);
        }
        if(full||mode||d->high_min!=old->high_min||d->high_max!=old->high_max){
            rx_width_text(b,sizeof b,d->high_min,d->high_max);row_status(160,"High us min/max",b,WHITE);
        }
        if(full||mode||d->peak_count!=old->peak_count||d->stored!=old->stored){
            snprintf(b,sizeof b,"%lu / %lu",(unsigned long)d->peak_count,(unsigned long)d->stored);
            row_status(184,"Peak / stored",b,d->stored<d->peak_count?AMBER:WHITE);
        }
    }else{
        if(full||mode||d->rise!=old->rise||d->fall!=old->fall){
            snprintf(b,sizeof b,"%lu / %lu",(unsigned long)d->rise,(unsigned long)d->fall);
            row_status(136,"Rise / fall",b,d->count?GREEN:MUTED);
        }
        if(full||mode||d->bursts!=old->bursts||d->peak_count!=old->peak_count){
            snprintf(b,sizeof b,"%lu / %lu",(unsigned long)d->bursts,(unsigned long)d->peak_count);
            row_status(160,"Bursts / peak",b,d->count?GREEN:MUTED);
        }
        if(full||mode||d->startup_edges!=old->startup_edges||d->initial_high!=old->initial_high||d->armed_high!=old->armed_high||d->armed_known!=old->armed_known||d->phase!=old->phase){
            if(d->phase==PR_RX_IDLE)snprintf(b,sizeof b,"--");
            else snprintf(b,sizeof b,"%c / %c (%lu)",d->initial_high?'H':'L',d->armed_known?(d->armed_high?'H':'L'):'?',(unsigned long)d->startup_edges);
            row_status(184,"Off / arm (edges)",b,WHITE);
        }
    }
    if(full||d->high!=old->high||d->en!=old->en||d->input_ok!=old->input_ok||d->active!=old->active||d->phase!=old->phase){
        if(d->phase==PR_RX_IDLE)snprintf(b,sizeof b,"--");
        else snprintf(b,sizeof b,"%s / %c %s",d->en?"ON":"OFF",d->high?'H':'L',d->input_ok?"OK":"CHECK");
        row_status(208,d->active?"RX EN / GP23":"RX off / last GP23",b,d->input_ok?WHITE:AMBER);
    }
    if(full||mode||d->coalesced!=old->coalesced||d->startup_edges!=old->startup_edges){
        display_fill(12,234,216,15,BG);
        snprintf(b,sizeof b,"Merged %lu | Start %lu",(unsigned long)d->coalesced,(unsigned long)d->startup_edges);
        txt(12,234,&font_small,b,d->coalesced?AMBER:MUTED,BG);
    }
    if(full||d->phase!=old->phase||d->active!=old->active||mode||(!d->count)!=(!old->count)){
        box(10,251,130,27,CYAN);box(11,252,128,25,PANEL);
        centered(75,257,&font_small,d->active?"Stop / freeze":d->phase!=PR_RX_IDLE?"Restart":"Start monitor",WHITE,PANEL);
        bool detail=d->count!=0;
        box(145,251,85,27,detail?CYAN:EDGE);box(146,252,83,25,PANEL);
        centered(187,257,&font_small,d->detail_view?"Overview":"Detail",detail?WHITE:MUTED,PANEL);
        footer(NULL);
    }
    shown_rx=*d;rx_probe_cache_valid=true;
}
/* Preserve normal Studio replay on the USB page; it does not capture RX. */
void diag_ui_studio_replay(const diag_state_t *s){
    if(page!=UI_USB)return;
    const char *label=s->studio_tx_status==IR_REPLAY_SENT?"Last command sent":s->studio_tx_status==IR_TX_COOLDOWN?"Wait briefly":s->studio_tx_status==IR_TX_ERROR?"Command rejected":"No Studio command yet";
    list_card(246,30,"Replay Studio command",NULL,s->studio_code_valid,false);
    display_fill(12,230,216,15,BG);
    txt(12,230,&font_small,label,MUTED,BG);
}
/* Real device controls. The default view excludes commands already assigned
 * to physical keys. All commands remain available in an explicit test view. */
static bool profile_valid(const diag_state_t *s){return s->profile&&s->profile->count&&s->profile->blob;}
static void profile_fit(char *out,size_t n,const char *in,const pr_font_t *f,unsigned limit){fit_text(out,n,in,f,limit);}
unsigned diag_ui_profile_selected(void){return profile_selected;}
static void profile_tile(unsigned x,unsigned y,unsigned w,unsigned h,unsigned index,const char *caption,bool active,bool accent,
        const pr_wall_entry_t *wall){
    if(index==PDP_NO_KEY)return;
    const uint16_t bg=accent?ACCENT_BG:PANEL;
    box(x,y,w,h,accent?CYAN:EDGE);
    control_box(x+1,y+1,w-2,h-2,bg,CONTROL_TILE_ALPHA,wall);
    char label[48];
    const pr_font_t *font=&font_body;
    if(width(font,caption)>w-10)font=&font_small;
    profile_fit(label,sizeof label,caption,font,w-10);
    txt_control(x+w/2-width(font,label)/2,y+(h-font->h)/2,font,label,active?WHITE:MUTED,bg,wall,CONTROL_TILE_ALPHA);
    if(active&&profile_hit_count<sizeof profile_hits/sizeof profile_hits[0]){
        profile_hits[profile_hit_count++]=(profile_hit_t){(uint16_t)x,(uint16_t)y,(uint16_t)w,(uint16_t)h,(uint8_t)index,accent};
    }
}
static void profile_footer(void){
    display_fill(0,282,240,38,BG);
    char n[24];snprintf(n,sizeof n,"%u / %u",profile_page+1,profile_pages);
    box(10,285,48,31,PANEL);centered(34,291,&font_label,"<",profile_page?WHITE:MUTED,PANEL);
    centered(94,293,&font_small,n,MUTED,BG);
    box(133,285,48,31,PANEL);centered(157,291,&font_label,">",profile_page+1<profile_pages?WHITE:MUTED,PANEL);
    image(202,286,28,icon_home,CYAN,BG);
}
bool diag_ui_swipe(int dx,int dy,const diag_state_t *s){
    if(s->profile_uploading||s->activity_running)return false;
    if(page==UI_DEVICES||page==UI_ACTIVITIES){
        unsigned ax=(unsigned)(dx<0?-dx:dx),ay=(unsigned)(dy<0?-dy:dy);
        if((ax<42u||ax<ay+20u)&&(ay<42u||ay<ax+20u))return false;
        int delta=ax>ay?dx:dy;
        if(delta<0&&library_page+1<library_pages){++library_page;diag_ui_open(page,s);}
        else if(delta>0&&library_page){--library_page;diag_ui_open(page,s);}
        return true;
    }
    if(page==UI_PROFILE&&preview_runtime){
        unsigned ax=(unsigned)(dx<0?-dx:dx),ay=(unsigned)(dy<0?-dy:dy);
        if(ax<42u||ax<ay+20u)return false;
        if(dx<0&&preview_page+1u<preview.page_count)++preview_page;
        else if(dx>0&&preview_page)--preview_page;
        preview_pressed=PDP4_HIT_NONE;status(s);preview_draw(s);return true;
    }
    if(page!=UI_PROFILE)return false;
    unsigned ax=(unsigned)(dx<0?-dx:dx),ay=(unsigned)(dy<0?-dy:dy);
    if(ax<42u||ax<ay+20u)return false;
    if(dx<0&&profile_page+1<profile_pages){++profile_page;diag_ui_profile_refresh(s,false);}
    else if(dx>0&&profile_page){--profile_page;diag_ui_profile_refresh(s,false);}
    return true; /* even at the boundary, a swipe is not a tap */
}
/* Command feedback only changes the bottom strip. Redrawing the whole
 * control page on every IR transmission stalls matrix polling over SPI. */
static void active_line(const diag_state_t *s,char *line,size_t n){
    if(!profile_valid(s)){snprintf(line,n,"No active profile");return;}
    snprintf(line,n,s->profile_uploading?"Syncing: %s":"Active: %s",s->profile->name);
}
static void active_strip(const diag_state_t *s,unsigned y){
    char line[80],fit[48];active_line(s,line,sizeof line);fit_text(fit,sizeof fit,line,&font_small,216);
    display_fill(12,y,216,16,BG);txt(12,y,&font_small,fit,profile_valid(s)?CYAN:MUTED,BG);
}
static void launcher_tile(unsigned x,unsigned y,unsigned w,unsigned h,const char *label,const uint8_t *mask,uint16_t bg){
    box(x,y,w,h,bg);image(x+10,y+3,40,mask,WHITE,bg);
    char fit[40];fit_text(fit,sizeof fit,label,&font_body,w-18);
    txt(x+9,y+h-25,&font_body,fit,WHITE,bg);
}
static const pdp_entry_t *choice_entry(const diag_state_t *s){
    const pdp_directory_t *d=s->directory;
    if(!d||activity_choice.slot>=d->capacity)return NULL;
    const pdp_entry_t *e=&d->entries[activity_choice.slot];
    return e->used&&e->view.kind&&e->generation==activity_choice.generation&&
        !memcmp(e->view.id,activity_choice.id,16)?e:NULL;
}
static void launcher_open_choice(unsigned slot,const diag_state_t *s){
    const pdp_entry_t *e=&s->directory->entries[slot];
    activity_choice.slot=(uint8_t)slot;activity_choice.kind=e->view.kind;activity_choice.generation=e->generation;
    memcpy(activity_choice.id,e->view.id,16);memcpy(activity_choice.name,e->view.name,32);
    diag_ui_open(UI_ACTIVITY_CHOICE,s);
}
static void home_active(const diag_state_t *s){
    box(10,69,220,60,ACCENT_BG);
    image(20,84,28,icon_devices,CYAN,ACCENT_BG);
    char fit[48];fit_text(fit,sizeof fit,profile_valid(s)?s->profile->name:"Set up PicoRem",&font_label,151);
    txt(59,76,&font_label,fit,WHITE,ACCENT_BG);
    txt(59,101,&font_small,s->profile_uploading?"Syncing...":profile_valid(s)?"Resume controls":"Choose a device",CYAN,ACCENT_BG);
    txt(212,88,&font_small,">",CYAN,ACCENT_BG);
}
static bool name_has(const char *name,const char *word){
    for(;*name;++name){const char *a=name,*b=word;
        while(*a&&*b){char ch=*a;if(ch>='A'&&ch<='Z')ch=(char)(ch+'a'-'A');if(ch!=*b)break;++a;++b;}
        if(!*b)return true;
    }return false;
}
static const uint8_t *launcher_art(const pdp_view_t *v){
    if(v->kind)return name_has(v->name,"music")?tile_music:tile_film;
    if(name_has(v->name,"soundbar")||name_has(v->name,"sound bar")||name_has(v->name,"audio"))return tile_soundbar;
    if(name_has(v->name,"apple tv")||name_has(v->name,"roku")||name_has(v->name,"stream"))return tile_streamer;
    return tile_devices;
}
static void launcher_draw(const diag_state_t *s){
    /* Keep the existing wallpaper slot format. Draw the artwork before the
       opaque, contrast-safe controls instead of allocating a framebuffer. */
    const pr_wall_entry_t *w=active_wall(s);
    if(w)display_pixels(0,24,240,296,w->pixels+24u*240u);
    box(9,30,222,34,BAR);txt(16,32,&font_title,"Home",WHITE,BAR);image(197,32,28,icon_settings,CYAN,BAR);
    home_active(s);
    quick_slots[0]=quick_slots[1]=PDP_NO_KEY;
    unsigned found=0;
    if(s->directory)for(unsigned kind=1;found<2;--kind){
        for(unsigned i=0;i<s->directory->capacity&&found<2;++i){
            const pdp_entry_t *e=&s->directory->entries[i];
            if(e->used&&e->view.kind==kind&&(!profile_valid(s)||i!=s->directory->selected))
                quick_slots[found++]=(uint8_t)i;
        }
        if(!kind)break;
    }
    for(unsigned i=0;i<2;++i){
        unsigned slot=quick_slots[i];const pdp_entry_t *e=slot!=PDP_NO_KEY?&s->directory->entries[slot]:NULL;
        uint16_t col=s->prefs.theme==PR_THEME_GRAPHITE?(i?RGB(93,59,48):RGB(63,54,91)):PANEL2;
        launcher_tile(10+113*i,139,107,73,e?e->view.name:i?"Setup":"Add device",
            e?launcher_art(&e->view):i?tile_info:tile_devices,col);
    }
    launcher_tile(10,219,107,73,"Activities",tile_activities,s->prefs.theme==PR_THEME_GRAPHITE?RGB(34,65,72):PANEL);
    launcher_tile(123,219,107,73,"Devices",tile_devices,s->prefs.theme==PR_THEME_GRAPHITE?RGB(42,58,83):PANEL);
    if(s->directory&&s->activity_active_slot<s->directory->capacity&&s->directory->entries[s->activity_active_slot].used&&s->directory->entries[s->activity_active_slot].view.kind){
        box(10,296,220,22,PANEL);centered(120,298,&font_small,"End active activity",CYAN,PANEL);
    }
}
/* Everyday controls are deliberately quiet. No raw slots, counters or
 * successful-send redraws. Exact dispatch and diagnostics remain over USB. */
static unsigned feedback_kind=255;
void diag_ui_profile_feedback(const diag_state_t *s){
    if(page!=UI_PROFILE||!profile_valid(s))return;
    const pdp_view_t *p=s->profile;
    if(p->version4&&preview_runtime){
        unsigned kind=s->profile_uploading?1:s->profile_key_notice?2u+s->profile_key_notice:
            (s->profile_tx_status==IR_TX_ERROR||s->profile_tx_status==IR_NO_CODE)?6:s->activity_running?(s->activity_stopping?8:7):0;
        if(kind!=layout_feedback){layout_feedback=kind;status(s);}
        bool active=s->directory&&s->activity_active_slot==s->directory->selected;
        if(active!=preview_activity_active||s->activity_running!=preview_activity_running||s->activity_stopping!=preview_activity_stopping)preview_canvas(s);
        return;
    }
    unsigned kind=s->profile_uploading?1:s->profile_key_notice==1?2:s->profile_key_notice==2||s->profile_key_notice==3?3:
        s->profile_tx_status==IR_NO_CODE||s->profile_tx_status==IR_TX_ERROR?4:s->profile_radio_busy?5:0;
    if(p->kind){
        // Keep the actual activity start/stop action, not key diagnostics.
        char caption[40];bool active=s->directory&&s->activity_active_slot==s->directory->selected;
        unsigned mode=s->activity_running?5u+256u*s->activity_step+(s->activity_stopping?65536u:0u):6u+kind*256u+(active?131072u:0u)+(s->activity_failed?262144u:0u);
        if(feedback_kind==mode)return;
        feedback_kind=mode;display_fill(10,250,220,31,BG);
        if(s->activity_running)snprintf(caption,sizeof caption,s->activity_stopping?"Ending / tap to cancel":"Starting / tap to cancel");
        else if(active)snprintf(caption,sizeof caption,kind==4?"Send failed / End activity":kind==5?"Sending... / End activity":"End activity");
        else if(kind==4||s->activity_failed)snprintf(caption,sizeof caption,"Failed - retry start");
        else snprintf(caption,sizeof caption,"Start activity");
        box(10,251,220,27,EDGE);box(11,252,218,25,PANEL);
        centered(120,257,&font_small,caption,s->profile_uploading?MUTED:CYAN,PANEL);return;
    }
    if(feedback_kind==kind)return;
    feedback_kind=kind;
    /* Clearing a transient error restores the original wallpaper pixels. */
    control_rect(10,250,220,31,BG,kind?15u:0u,active_wall(s));
    const char *msg=kind==1?"Syncing...":kind==2?"Button not assigned":kind==3?"Please wait":kind==4?"Could not send":kind==5?"Connecting / sending...":"";
    if(*msg)txt(12,256,&font_small,msg,kind>=2?AMBER:MUTED,BG);
}
void diag_ui_profile_refresh(const diag_state_t *s,bool reset_page){
    if(reset_page){profile_page=0;profile_all=false;profile_category=PDP_GROUP_ALL;command_query[0]=0;}
    if(page!=UI_PROFILE)return;
    touch_outline_active=false;profile_hit_count=0;profile_selected=PDP_NO_KEY;feedback_kind=255;
    if(s->profile&&s->profile->version4&&preview_load_runtime(s,reset_page)){
        preview_pressed=PDP4_HIT_NONE;layout_feedback=255;status(s);preview_draw(s);diag_ui_profile_feedback(s);return;
    }
    preview_runtime=false;
    if(s->profile&&s->profile->version4)status(s);
    const pr_wall_entry_t *wall=active_wall(s);
    if(wall&&profile_valid(s)){
        display_fill(0,24,240,55,BG); /* contrast-safe title and back action */
        control_rect(0,79,240,203,BG,0u,wall);
    }else display_fill(0,24,240,258,BG);
    if(!profile_valid(s)){
        profile_pages=1;
        heading("Device control","Transfer a profile from Studio");
        profile_footer();return;
    }
    const pdp_view_t *p=s->profile;
    pdp_control_plan_t plan;pdp_control_plan(p,profile_all,&plan);
    if(profile_all){
        plan.count=pdp_filter(p,profile_category,plan.items,plan.count);
        if(command_query[0]){
            unsigned count=0;
            for(unsigned j=0;j<plan.count;++j)if(pr_osk_match(pdp_label(p,plan.items[j]),command_query))plan.items[count++]=plan.items[j];
            plan.count=count;
        }
    }
    profile_pages=plan.has_nav?1u+(plan.count>4u?(plan.count-4u+7u)/8u:0u):(plan.count+7u)/8u;
    if(!profile_pages)profile_pages=1;
    if(profile_page>=profile_pages)profile_page=0;
    bool nav=plan.has_nav&&profile_page==0;
    unsigned per=nav?4u:8u;
    unsigned first=plan.has_nav&&profile_page?4u+(profile_page-1u)*8u:profile_page*per;
    char title[32];profile_fit(title,sizeof title,p->name,&font_label,137);
    image(9,31,28,icon_back,CYAN,BG);txt(40,33,&font_label,title,WHITE,BG);
    box(184,29,46,31,ACCENT_BG);centered(207,35,&font_small,profile_all?"Touch":"All",CYAN,ACCENT_BG);
    if(profile_all&&command_query[0]){
        char query[55],shown[55];snprintf(query,sizeof query,"Filter: %s",command_query);
        fit_text(shown,sizeof shown,query,&font_small,218);txt(12,63,&font_small,shown,MUTED,BG);
    }else txt(12,63,&font_small,profile_all?"Browse commands":nav?"Navigation":"Touch controls",MUTED,BG);
    bool active=!s->profile_uploading&&!s->activity_running;
    if(profile_all){
        static const char *const filters[]={"All","Media","Inputs","Other"};
        for(unsigned i=0;i<PDP_GROUP_COUNT;++i){
            uint16_t bg=i==profile_category?ACCENT_BG:PANEL;
            box(10+i*44,79,42,26,bg);
            centered(31+i*44,84,&font_small,filters[i],i==profile_category?CYAN:MUTED,bg);
        }
        box(186,79,44,26,ACCENT_BG);centered(208,84,&font_small,"Find",CYAN,ACCENT_BG);
    }
    if(nav){
        static const struct {unsigned x,y;const char *text;} pad[PDP_NAV_COUNT]={
            {93,82,"^"},{52,119,"<"},{93,119,"OK"},{134,119,">"},{93,156,"v"}};
        control_box(51,81,138,110,PANEL,CONTROL_TILE_ALPHA,wall);
        for(unsigned i=0;i<PDP_NAV_COUNT;++i)
            profile_tile(pad[i].x,pad[i].y,40,34,plan.nav[i],pad[i].text,active,i==PDP_NAV_OK,wall);
    }
    for(unsigned i=0;i<per&&first+i<plan.count;++i){
        unsigned index=plan.items[first+i],x=10+(i%2)*112,y=(profile_all?109u:nav?192u:80u)+(i/2)*(profile_all?35u:nav?28u:41u);
        profile_tile(x,y,108,nav?26u:profile_all?32u:36u,index,p->custom&&!profile_all?pdp_layout_label(p,plan.layout_pos[first+i]):pdp_label(p,index),active,false,wall);
    }
    if(!plan.has_nav&&!plan.count){
        if(profile_all)txt(12,134,&font_body,"No commands in this group",MUTED,BG);
        else {txt(12,92,&font_body,"Use the physical keypad",WHITE,BG);txt(12,118,&font_small,"Tap All to see every code.",MUTED,BG);}
    }
    diag_ui_profile_feedback(s);
    profile_footer();
}
static void library_draw(const diag_state_t *s,bool activity){
    const pdp_directory_t *d=s->directory;unsigned count=0;
    if(d)for(unsigned i=0;i<d->capacity;++i)if(d->entries[i].used&&d->entries[i].view.kind==(unsigned)activity&&pr_osk_match(d->entries[i].view.name,library_query))++count;
    library_pages=(count+3u)/4u;if(!library_pages)library_pages=1;
    if(library_page>=library_pages)library_page=library_pages-1;
    if(activity)nested_heading("Activities",NULL);else {nested_heading("Devices",NULL);box(196,31,34,29,ACCENT_BG);centered(213,34,&font_label,"+",CYAN,ACCENT_BG);}
    if(library_query[0]){
        char q[48],shown[48];snprintf(q,sizeof q,"Find: %s",library_query);fit_text(shown,sizeof shown,q,&font_small,166);txt(12,61,&font_small,shown,MUTED,BG);
    }else if(library_manage)txt(12,61,&font_small,"Select to manage",AMBER,BG);
    else{char line[80],fit[48];active_line(s,line,sizeof line);fit_text(fit,sizeof fit,line,&font_small,166);txt(12,61,&font_small,fit,profile_valid(s)?CYAN:MUTED,BG);}
    char pages[16];snprintf(pages,sizeof pages,"%u/%u",library_page+1,library_pages);centered(205,61,&font_small,pages,MUTED,BG);
    library_count=0;unsigned skipped=0;
    if(d)for(unsigned i=0;i<d->capacity&&library_count<4;++i){
        const pdp_entry_t *e=&d->entries[i];
        if(!e->used||e->view.kind!=(unsigned)activity||!pr_osk_match(e->view.name,library_query))continue;
        if(skipped++<library_page*4u)continue;
        char name[32],details[40];profile_fit(name,sizeof name,e->view.name,&font_body,184);
        snprintf(details,sizeof details,"%u codes%s",(unsigned)e->view.count,library_manage?" | manage":i==d->selected?" | ACTIVE":"");
        list_card(79+library_count*43,39,name,details,!s->profile_uploading,i==d->selected);
        library_accent[library_count]=i==d->selected;library_slots[library_count++]=(uint8_t)i;
    }
    if(!count)list_card(83,44,activity?"No activities":"Add your first device","Transfer from Studio",!activity,false);
    box(10,252,51,28,PANEL);centered(35,258,&font_small,"Prev",library_page?WHITE:MUTED,PANEL);
    box(65,252,51,28,PANEL);centered(90,258,&font_small,"Next",library_page+1<library_pages?WHITE:MUTED,PANEL);
    box(120,252,52,28,PANEL);centered(146,258,&font_small,"Find",CYAN,PANEL);
    box(176,252,54,28,PANEL);centered(203,258,&font_small,library_manage?"Done":"Manage",CYAN,PANEL);
    footer(NULL);
}
static const char *settings_notice(const diag_state_t *s){
    if(s->policy_notice==3)return "Save failed - retry";
    if(s->policy_notice==4)return "Busy - stop activity first";
    if(s->policy_dirty||s->prefs_dirty)return "Saving changes...";
    if(!s->policy_persistent)return "Temporary (RAM only)";
    return s->policy_notice==1?"Saved in flash":"Saved / default settings";
}
static void notice_at(const diag_state_t *s,unsigned y){
    display_fill(12,y,216,18,BG);
    uint16_t fg=s->policy_notice>=3?RED:(s->policy_dirty||s->prefs_dirty)?AMBER:MUTED;
    char text[48];fit_text(text,sizeof text,settings_notice(s),&font_small,214);
    txt(12,y,&font_small,text,fg,BG);
}
static void action_pair(unsigned y,const char *left,const char *right){
    box(10,y,106,24,PANEL);centered(63,y+4,&font_small,left,CYAN,PANEL);
    box(124,y,106,24,PANEL);centered(177,y+4,&font_small,right,CYAN,PANEL);
}

static const char *bridge_radio(unsigned mode){
    switch(mode){
        case PRB_OFF:return "Off";
        case PRB_STARTING:return "Starting";
        case PRB_SCANNING:return "Scanning";
        case PRB_DONE:return "Done/off";
        case PRB_CONNECTING:return "Connecting";
        case PRB_CONNECTED:return "Connected";
        case PRB_ADVERTISING:return "Advertising";
        case PRB_ON:return "On";
        default:return "Error";
    }
}
static uint8_t bt_page,bt_selected,bt_digits,bt_last_auth;
static bool bt_saved,bt_forget_confirm;
static uint8_t bt_bond_page,bt_bond_selected=255;
static uint32_t bt_value;
uint8_t diag_ui_bt_selected(void){return bt_selected;}
uint32_t diag_ui_bt_value(void){return bt_value;}
typedef struct {
    bool owner,enabled,online,menu,bond_busy,bond_valid,saved,confirm;
    uint8_t ble,auth,security,peer_loaded,bond_count,bond_error,rejected,bt_page,bond_page,bond_selected,digits;
    uint32_t code,error,value;
    prb_peer_t peers[PRB_PEER_LIMIT];
    prb_bond_t bonds[PRB_PEER_LIMIT];
} bt_view_t;
static bt_view_t bt_view_cache;
static bool bt_view_valid;
static void bt_view_make(bt_view_t *v,const diag_state_t *s){
    const prb_link_t *l=&s->wireless;
    memset(v,0,sizeof *v);
    v->owner=l->studio_owner;v->enabled=l->enabled;v->online=l->online;v->menu=(l->remote.caps&PRB_CAP_MENUS)!=0;
    v->ble=l->remote.ble;v->auth=l->detail.auth;v->security=l->detail.security;v->code=l->detail.code;
    v->saved=bt_saved;v->confirm=bt_forget_confirm;v->bt_page=bt_page;v->bond_page=bt_bond_page;v->bond_selected=bt_bond_selected;
    v->digits=bt_digits;v->value=bt_value;
    v->peer_loaded=l->peer_loaded;v->bond_busy=l->bond_busy;v->bond_valid=l->bond_valid;v->bond_count=l->bond_count;v->bond_error=l->bond_error;
    if(l->peer_loaded<=PRB_PEER_LIMIT)memcpy(v->peers,l->peers,l->peer_loaded*sizeof l->peers[0]);
    if(l->bond_count<=PRB_PEER_LIMIT)memcpy(v->bonds,l->bonds,l->bond_count*sizeof l->bonds[0]);
    if(l->online&&l->reply_len>=14&&l->reply_data[0]!=PRB_OK&&(l->reply_op==PRB_BLE_SCAN||l->reply_op==PRB_BLE_PAIR||l->reply_op==PRB_BLE_PAIR_ADV||l->reply_op==PRB_BLE_AUTH||(l->reply_op==PRB_EXT&&l->reply_len>=15&&l->reply_data[14]==PRX_BLE_RECONNECT))){
        v->rejected=l->reply_data[0];v->error=prb_u32(l->reply_data+10);
    }else if(l->remote.ble==PRB_ERROR)v->error=l->remote.error;
}
static bool bt_view_changed(const diag_state_t *s){
    bt_view_t v;bt_view_make(&v,s);return !bt_view_valid||memcmp(&v,&bt_view_cache,sizeof v)!=0;
}
static void bluetooth_body(const diag_state_t *s){
    const prb_link_t *l=&s->wireless;
    char b[48];
    display_fill(0,76,240,205,BG);
    unsigned a=l->detail.auth;
    if(l->studio_owner){txt(12,86,&font_label,"Studio connected",WHITE,BG);txt(12,115,&font_small,"Release USB in Studio to pair.",MUTED,BG);footer(NULL);return;}
    if(a!=bt_last_auth){bt_digits=0;bt_value=0;bt_last_auth=(uint8_t)a;}
    if(a==1||a==2){
        txt(12,82,&font_label,a==1?"Compare pairing code":"Enter code on peer",WHITE,BG);
        snprintf(b,sizeof b,"%06lu",(unsigned long)l->detail.code);
        txt(12,120,&font_label,b,CYAN,BG);
        txt(12,155,&font_small,a==1?"Only accept matching codes.":"Waiting for peer confirmation.",MUTED,BG);
        action_pair(245,"Cancel",a==1?"Confirm":"Waiting");
    }else if(a==3){
        snprintf(b,sizeof b,"Passkey: %06lu (%u/6)",(unsigned long)bt_value,bt_digits);
        txt(12,80,&font_small,b,WHITE,BG);
        for(unsigned i=0;i<12;i++){
            unsigned x=10+(i%3)*74,y=104+(i/3)*35;
            char k[4];snprintf(k,sizeof k,"%u",i<9?i+1:0);
            const char *name=i==9?"Del":i==11?"OK":k;
            box(x,y,70,31,PANEL);txt(x+14,y+8,&font_small,name,WHITE,PANEL);
        }
        txt(12,252,&font_small,"Back cancels pairing",MUTED,BG);
    }else if(bt_saved){
        action_pair(79,"Devices","Refresh");
        if(l->bond_busy){
            txt(12,111,&font_small,"Reading saved devices...",WHITE,BG);
            action_pair(245,"Cancel","");footer(NULL);return;
        }
        if(bt_forget_confirm){
            txt(12,113,&font_label,"Forget this device?",WHITE,BG);
            txt(12,141,&font_small,"Pair again to reconnect.",MUTED,BG);
            action_pair(245,"Cancel","Forget");footer(NULL);return;
        }
        const char *msg=l->bond_error==1?"Bridge v1 required":l->bond_error==2?"Stop BLE first":l->bond_error==3?"Link unavailable":l->bond_error==4?"Command rejected":!l->bond_valid?"Refresh saved devices":!l->bond_count?"No saved devices":"Select a saved device";
        txt(12,108,&font_small,msg,l->bond_error?RED:WHITE,BG);
        unsigned pages=(l->bond_count+2u)/3u;
        if(bt_bond_page>=pages)bt_bond_page=0;
        if(pages>1){box(153,125,77,21,PANEL);centered(191,128,&font_small,"Next",CYAN,PANEL);}
        if(l->bond_valid)for(unsigned i=0;i<3;i++){
            unsigned idx=bt_bond_page*3u+i;if(idx>=l->bond_count)break;
            const prb_bond_t *p=&l->bonds[idx];
            uint16_t bg=idx==bt_bond_selected?CYAN:PANEL;
            snprintf(b,sizeof b,"%02X:%02X:%02X:%02X:%02X:%02X",p->addr[5],p->addr[4],p->addr[3],p->addr[2],p->addr[1],p->addr[0]);
            display_fill(10,146+i*32,220,30,bg);
            txt(14,148+i*32,&font_small,b,idx==bt_bond_selected?BG:WHITE,bg);
            txt(14,162+i*32,&font_small,p->type&1u?"Random identity":"Public identity",idx==bt_bond_selected?BG:MUTED,bg);
        }
        if(l->bond_valid&&bt_bond_selected<l->bond_count)action_pair(245,"Reconnect","Forget...");
    }else{
        bool busy=l->remote.ble==PRB_STARTING||l->remote.ble==PRB_SCANNING||l->remote.ble==PRB_ADVERTISING||l->remote.ble==PRB_CONNECTING||l->remote.ble==PRB_CONNECTED;
        action_pair(79,"Scan devices","Advertise");
        const char *status=!l->enabled?"Ready":!l->online?"Waking ESP32...":!(l->remote.caps&PRB_CAP_MENUS)?"Update bridge":bridge_radio(l->remote.ble);
        txt(12,108,&font_small,status,WHITE,BG);
        if(!busy){box(153,104,77,21,PANEL);centered(191,107,&font_small,"Saved",CYAN,PANEL);}
        if(l->detail.security&1u){
            txt(12,126,&font_small,(l->detail.security&4u)?(l->remote.ble==PRB_CONNECTED?"Connected / bonded":"Last pairing: bonded"):(l->remote.ble==PRB_CONNECTED?"Connected / encrypted":"Last pairing: encrypted"),GREEN,BG);
        }else if(l->online&&l->reply_len>=14&&l->reply_data[0]!=PRB_OK&&(l->reply_op==PRB_BLE_SCAN||l->reply_op==PRB_BLE_PAIR||l->reply_op==PRB_BLE_PAIR_ADV||l->reply_op==PRB_BLE_AUTH||(l->reply_op==PRB_EXT&&l->reply_len>=15&&l->reply_data[14]==PRX_BLE_RECONNECT))){
            snprintf(b,sizeof b,"BLE rejected: %u / %08lX",l->reply_data[0],(unsigned long)prb_u32(l->reply_data+10));txt(12,126,&font_small,b,RED,BG);
        }else if(l->online&&l->remote.ble==PRB_ERROR){
            snprintf(b,sizeof b,"BLE error %08lX",(unsigned long)l->remote.error);txt(12,126,&font_small,b,RED,BG);
        }else if(l->remote.ble==PRB_ADVERTISING)txt(12,126,&font_small,"Find PicoRem on your peer",MUTED,BG);
        else txt(12,126,&font_small,"Tap a connectable device",MUTED,BG);
        unsigned pages=(l->peer_loaded+2u)/3u;if(pages&&bt_page>=pages)bt_page=0;
        for(unsigned i=0;i<3;i++){
            unsigned idx=bt_page*3u+i;if(idx>=l->peer_loaded)break;
            const prb_peer_t *p=&l->peers[idx];char name[33],addr[32];
            for(unsigned j=0;j<p->name_len;j++)name[j]=(p->name[j]>=32&&p->name[j]<127)?p->name[j]:'?';
            name[p->name_len]=0;char short_name[33];fit_text(short_name,sizeof short_name,name,&font_small,210);
            snprintf(addr,sizeof addr,"%02X:%02X:%02X:%02X:%02X:%02X %d",p->addr[5],p->addr[4],p->addr[3],p->addr[2],p->addr[1],p->addr[0],p->rssi);
            display_fill(10,146+i*32,220,30,PANEL);
            txt(14,148+i*32,&font_small,name[0]?short_name:"Unnamed device",p->connectable?WHITE:MUTED,PANEL);
            txt(14,162+i*32,&font_small,addr,MUTED,PANEL);
        }
        action_pair(245,busy?"Stop":"Clear",pages>1?"Next page":"");
    }
    footer(NULL);
}
static void bluetooth_draw(const diag_state_t *s){
    bluetooth_body(s);bt_view_make(&bt_view_cache,s);bt_view_valid=true;
}
static void dirty_pair(unsigned y,const char *left,const char *right){
    if(dirty_changed(DIRTY_PAIR+y,left,right,0))action_pair(y,left,right);
}
static void dirty_footer(const char *right){
    if(dirty_changed(DIRTY_FOOTER,right,NULL,0))footer(right);
}
static const char *bridge_op(uint8_t op){
    switch(op){
        case PRB_HELLO:return "Link";
        case PRB_POWER:return "Power";
        case PRB_WIFI_SCAN:return "WiFi scan";
        case PRB_WIFI_OFF:return "WiFi off";
        case PRB_BLE_SCAN:return "BLE scan";
        case PRB_BLE_OFF:return "BLE off";
        case PRB_BLE_ADV:return "BLE adv";
        case PRB_RGB:return "RGB";
        case PRB_WIFI_CONNECT:return "WiFi join";
        case PRB_BLE_CONNECT:return "BLE join";
        default:return "Command";
    }
}
static void wireless_draw(const diag_state_t *s){
    const prb_link_t *l=&s->wireless;
    const prb_status_t *r=&l->remote;
    char b[48];
    snprintf(b,sizeof b,"%lu %s",(unsigned long)prb_current_baud(l),l->modem?"modem":"baud");
    row_status(79,"UART bridge",!l->enabled?"Disabled":l->sleeping?"Sleep armed":prb_baud_busy(l)?"Negotiating":l->timed_out?"No reply":l->online?b:"Waking / probe",
        l->online&&!prb_baud_busy(l)?GREEN:l->timed_out?RED:MUTED);
    if(l->online){
        row_status(104,"Power",l->sleeping?"Light sleep req":r->power==PRB_ACTIVE?"Active":"Standby",r->power?CYAN:GREEN);
        snprintf(b,sizeof b,"%s / %u",bridge_radio(r->wifi),(unsigned)r->aps);
        row_status(129,"Wi-Fi APs",b,r->wifi==PRB_ERROR?RED:WHITE);
        snprintf(b,sizeof b,"%s / %u",bridge_radio(r->ble),(unsigned)r->peers);
        row_status(154,"BLE reports",b,r->ble==PRB_ERROR?RED:WHITE);
        if(l->uart_errors)snprintf(b,sizeof b,"UART errors: %lu",(unsigned long)l->uart_errors);
        else if(l->rx_overruns||l->link_timeouts)snprintf(b,sizeof b,"RX drop:%lu  timeout:%lu",(unsigned long)l->rx_overruns,(unsigned long)l->link_timeouts);
        else if(l->baud_failures)snprintf(b,sizeof b,"Baud fallbacks: %lu",(unsigned long)l->baud_failures);
        else if(l->local_notice==1)snprintf(b,sizeof b,"Busy - action not queued");
        else if(l->local_notice==2)snprintf(b,sizeof b,"UART timeout - relink");
        else if(l->queued_op)snprintf(b,sizeof b,"Queued: %s",bridge_op(l->queued_op));
        else if(l->detail.lan_seconds&&l->tcp_roundtrips)snprintf(b,sizeof b,"TCP %uB | RTT %lums",
            (unsigned)(prb_bulk_supported(l)?PRB_BULK_BLOCK:PRB_TCP_TX_MAX),(unsigned long)((l->tcp_avg_q8+128u)/256u));
        else if(l->pending&&l->op!=PRB_INFO&&l->op!=PRB_STATUS)snprintf(b,sizeof b,"Sending: %s",bridge_op(l->op));
        else if(l->reply_len>=PRB_STATUS_SIZE&&l->reply_data[0]!=PRB_OK)
            snprintf(b,sizeof b,"%s E%u:%08" PRIX32,bridge_op(l->reply_op),l->reply_data[0],prb_u32(l->reply_data+10));
        else if(r->error&&(r->wifi==PRB_ERROR||r->ble==PRB_ERROR))snprintf(b,sizeof b,"Radio error: %08" PRIX32,r->error);
        else if(l->detail.lan_seconds)snprintf(b,sizeof b,"TCP block: %u bytes",(unsigned)(prb_bulk_supported(l)?PRB_BULK_BLOCK:PRB_TCP_TX_MAX));
        else if(l->reply_len>=PRB_STATUS_SIZE)
            snprintf(b,sizeof b,"%s ACK | RGB %s",bridge_op(l->reply_op),!(r->caps&PRB_CAP_RGB)?"N/A":r->rgb?"On":"Off");
        else snprintf(b,sizeof b,"UART RX:%" PRIu32,l->rx_bytes);
    }else{
        row_status(104,"Power","Unknown",MUTED);
        row_status(129,"Wi-Fi APs","--",MUTED);
        row_status(154,"BLE reports","--",MUTED);
        snprintf(b,sizeof b,"%s",l->enabled?"Waiting for ESP32":"Power module first");
    }
    dirty_text(179,19,&font_small,b,MUTED);
    dirty_pair(200,l->closing||l->close_requested?"Closing":l->enabled?"Unlink":"Link",l->sleeping?"Wake":l->online&&r->power==PRB_ACTIVE?"Standby":"Activate");
    dirty_pair(227,l->online&&(r->wifi==PRB_SCANNING||r->wifi==PRB_CONNECTING||r->wifi==PRB_CONNECTED)?"Wi-Fi stop":"Wi-Fi scan",l->online&&(r->ble==PRB_SCANNING||r->ble==PRB_STARTING||r->ble==PRB_CONNECTING||r->ble==PRB_CONNECTED)?"BLE stop":"BLE scan");
    dirty_pair(254,l->online&&r->ble==PRB_ADVERTISING?"Stop advert":"Advertise",r->caps&PRB_CAP_RGB?"RGB test":"RGB N/A");
    dirty_footer(l->sleeping?"Wake":l->online&&(r->caps&PRB_CAP_LIGHT_SLEEP)?"Light sleep":NULL);
}
static void brightness_draw(const diag_state_t *s){
    const unsigned v=s->policy.brightness<10?10:s->policy.brightness>100?100:s->policy.brightness;
    char b[12];snprintf(b,sizeof b,"%u%%",v);
    row_status(80,"Brightness",b,WHITE);
    display_fill(12,107,216,30,BG);
    box(12,107,48,30,PANEL);centered(36,113,&font_body,"-",v>10?CYAN:MUTED,PANEL);
    box(180,107,48,30,PANEL);centered(204,113,&font_body,"+",v<100?CYAN:MUTED,PANEL);
    unsigned knob=PR_BRIGHT_X0+(v-10u)*(PR_BRIGHT_X1-PR_BRIGHT_X0)/90u;
    display_fill(PR_BRIGHT_X0,119,PR_BRIGHT_X1-PR_BRIGHT_X0+1u,6,PANEL2);
    display_fill(PR_BRIGHT_X0,119,knob-PR_BRIGHT_X0+1u,6,CYAN);
    box(knob-4u,110,9,24,CYAN);
}
static void timeout_text(char *b,size_t n,uint32_t sec){
    if(!sec)snprintf(b,n,"Off");
    else if(sec>=3600u&&sec%3600u==0)snprintf(b,n,"%lu h",(unsigned long)(sec/3600u));
    else if(sec>=60u&&sec%60u==0)snprintf(b,n,"%lu min",(unsigned long)(sec/60u));
    else snprintf(b,n,"%lu s",(unsigned long)sec);
}
static void timeout_rows(const diag_state_t *s){
    const pr_power_policy_t *p=&s->policy;char b[16];
    const uint32_t vals[]={p->dim_s,p->sleep_s,p->idle_s};
    const char *labels[]={"Idle after","Light sleep after","Deep sleep after"};
    for(unsigned i=0;i<3;++i){
        unsigned y=79u+i*53u;
        timeout_text(b,sizeof b,vals[i]);
        box(10,y,220,50,PANEL);
        txt(17,y+2,&font_small,labels[i],WHITE,PANEL);
        box(15,y+20,46,27,PANEL2);centered(38,y+26,&font_body,"-",CYAN,PANEL2);
        centered(120,y+26,&font_body,b,CYAN,PANEL);
        box(178,y+20,47,27,PANEL2);centered(201,y+26,&font_body,"+",CYAN,PANEL2);
    }
}
static void power_settings_draw(const diag_state_t *s){
    nested_heading("Power states","Light: touch/key | Deep: key");
    timeout_rows(s);notice_at(s,242);
    footer("Save now");
}
static void brightness_page(const diag_state_t *s){
    nested_heading("Brightness","Adjust display backlight");
    brightness_draw(s);
    txt(12,151,&font_small,"Drag slider or tap - / +.",MUTED,BG);
    txt(12,174,&font_small,"Changes apply immediately.",MUTED,BG);
    notice_at(s,242);footer("Save now");
}
static const pr_wall_entry_t *active_wall(const diag_state_t *s){
    if(!pr_wall_present(s->wallpapers,s->prefs.wallpaper))return NULL;
    const pr_wall_entry_t *w=&s->wallpapers->entries[s->prefs.wallpaper];
    return w->pixels?w:NULL;
}
static void wallpaper_draw(const diag_state_t *s){
    nested_heading("Wallpaper",s->wallpaper_uploading?"Receiving wallpaper...":"Select an image or built-in");
    for(unsigned i=0;i<5;++i){
        unsigned index=wall_page*5+i;
        if(index>PR_WALL_COUNT)break;
        unsigned slot=index?index-1:PR_WALL_NONE;
        bool present=pr_wall_present(s->wallpapers,slot);
        char name[48];
        if(!index)snprintf(name,sizeof name,"Built-in");
        else snprintf(name,sizeof name,"%u: %s",index,present?s->wallpapers->entries[slot].name:"Empty");
        list_card(79+29*i,27,name,NULL,(!index||present)&&!s->wallpaper_uploading,s->prefs.wallpaper==slot);
    }
    notice_at(s,233);
    box(10,255,70,24,PANEL);centered(45,259,&font_small,"Prev",wall_page?WHITE:MUTED,PANEL);
    centered(120,259,&font_small,wall_page?"2 / 2":"1 / 2",WHITE,BG);
    box(160,255,70,24,PANEL);centered(195,259,&font_small,"Next",wall_page?MUTED:WHITE,PANEL);
    footer("Save now");
}
static void appearance_draw(const diag_state_t *s){
    nested_heading("Display & theme",NULL);
    char name[48],value[40];
    snprintf(name,sizeof name,"Theme: %s",pr_theme_name(s->prefs.theme));
    list_card(79,32,name,NULL,true,true);
    const pr_wall_entry_t *w=active_wall(s);
    snprintf(name,sizeof name,"Wallpaper: %s",w?w->name:"Built-in");
    list_card(115,32,name,NULL,true,false);
    snprintf(value,sizeof value,"Brightness: %u%%",(unsigned)s->policy.brightness);
    list_card(151,32,value,NULL,true,false);
    list_card(187,32,s->prefs.startup_animation?"Startup animation: On":"Startup animation: Off",NULL,true,false);
    list_card(223,32,"Preview startup",NULL,true,false);
    notice_at(s,263);footer("Save now");
}
static void theme_draw(const diag_state_t *s){
    nested_heading("Theme","Tap to preview instantly");
    for(unsigned i=0;i<PR_THEME_COUNT;++i){
        unsigned y=79+43u*i;bool active=s->prefs.theme==i;
        list_card(y,39,pr_theme_name(i),NULL,true,active);
        display_fill(150,y+12,15,15,palettes[i].bg);
        display_fill(168,y+12,15,15,palettes[i].accent);
        display_fill(186,y+12,15,15,palettes[i].panel);
    }
    notice_at(s,255);footer("Save now");
}
static void mapping_draw(const diag_state_t *s){
    nested_heading("Button mapping",profile_valid(s)?"Selected profile - read only":"Select a device first");
    if(!profile_valid(s)){
        list_card(83,44,"No selected profile","Select one from Home",false,false);
        footer(NULL);return;
    }
    char line[40];fit_text(line,sizeof line,s->profile->name,&font_small,215);
    txt(12,79,&font_small,line,CYAN,BG);
    for(unsigned i=0;i<5u;++i){
        unsigned k=mapping_page*5u+i;
        unsigned code=s->profile->keys[k];
        char caption[24];snprintf(caption,sizeof caption,"Key %s",names[k]);
        row_status(101+29u*i,caption,code<s->profile->count?pdp_label(s->profile,code):"Unassigned",code<s->profile->count?WHITE:MUTED);
    }
    box(10,255,70,24,PANEL);centered(45,259,&font_small,"Prev",mapping_page?WHITE:MUTED,PANEL);
    snprintf(line,sizeof line,"%u / 3",mapping_page+1);centered(120,259,&font_small,line,WHITE,BG);
    box(160,255,70,24,PANEL);centered(195,259,&font_small,"Next",mapping_page<2?WHITE:MUTED,PANEL);
    footer(NULL);
}
void diag_ui_brightness_refresh(const diag_state_t *s){
    if(page!=UI_BRIGHTNESS)return;
    brightness_draw(s);notice_at(s,242);
}
void diag_ui_settings_refresh(const diag_state_t *s){
    if(page==UI_POWER_SETTINGS){timeout_rows(s);notice_at(s,242);}
    else if(page==UI_BRIGHTNESS){brightness_draw(s);notice_at(s,242);}
    else if(page==UI_APPEARANCE){appearance_draw(s);}
    else if(page==UI_THEME){theme_draw(s);}
    else if(page==UI_WALLPAPER){diag_ui_open(page,s);}
    else if(page==UI_POWER){power_page_data(&s->battery);notice_at(s,263);footer("Save now");}
    else if(page==UI_SETTINGS||page==UI_POWER_MENU)notice_at(s,263);
}
void diag_ui_delete_result(const diag_state_t *s,uint16_t result){
    if(result==PRM_OK){library_manage=false;diag_ui_open(delete_target.kind?UI_ACTIVITIES:UI_DEVICES,s);}
    else{delete_error=result;diag_ui_open(UI_PROFILE_REMOVE,s);}
}
void diag_ui_rename_result(const diag_state_t *s,uint16_t result){
    if(result==PRM_OK){library_manage=false;library_query[0]=0;library_page=0;diag_ui_open(delete_target.kind?UI_ACTIVITIES:UI_DEVICES,s);}
    else{keyboard_error=result;diag_ui_open(UI_OSK,s);}
}
/* The status and Back chrome stay fixed while the usage overview scrolls.
 * Coordinates are content-relative; partial glyph rows are clipped in txt_clip. */
static pr_storage_view_t storage_summary(const diag_state_t *s){
    uint32_t config=s->policy_persistent&&s->settings_generation&&*s->settings_generation?PR_CFG_NET_END:0;
    return pr_storage_view(s->flash_bytes,s->flash_ok,s->firmware_bytes,config,s->directory,s->profile_persistent,s->wallpapers);
}
static void storage_rect(unsigned x,int y,unsigned w,unsigned h,uint16_t c){
    y+=PR_STORAGE_TOP-(int)storage_offset;
    int a=y<PR_STORAGE_TOP?PR_STORAGE_TOP:y,b=y+(int)h>PR_STORAGE_BOTTOM?PR_STORAGE_BOTTOM:y+(int)h;
    if(b>a)display_fill(x,(unsigned)a,w,(unsigned)(b-a),c);
}
static void storage_text(unsigned x,int y,const pr_font_t *f,const char *t,uint16_t fg){
    txt_clip(x,y+PR_STORAGE_TOP-(int)storage_offset,f,t,fg,BG,PR_STORAGE_TOP,PR_STORAGE_BOTTOM);
}
static void storage_amount(char *out,size_t n,uint32_t bytes){
    if(bytes>=PR_MIB){unsigned hundredths=(unsigned)(((uint64_t)bytes*100u+PR_MIB/2u)/PR_MIB);snprintf(out,n,"%u.%02u MiB",hundredths/100u,hundredths%100u);}
    else if(bytes>=1024u){unsigned tenths=(unsigned)((bytes*10u+512u)/1024u);snprintf(out,n,"%u.%u KiB",tenths/10u,tenths%10u);}
    else snprintf(out,n,"%lu B",(unsigned long)bytes);
}
static void storage_draw(const diag_state_t *s){
    pr_storage_view_t v=storage_summary(s);storage_cache=v;
    display_fill(0,PR_STORAGE_TOP,240,PR_STORAGE_BOTTOM-PR_STORAGE_TOP,BG);
    if(!v.valid){storage_text(13,8,&font_label,"Storage unavailable",RED);storage_text(13,41,&font_small,"Check flash in System info.",MUTED);return;}
    const uint16_t shades[PR_ST_COUNT]={RGB(90,151,246),RGB(62,201,149),RGB(246,176,78),RGB(185,126,240),RGB(55,190,205),RGB(110,122,143),PANEL2};
    const char *const labels[PR_ST_COUNT]={"Firmware","Devices","Activities","Wallpapers","Settings","Reserved","Available"};
    char a[32],b[32],line[80],sub[64];
    storage_amount(a,sizeof a,v.bytes[PR_ST_AVAILABLE]);snprintf(line,sizeof line,"%s available",a);storage_text(13,5,&font_label,line,WHITE);
    storage_amount(a,sizeof a,v.used);storage_amount(b,sizeof b,v.total);
    snprintf(line,sizeof line,"%s used / %s total",a,b);storage_text(13,31,&font_small,line,MUTED);
    storage_rect(13,54,210,17,EDGE);
    unsigned start=0;
    for(unsigned i=0;i<PR_ST_COUNT;++i){
        unsigned end=pr_storage_bar_end(&v,i,208);
        if(end>start)storage_rect(14+start,55,end-start,15,shades[i]);
        start=end;
    }
    storage_text(13,79,&font_small,"Installed content & capacity",MUTED);
    for(unsigned i=0;i<PR_ST_COUNT;++i){
        int y=103+38*(int)i;storage_rect(14,y+5,9,9,shades[i]);
        storage_text(31,y,&font_body,labels[i],WHITE);
        storage_amount(a,sizeof a,v.bytes[i]);unsigned w=width(&font_small,a);
        storage_text(225u-w,y+2,&font_small,a,WHITE);
        switch(i){
            case PR_ST_FIRMWARE:snprintf(sub,sizeof sub,"%s",v.bytes[i]?"Current application image":"Image size unavailable");break;
            case PR_ST_DEVICES:snprintf(sub,sizeof sub,"%u installed device%s",v.devices,v.devices==1?"":"s");break;
            case PR_ST_ACTIVITIES:snprintf(sub,sizeof sub,"%u installed activit%s",v.activities,v.activities==1?"y":"ies");break;
            case PR_ST_WALLPAPERS:snprintf(sub,sizeof sub,"%u of %u slots used",v.wallpapers,PR_WALL_COUNT);break;
            case PR_ST_SETTINGS:snprintf(sub,sizeof sub,"%s",v.bytes[i]?"Saved preferences / network":"No saved record");break;
            case PR_ST_RESERVED:snprintf(sub,sizeof sub,"System banks and journals");break;
            default:snprintf(sub,sizeof sub,"%u profile / %u image slots",v.profile_free,v.wall_free);break;
        }
        storage_text(31,y+19,&font_small,sub,MUTED);
        storage_rect(13,y+36,210,1,GRID);
    }
    storage_text(13,377,&font_small,"Space is allocated by slot.",MUTED);
    if(v.profile_blocked||v.wall_blocked){snprintf(line,sizeof line,"%u blocked slot(s)",v.profile_blocked+v.wall_blocked);storage_text(13,396,&font_small,line,AMBER);}
    else storage_text(13,396,&font_small,"Reserved space is not pooled.",MUTED);
    /* Thin scrollbar, with thumb proportional to content and scroll. */
    unsigned view=PR_STORAGE_BOTTOM-PR_STORAGE_TOP,thumb=view*view/PR_STORAGE_HEIGHT;
    unsigned travel=view-thumb,limit=PR_STORAGE_HEIGHT-view;
    display_fill(235,PR_STORAGE_TOP,2,view,GRID);
    display_fill(235,PR_STORAGE_TOP+storage_offset*travel/limit,2,thumb,MUTED);
}
void diag_ui_storage_scroll(int delta,const diag_state_t *s){
    if(page!=UI_STORAGE||!storage_cache.valid)return;
    unsigned next=pr_storage_scroll_to(storage_offset,delta);
    if(next!=storage_offset){storage_offset=next;storage_draw(s);}
}
/* Hidden local screen: no launcher, key map, USB or LAN entry point. */
#define BL_BG RGB(5,15,10)
#define BL_PANEL RGB(13,35,22)
#define BL_GREEN RGB(90,255,146)
#define BL_MUTED RGB(140,192,155)
static void blaster_refresh(const diag_state_t *s){
    const pr_blaster_t *b=&s->blaster;
    bool running=pr_blaster_running(b);
    if(dirty_changed(DIRTY_CARD+94,b->eu?"EU":"NA",NULL,running)){
        display_fill(10,92,220,48,BL_PANEL);
        txt(19,98,&font_small,"DATABASE",BL_MUTED,BL_PANEL);
        txt(19,116,&font_body,b->eu?"Europe":"North America",BL_GREEN,BL_PANEL);
        if(!running)txt(204,115,&font_body,">",BL_GREEN,BL_PANEL);
    }
    char progress[32],details[40];
    snprintf(progress,sizeof progress,"%u / %u",b->processed,pr_blaster_count(b));
    snprintf(details,sizeof details,"Sent %u  Skipped %u",b->sent,b->skipped);
    if(dirty_changed(DIRTY_PROGRESS,progress,details,b->status)){
        display_fill(10,148,220,74,BL_BG);
        centered(120,151,&font_label,progress,BL_GREEN,BL_BG);
        display_fill(20,177,200,8,BL_PANEL);
        unsigned filled=200u*b->processed/pr_blaster_count(b);
        if(filled)display_fill(20,177,filled,8,BL_GREEN);
        centered(120,191,&font_small,details,BL_MUTED,BL_BG);
        const char *label=b->status==PR_BLASTER_RUNNING?"Sending...":
            b->status==PR_BLASTER_DONE?"Pass complete":b->status==PR_BLASTER_STOPPED?"Stopped":
            b->status==PR_BLASTER_ERROR?"Transmit error":b->status==PR_BLASTER_BUSY?"Device busy":"Ready";
        centered(120,207,&font_small,label,BL_GREEN,BL_BG);
    }
    if(dirty_changed(DIRTY_CARD+232,running?"Stop":"Start",NULL,running)){
        display_fill(10,232,220,42,running?RGB(94,43,26):BL_GREEN);
        centered(120,244,&font_label,running?"Stop":"Start",running?RGB(255,220,174):BL_BG,running?RGB(94,43,26):BL_GREEN);
    }
}
static void blaster_draw(const diag_state_t *s){
    display_fill(0,24,240,296,BL_BG);
    txt(12,30,&font_title,"IR Blaster",BL_GREEN,BL_BG);
    txt(12,62,&font_small,"Power codes for your own TVs",BL_MUTED,BL_BG);
    display_fill(0,282,240,38,BL_PANEL);
    centered(120,294,&font_body,"Exit",BL_GREEN,BL_PANEL);
    blaster_refresh(s);
}
void diag_ui_open(ui_page_t dest,const diag_state_t *s) {
    memset(dirty_regions,0,sizeof dirty_regions);bt_view_valid=false;
    touch_outline_active=false;
    preview_pressed=PDP4_HIT_NONE;
    if(dest==UI_LAYOUT_PREVIEW&&page!=UI_LAYOUT_PREVIEW){
        preview=(pdp4_view_t){0};preview_runtime=false;
        preview_ram=!s->profile_uploading&&s->layout_candidate&&pdp4_parse(s->layout_candidate,s->layout_candidate_len,&preview);
        if(!preview_ram)(void)pdp4_parse(pdp4_demo,sizeof pdp4_demo,&preview);
        preview_page=preview.initial_page;
    }else if(dest==UI_PROFILE){
        if(page!=UI_PROFILE&&page!=UI_OSK)profile_all=false;
        (void)preview_load_runtime(s,page!=UI_PROFILE);
    }else if(dest!=UI_LAYOUT_PREVIEW){preview=(pdp4_view_t){0};preview_ram=false;preview_runtime=false;}
    diag_ui_set_theme(s->prefs.theme);
    if(dest==UI_SETTINGS&&pr_ui_routes_keys(page))settings_return=page;
    if(dest!=page)wifi_forget_confirm=false;
    if(dest==UI_COLOR) {
        if(page!=UI_COLOR) color_return=page;
        page=UI_COLOR;
        display_pattern();
        return;
    }
    if(dest==UI_BATTERY_CAL&&page!=UI_BATTERY_CAL)cal_meter_mv=cal_clamp((int)((s->battery.mv+5u)/10u*10u));
    if(dest==UI_BUTTON_MAP&&page!=UI_BUTTON_MAP)mapping_page=0;
    if(dest==UI_STORAGE&&page!=UI_STORAGE)storage_offset=0;
    if(dest==UI_WALLPAPER&&page!=UI_WALLPAPER&&page!=UI_WALL_PREVIEW)wall_page=0;
    if(dest==UI_PROFILE&&page!=UI_PROFILE&&page!=UI_OSK){profile_page=0;profile_all=false;profile_category=PDP_GROUP_ALL;command_query[0]=0;}
    if(dest!=page&&(dest==UI_DEVICES||dest==UI_ACTIVITIES)&&page!=UI_OSK&&page!=UI_PROFILE_MANAGE&&page!=UI_PROFILE_REMOVE){library_page=0;library_manage=false;library_query[0]=0;}
    page=dest;
    rx_probe_cache_valid=false;
    display_fill(0,0,240,320,BG);
    status(s); shown_battery=s->battery; battery_cache_valid=true;
    char str[45];
    switch(page) {
        case UI_HOME: launcher_draw(s);break;
        case UI_ACTIVITY_CHOICE:{
            const pdp_entry_t *e=choice_entry(s);
            nested_heading("Activity",NULL);
            if(!e){txt(12,90,&font_body,"Profile changed",AMBER,BG);footer(NULL);break;}
            image(106,79,28,icon_film,CYAN,BG);
            char fit[40];fit_text(fit,sizeof fit,e->view.name,&font_title,220);
            centered(120,119,&font_title,fit,WHITE,BG);
            char details[40];snprintf(details,sizeof details,"%u start / %u end steps",(unsigned)e->view.seq_count,(unsigned)e->view.stop_count);
            centered(120,159,&font_small,details,MUTED,BG);
            list_card(193,44,"Start activity",NULL,!s->profile_uploading,true);
            list_card(242,39,"Open controls only",NULL,!s->profile_uploading,false);
            footer(NULL);break;
        }
        case UI_WALLPAPER: wallpaper_draw(s);break;
        case UI_WALL_PREVIEW: {
            const pr_wall_entry_t *w=active_wall(s);
            if(w)display_pixels(0,0,240,320,w->pixels);
            footer(NULL);break;
        }
        case UI_DEVICES: library_draw(s,false);break;
        case UI_ADD_DEVICE:
            nested_heading("Add device","Connect PicoRem to your PC");
            box(10,83,220,139,PANEL);
            txt(20,93,&font_label,"PicoRem Studio",CYAN,PANEL);
            txt(20,122,&font_small,"1. Find your equipment",WHITE,PANEL);
            txt(20,145,&font_small,"2. Test and select commands",WHITE,PANEL);
            txt(20,168,&font_small,"3. Transfer to PicoRem",WHITE,PANEL);
            txt(20,193,&font_small,"Then unplug and use it.",MUTED,PANEL);
            active_strip(s,244);footer(NULL); break;
        case UI_ACTIVITIES: library_draw(s,true);break;
        case UI_OSK: osk_draw();break;
        case UI_PROFILE_MANAGE:
            nested_heading("Manage profile",NULL);
            list_card(83,44,delete_target.name,delete_target.kind?"Activity":"Device",false,true);
            list_card(143,45,"Rename","Edit name on PicoRem",true,false);
            list_card(197,45,"Remove","Delete from this remote",true,false);
            footer(NULL);break;
        case UI_PROFILE_REMOVE:
            heading("Remove profile","This affects PicoRem only");
            {char name[32];profile_fit(name,sizeof name,delete_target.name,&font_body,205);
            list_card(83,44,name,delete_target.kind?"Activity":"Device",false,true);}
            txt(12,146,&font_small,"Studio data stays intact.",MUTED,BG);
            txt(12,169,&font_small,"Transfer again to restore it.",MUTED,BG);
            if(delete_error)txt(12,193,&font_small,delete_error==PRM_BUSY?"Busy - stop upload first":"Changed or write failed",RED,BG);
            box(10,236,106,39,PANEL);centered(63,248,&font_body,"Cancel",WHITE,PANEL);
            box(124,236,106,39,PANEL);centered(177,248,&font_body,"Remove",RED,PANEL);
            active_strip(s,213);footer(NULL);break;
        case UI_POWER_SETTINGS: power_settings_draw(s);break;
        case UI_BRIGHTNESS: brightness_page(s);break;
        case UI_THEME: theme_draw(s);break;
        case UI_BUTTON_MAP: mapping_draw(s);break;
        case UI_PREF_RESET:
            nested_heading("Restore defaults","Appearance and power only");
            txt(12,89,&font_small,"Resets theme, brightness, timers.",WHITE,BG);
            txt(12,115,&font_small,"Startup animation is enabled.",WHITE,BG);
            txt(12,141,&font_small,"Profiles and fitted-cell setting stay.",MUTED,BG);
            txt(12,171,&font_small,"Changes save automatically.",MUTED,BG);
            action_pair(245,"Cancel","Reset settings");
            footer(NULL);break;
        case UI_SETTINGS:
            nested_heading("Settings","Physical keys paused");
            menu_card(79,"Display & theme","Brightness, wallpaper",icon_sparkle);
            menu_card(123,"Power & battery","Power states, charge",icon_settings);
            menu_card(167,"Connections","Bluetooth, Wi-Fi",icon_devices);
            menu_card(211,"Device & system","Mapping, storage, service",icon_info);
            notice_at(s,263);footer("Save now");break;
        case UI_POWER_MENU:
            if(!s->policy.idle_s)snprintf(str,sizeof str,"Deep sleep: disabled");
            else if(s->dormant.entries)snprintf(str,sizeof str,"Deep wakes: %lu (%s)",(unsigned long)s->dormant.entries,pr_dormant_wake_text(s->dormant.last_wake));
            else if(s->dormant.status==PR_DORMANT_UNSUPPORTED)snprintf(str,sizeof str,"Deep sleep: clock unavailable");
            else if(s->dormant.status==PR_DORMANT_USB)snprintf(str,sizeof str,"Deep sleep: battery only");
            else if(s->dormant.status==PR_DORMANT_TOUCH_OFFLINE)snprintf(str,sizeof str,"Deep sleep: touch offline");
            else if(s->dormant.status==PR_DORMANT_BUSY)snprintf(str,sizeof str,"Deep sleep: service busy");
            else if(s->dormant.status==PR_DORMANT_MODEM)snprintf(str,sizeof str,"Deep sleep: modem active");
            else if(s->dormant.status==PR_DORMANT_STORAGE)snprintf(str,sizeof str,"Deep sleep: settings pending");
            else if(s->dormant.status==PR_DORMANT_INPUT)snprintf(str,sizeof str,"Deep sleep: input held");
            else snprintf(str,sizeof str,"Deep sleep: automatic on battery");
            nested_heading("Power & battery",str);
            list_card(79,41,"Battery status","Charge and voltage",true,false);
            list_card(124,41,"Power state timers","Idle, light sleep, deep sleep",true,false);
            if(s->cpu.available){
                uint32_t khz=(s->prefs.cpu_fixed?s->cpu.boot_hz:s->cpu.boot_hz/2u)/1000u;
                snprintf(str,sizeof str,"%s %lu.%lu MHz",s->prefs.cpu_fixed?"Fixed:":s->cpu.low_entries?"Idle used:":"Idle target:",(unsigned long)(khz/1000),(unsigned long)((khz%1000)/100));
            }else snprintf(str,sizeof str,"Scaling unavailable");
            list_card(169,41,s->prefs.cpu_fixed?"CPU: Full speed":"CPU: Automatic",str,s->cpu.available,false);
            list_card(214,41,"Sleep now","Light sleep; touch or key",true,false);
            notice_at(s,263);footer("Save now");break;
        case UI_CONNECTIONS:
            nested_heading("Connections",NULL);
            list_card(79,51,"Bluetooth","Pair and manage devices",true,false);
            list_card(136,51,"Wi-Fi","Configure from Studio",true,false);
            list_card(193,51,"System information","Network address and status",true,false);
            footer(NULL);break;
        case UI_WIFI_INFO:
            nested_heading("Wi-Fi","Saved network / on demand");wifi_info_draw(s);footer(NULL);break;
        case UI_UPDATE:
            nested_heading("Firmware update","Open /update in your browser");update_info_draw(s);footer(NULL);break;
        case UI_MENU_MORE:
            nested_heading("Device & system",NULL);
            list_card(72,27,"Button mapping",NULL,true,false);
            list_card(101,27,"Storage",NULL,true,false);
            list_card(130,27,"USB connection",NULL,true,false);
            list_card(159,27,"System information",NULL,true,false);
            list_card(188,27,"Firmware update",NULL,true,false);
            list_card(217,27,"Restore preferences",NULL,true,false);
            list_card(246,27,"Diagnostics",NULL,true,false);
            footer("Save now");break;
        case UI_DIAGNOSTICS:
            nested_heading("Diagnostics","Hardware verification");
            list_card(79,30,"Display",NULL,true,false);
            list_card(112,30,"Touchscreen",NULL,true,false);
            list_card(145,30,"Key matrix",NULL,true,false);
            list_card(178,30,"Battery / USB",NULL,true,false);
            list_card(211,30,"IR diagnostics",NULL,true,false);
            list_card(244,30,"Wireless bridge",NULL,true,false);
            footer("Preview"); break;
        case UI_LAYOUT_PREVIEW:
            preview_draw(s);break;
        case UI_PROFILE:
            diag_ui_profile_refresh(s,false);break;
        case UI_IR:
            if(s->loop_view)txt(12,33,&font_label,"IR loopback",WHITE,BG);
            else heading("IR monitor",NULL);
            diag_ui_rx_probe(s);break;
        case UI_TOUCH:
            heading("Touch test",NULL); touch_data(s); touch_grid(); footer("Clear"); break;
        case UI_MATRIX:
            heading("Key matrix","Rows GP8-11 / Cols GP12-15");
            for(unsigned i=0;i<16;++i) key_cell(i,&s->keys);
            matrix_summary(s);
            shown_stable=s->keys.stable; shown_tested=s->keys.tested; shown_released=s->keys.released;
            footer("Reset"); break;
        case UI_DISPLAY:
            heading("Display","Panel diagnostics");
            list_card(83,44,"Color pattern","Tap screen to return",true,false);
            list_card(132,39,"Brightness",NULL,true,false);
            char bus[48];snprintf(bus,sizeof bus,"SPI %u.%u MHz / I2C %u kHz",
                display_bus_hz()/1000000u,(display_bus_hz()/100000u)%10u,touch_bus_hz()/1000u);
            list_card(179,44,display_safe_bus()?"Compatibility mode":"Fast display",bus,true,false);
            txt(12,239,&font_small,"Tap mode to switch display speed",MUTED,BG);
            footer(NULL); break;
        case UI_IR_BLASTER: blaster_draw(s);break;
        case UI_SYSTEM:
            nested_heading("System info","PicoRem RC2 / 0.20.2");
            system_data(s);
            system_network(s);
            list_card(250,29,"Retry touch probe",NULL,true,false);
            footer("IR Blaster"); break;
        case UI_BLUETOOTH:
            nested_heading("Bluetooth","Pair or discover BLE devices");
            bluetooth_draw(s);break;
        case UI_WIRELESS:
            nested_heading("Wireless bridge","ESP32-S3 Zero / UART");
            wireless_draw(s);break;
        case UI_APPEARANCE:
            appearance_draw(s);break;
        case UI_POWER:
            snprintf(str,sizeof str,"%s / %u.%uV / %umAh",PR_CELL_MODEL,PR_CELL_NOMINAL_MV/1000u,(PR_CELL_NOMINAL_MV%1000u)/100u,PR_CELL_CAPACITY_MAH);
            nested_heading("Battery status",str);
            power_page_data(&s->battery);notice_at(s,263);
            footer("Save now"); break;
        case UI_BATTERY_CAL:
            nested_heading("Calibrate voltage","Measure cell with a DC voltmeter");
            action_pair(157,"-0.010 V","+0.010 V");
            action_pair(188,"-0.050 V","+0.050 V");
            list_card(219,25,"Reset correction",NULL,true,false);
            battery_cal_data(&s->battery);break;
        case UI_STORAGE:
            nested_heading("Storage",NULL);storage_draw(s);footer(NULL);break;
        case UI_USB:
            nested_heading("USB","Power and service connection");
            usb_page_data(&s->battery);
            list_card(185,40,s->usb_text_mode?"Text diagnostics":"Studio PRM1",s->usb_text_mode?"Tap for binary protocol":"Tap for terminal mode",true,true);
            diag_ui_studio_replay(s);
            footer(NULL); break;
        default: break;
    }
}
ui_page_t diag_ui_page(void) { return page; }
void diag_ui_status(const diag_state_t *s) {
    if(page==UI_COLOR||page==UI_WALL_PREVIEW) return;
    diag_ui_power(s);
    if(page==UI_LAYOUT_PREVIEW||(page==UI_PROFILE&&preview_runtime)){
        preview_refresh_live(s);
        return;
    }
    if(page==UI_IR_BLASTER){blaster_refresh(s);return;}
    if(page==UI_TOUCH) touch_data(s);
    if(page==UI_WIRELESS) wireless_draw(s);
    if(page==UI_BLUETOOTH&&bt_view_changed(s)) bluetooth_draw(s);
    if(page==UI_SYSTEM) {
        row_status(131,"Touch CST3530",s->touch_ready?"Online":"Offline",s->touch_ready?GREEN:RED);
        system_network(s);
    }
    if(page==UI_WIFI_INFO&&wifi_view_changed(s))wifi_info_draw(s);
    if(page==UI_UPDATE)update_info_draw(s);
    if(page==UI_STORAGE){pr_storage_view_t current=storage_summary(s);if(memcmp(&current,&storage_cache,sizeof current))storage_draw(s);}
}
void diag_ui_keys(const diag_state_t *s) {
    if(page!=UI_MATRIX) return;
    uint16_t changed=(uint16_t)((shown_stable^s->keys.stable)|(shown_tested^s->keys.tested)|(shown_released^s->keys.released));
    if(!changed) return;
    for(unsigned i=0;i<16;++i) if(changed&(1u<<i)) key_cell(i,&s->keys);
    matrix_summary(s);
    shown_stable=s->keys.stable; shown_tested=s->keys.tested; shown_released=s->keys.released;
}
static bool in(unsigned x,unsigned y,unsigned l,unsigned t,unsigned w,unsigned h) {
    return x>=l && x<l+w && y>=t && y<t+h;
}
static ui_page_t system_return=UI_MENU_MORE;
static ui_page_t parent_page(ui_page_t p){
    switch(p){
        case UI_SETTINGS:return settings_return;
        case UI_MENU_MORE:case UI_APPEARANCE:case UI_POWER_MENU:case UI_CONNECTIONS:return UI_SETTINGS;
        case UI_DIAGNOSTICS:return UI_MENU_MORE;
        case UI_ACTIVITY_CHOICE:return UI_ACTIVITIES;
        case UI_DEVICES:case UI_ACTIVITIES:return UI_HOME;
        case UI_BLUETOOTH:case UI_WIFI_INFO:return UI_CONNECTIONS;
        case UI_UPDATE:return UI_WIFI_INFO;
        case UI_THEME:case UI_WALLPAPER:return UI_APPEARANCE;
        case UI_PREF_RESET:case UI_BUTTON_MAP:case UI_STORAGE:case UI_USB:return UI_MENU_MORE;
        case UI_POWER:return power_return;
        case UI_BATTERY_CAL:return UI_POWER;
        case UI_SYSTEM:return system_return;
        case UI_WIRELESS:return UI_DIAGNOSTICS;
        case UI_BRIGHTNESS:return brightness_return;
        case UI_POWER_SETTINGS:return UI_POWER_MENU;
        case UI_IR:return ir_return;
        case UI_TOUCH:case UI_MATRIX:case UI_DISPLAY:return UI_DIAGNOSTICS;
        case UI_ADD_DEVICE:return UI_DEVICES;
        case UI_PROFILE_REMOVE:return UI_PROFILE_MANAGE;
        case UI_PROFILE_MANAGE:return delete_target.kind?UI_ACTIVITIES:UI_DEVICES;
        case UI_OSK:return keyboard_return;
        default:return p;
    }
}
static bool settings_nested(ui_page_t p){return !pr_ui_routes_keys(p)&&p!=UI_COLOR&&p!=UI_WALL_PREVIEW&&p!=UI_TOUCH&&p!=UI_MATRIX&&p!=UI_DISPLAY&&p!=UI_IR;}
static bool menu_row(unsigned x,unsigned y,unsigned i) {return in(x,y,10,79+44*i,220,40);}
ui_action_t diag_ui_tap(uint16_t x,uint16_t y,const diag_state_t *s) {
    if(x>=240||y>=320)return UI_ACTION_NONE;
    if(page==UI_LAYOUT_PREVIEW||(page==UI_PROFILE&&preview_runtime))return UI_ACTION_NONE; /* only deferred release */
    if(page==UI_IR_BLASTER){
        if(y>=282)return UI_ACTION_BLASTER_EXIT;
        if(in(x,y,10,92,220,48)&&!pr_blaster_running(&s->blaster))return UI_ACTION_BLASTER_REGION;
        if(in(x,y,10,232,220,42))return pr_blaster_running(&s->blaster)?UI_ACTION_BLASTER_STOP:UI_ACTION_BLASTER_START;
        return UI_ACTION_NONE;
    }
    /* One local tap opens the service screen. The separate Start button
     * is still required to transmit; the old version-label shortcut stays. */
    if(page==UI_SYSTEM&&(in(x,y,12,60,216,16)||(x>=120&&y>=282)))return UI_ACTION_BLASTER_OPEN;
    if(page==UI_OSK){
        unsigned previous_mode=keyboard.mode;bool previous_shift=keyboard.shift;
        if((y>=282&&x<120)||(x<41&&y>=24&&y<65)){diag_ui_open(keyboard_return,s);return UI_ACTION_NONE;}
        if(y>=282&&x>=120){
            pr_osk_trim(&keyboard);
            if(keyboard_purpose==OSK_RENAME){
                if(keyboard.text[0]&&!s->profile_uploading)return UI_ACTION_PROFILE_RENAME;
                keyboard_error=PRM_BAD_ARGUMENT;diag_ui_open(page,s);return UI_ACTION_NONE;
            }
            if(keyboard_purpose==OSK_LIBRARY){strcpy(library_query,keyboard.text);library_page=0;library_manage=false;}
            else{strcpy(command_query,keyboard.text);profile_all=true;profile_category=PDP_GROUP_ALL;profile_page=0;}
            diag_ui_open(keyboard_return,s);return UI_ACTION_NONE;
        }
        bool changed=false;
        for(unsigned r=0;r<3&&!changed;++r){
            const unsigned starts[]={5,16,40},counts[]={10,9,7};
            for(unsigned c=0;c<counts[r];++c)if(in(x,y,starts[r]+23*c,120+40*r,21,36)){
                (void)pr_osk_insert(&keyboard,pr_osk_char(&keyboard,r,c));changed=true;break;
            }
        }
        if(!changed){
            if(in(x,y,5,200,33,36)){if(keyboard.mode==PR_OSK_SYMBOLS)keyboard.mode=PR_OSK_ALPHA;else keyboard.shift=!keyboard.shift;changed=true;}
            else if(in(x,y,202,200,33,36)){pr_osk_backspace(&keyboard);changed=true;}
            else if(in(x,y,5,240,42,36)){keyboard.mode=keyboard.mode==PR_OSK_ALPHA?PR_OSK_SYMBOLS:PR_OSK_ALPHA;keyboard.shift=false;changed=true;}
            else if(in(x,y,49,240,30,36)){pr_osk_move(&keyboard,false);changed=true;}
            else if(in(x,y,81,240,78,36)){pr_osk_insert(&keyboard,' ');changed=true;}
            else if(in(x,y,161,240,30,36)){pr_osk_move(&keyboard,true);changed=true;}
            else if(in(x,y,193,240,42,36)){pr_osk_clear(&keyboard);changed=true;}
        }
        if(changed){keyboard_error=0;osk_field_draw();if(previous_mode!=keyboard.mode||previous_shift!=keyboard.shift)osk_keys_draw();}
        return UI_ACTION_NONE;
    }

    if(page==UI_COLOR) { diag_ui_open(color_return,s); return UI_ACTION_NONE; }
    if(page==UI_WALL_PREVIEW){diag_ui_open(UI_WALLPAPER,s);return UI_ACTION_NONE;}
    if(y>=282) {
        if(page==UI_PROFILE){
            if(x<65&&profile_page){--profile_page;diag_ui_profile_refresh(s,false);}
            else if(x>=125&&x<190&&profile_page+1<profile_pages){++profile_page;diag_ui_profile_refresh(s,false);}
            else if(x>=190)diag_ui_open(UI_HOME,s);
            return UI_ACTION_NONE;
        }
        if(page==UI_HOME){if(y>=296&&s->directory&&s->activity_active_slot<s->directory->capacity&&s->directory->entries[s->activity_active_slot].used&&s->directory->entries[s->activity_active_slot].view.kind)return UI_ACTION_ACTIVITY_END;return UI_ACTION_NONE;}
        if(page==UI_DEVICES||page==UI_ACTIVITIES||page==UI_ACTIVITY_CHOICE){
            if(x<120)diag_ui_open(parent_page(page),s);
            return UI_ACTION_NONE;
        }
        if(page==UI_DIAGNOSTICS&&x>=120){
            if(!s->profile_uploading&&!s->activity_running&&!s->profile_radio_busy)diag_ui_open(UI_LAYOUT_PREVIEW,s);
            return UI_ACTION_NONE;
        }
        if(page==UI_IR)return x<120?UI_ACTION_IR_PROBE_BACK:UI_ACTION_NONE;
        if(page==UI_ADD_DEVICE||page==UI_PROFILE_REMOVE){diag_ui_open(parent_page(page),s);return UI_ACTION_NONE;}
        if(page==UI_WIRELESS&&x>=120){
            
            if(s->wireless.sleeping||(s->wireless.online&&(s->wireless.remote.caps&PRB_CAP_LIGHT_SLEEP)))return UI_ACTION_BRIDGE_SLEEP;
            return UI_ACTION_NONE;
        }
        if(settings_nested(page)){
            if(x<120)diag_ui_open(parent_page(page),s);
            else if(page==UI_BATTERY_CAL){uint16_t gain;
                if(battery_calibration_ready(&s->battery)&&battery_meter_gain(s->battery.raw,cal_meter_mv,&gain))return UI_ACTION_BAT_CAL_APPLY;
            }
            else if(page==UI_WALLPAPER||page==UI_THEME||page==UI_APPEARANCE||page==UI_POWER||page==UI_SETTINGS||page==UI_POWER_MENU||page==UI_POWER_SETTINGS||page==UI_BRIGHTNESS||page==UI_MENU_MORE)return UI_ACTION_POLICY_SAVE;
            return UI_ACTION_NONE;
        }
        if(page==UI_TOUCH || page==UI_MATRIX || page==UI_DISPLAY) {
            if(x<120) diag_ui_open(parent_page(page),s);
            else if(page==UI_TOUCH) return UI_ACTION_CLEAR_TOUCH;
            else if(page==UI_MATRIX) return UI_ACTION_CLEAR_KEYS;
        }
        return UI_ACTION_NONE;
    }
    if(x<41 && y>=24 && y<75&&(settings_nested(page)||page==UI_ADD_DEVICE||page==UI_ACTIVITY_CHOICE||page==UI_DEVICES||page==UI_ACTIVITIES)){
        ui_page_t parent=parent_page(page);
        if(parent!=page){diag_ui_open(parent,s);return UI_ACTION_NONE;}
    }
    if(page==UI_HOME) {
        if(in(x,y,190,26,50,42))diag_ui_open(UI_SETTINGS,s);
        else if(in(x,y,10,69,220,60)&&!s->profile_uploading)diag_ui_open(profile_valid(s)?UI_PROFILE:UI_DEVICES,s);
        else if(in(x,y,10,219,107,73))diag_ui_open(UI_ACTIVITIES,s);
        else if(in(x,y,123,219,107,73))diag_ui_open(UI_DEVICES,s);
        else if(y>=139&&y<212&&!s->profile_uploading){
            unsigned i=x>=120;unsigned slot=quick_slots[i];
            if(s->directory&&slot<s->directory->capacity&&s->directory->entries[slot].used){
                if(s->directory->entries[slot].view.kind){launcher_open_choice(slot,s);return UI_ACTION_NONE;}
                profile_selected=slot;return UI_ACTION_PROFILE_OPEN;
            }
            diag_ui_open(i?UI_ADD_DEVICE:UI_DEVICES,s);
        }
    } else if(page==UI_ACTIVITY_CHOICE){
        const pdp_entry_t *e=choice_entry(s);if(!e||s->profile_uploading)return UI_ACTION_NONE;
        profile_selected=activity_choice.slot;
        if(in(x,y,10,193,220,44))return UI_ACTION_PROFILE_START;
        if(in(x,y,10,242,220,39))return UI_ACTION_PROFILE_OPEN;
    } else if(page==UI_DEVICES||page==UI_ACTIVITIES) {
        if(page==UI_DEVICES&&!s->profile_uploading&&(in(x,y,196,31,34,29)||(!library_count&&!library_query[0]&&in(x,y,10,83,220,44)))){diag_ui_open(UI_ADD_DEVICE,s);return UI_ACTION_NONE;}
        for(unsigned i=0;i<library_count;++i)if(in(x,y,10,79+43*i,220,39)&&!s->profile_uploading){
            profile_selected=library_slots[i];
            if(library_manage&&s->directory&&profile_selected<s->directory->capacity){
                const pdp_entry_t *e=&s->directory->entries[profile_selected];
                if(!e->used)return UI_ACTION_NONE;
                delete_target.slot=(uint8_t)profile_selected;delete_target.kind=e->view.kind;delete_target.generation=e->view.generation;
                memcpy(delete_target.id,e->view.id,16);memcpy(delete_target.name,e->view.name,32);delete_error=0;
                diag_ui_open(UI_PROFILE_MANAGE,s);return UI_ACTION_NONE;
            }
            if(page==UI_ACTIVITIES&&s->directory&&profile_selected<s->directory->capacity){
                launcher_open_choice(profile_selected,s);return UI_ACTION_NONE;
            }
            return UI_ACTION_PROFILE_OPEN;
        }
        if(in(x,y,10,252,51,28)&&library_page){--library_page;diag_ui_open(page,s);}
        else if(in(x,y,65,252,51,28)&&library_page+1<library_pages){++library_page;diag_ui_open(page,s);}
        else if(in(x,y,120,252,52,28))osk_start(OSK_LIBRARY,library_query,page,s);
        else if(in(x,y,176,252,54,28)){library_manage=!library_manage;diag_ui_open(page,s);}
    } else if(page==UI_PROFILE_MANAGE){
        if(in(x,y,10,143,220,45)&&!s->profile_uploading)osk_start(OSK_RENAME,delete_target.name,page,s);
        else if(in(x,y,10,197,220,45)){delete_error=0;diag_ui_open(UI_PROFILE_REMOVE,s);}
    } else if(page==UI_PROFILE_REMOVE){
        if(in(x,y,10,236,106,39))diag_ui_open(UI_PROFILE_MANAGE,s);
        else if(in(x,y,124,236,106,39))return UI_ACTION_PROFILE_DELETE;
    } else if(page==UI_BRIGHTNESS){
        if(in(x,y,12,107,48,30))return UI_ACTION_BRIGHT_DOWN;
        if(in(x,y,180,107,48,30))return UI_ACTION_BRIGHT_UP;
        if(in(x,y,62,107,116,30))return UI_ACTION_BRIGHT_SLIDER;
    } else if(page==UI_POWER_SETTINGS){
        for(unsigned i=0;i<3u;++i){
            if(in(x,y,15,99+53*i,46,27))return (ui_action_t)(UI_ACTION_DIM_PREV+i);
            if(in(x,y,178,99+53*i,47,27))return (ui_action_t)(UI_ACTION_DIM_NEXT+i);
        }
    } else if(page==UI_SETTINGS) {
        if(menu_row(x,y,0))diag_ui_open(UI_APPEARANCE,s);
        else if(menu_row(x,y,1))diag_ui_open(UI_POWER_MENU,s);
        else if(menu_row(x,y,2))diag_ui_open(UI_CONNECTIONS,s);
        else if(menu_row(x,y,3))diag_ui_open(UI_MENU_MORE,s);

    } else if(page==UI_POWER_MENU){
        if(in(x,y,10,79,220,41)){power_return=UI_POWER_MENU;diag_ui_open(UI_POWER,s);}
        else if(in(x,y,10,124,220,41))diag_ui_open(UI_POWER_SETTINGS,s);
        else if(in(x,y,10,169,220,41)&&s->cpu.available)return UI_ACTION_CPU_TOGGLE;
        else if(in(x,y,10,214,220,41))return UI_ACTION_POLICY_SLEEP;
    } else if(page==UI_CONNECTIONS){
        if(in(x,y,10,79,220,51)){bt_page=0;bt_saved=false;bt_forget_confirm=false;diag_ui_open(UI_BLUETOOTH,s);}
        else if(in(x,y,10,136,220,51))diag_ui_open(UI_WIFI_INFO,s);
        else if(in(x,y,10,193,220,51)){system_return=UI_CONNECTIONS;diag_ui_open(UI_SYSTEM,s);}
    } else if(page==UI_WIFI_INFO){
        if(in(x,y,10,79,220,45)&&s->wifi_saved&&!s->wireless.studio_owner)return (wifi_lan_active(s)||wifi_joining(s))?UI_ACTION_LAN_STOP:UI_ACTION_LAN_START;
        if(in(x,y,10,153,220,45))return UI_ACTION_UPDATE_ARM;
        if(in(x,y,10,250,220,29)&&s->wifi_saved&&!s->wireless.studio_owner){
            if(wifi_forget_confirm){wifi_forget_confirm=false;return UI_ACTION_WIFI_FORGET;}
            wifi_forget_confirm=true;wifi_info_draw(s);
        }
    } else if(page==UI_UPDATE){
        if(in(x,y,10,250,220,29)&&!s->update_installing){
            if(s->update_state==PR_UPDATE_READY&&s->update_power)return UI_ACTION_UPDATE_INSTALL;
            if(s->update_connecting||(s->update_state>=PR_UPDATE_ARMED&&s->update_state<=PR_UPDATE_READY))return UI_ACTION_UPDATE_CANCEL;
            if(update_ready_power(s))return UI_ACTION_UPDATE_ARM;
        }
    } else if(page==UI_MENU_MORE){
        if(in(x,y,10,72,220,27))diag_ui_open(UI_BUTTON_MAP,s);
        else if(in(x,y,10,101,220,27))diag_ui_open(UI_STORAGE,s);
        else if(in(x,y,10,130,220,27))diag_ui_open(UI_USB,s);
        else if(in(x,y,10,159,220,27)){system_return=UI_MENU_MORE;diag_ui_open(UI_SYSTEM,s);}
        else if(in(x,y,10,188,220,27))return UI_ACTION_UPDATE_ARM;
        else if(in(x,y,10,217,220,27))diag_ui_open(UI_PREF_RESET,s);
        else if(in(x,y,10,246,220,27))diag_ui_open(UI_DIAGNOSTICS,s);
    } else if(page==UI_DIAGNOSTICS) {
        if(in(x,y,10,79,220,30))diag_ui_open(UI_DISPLAY,s);
        else if(in(x,y,10,112,220,30))diag_ui_open(UI_TOUCH,s);
        else if(in(x,y,10,145,220,30))diag_ui_open(UI_MATRIX,s);
        else if(in(x,y,10,178,220,30)){power_return=UI_DIAGNOSTICS;diag_ui_open(UI_POWER,s);}
        else if(in(x,y,10,211,220,30)){ir_return=UI_DIAGNOSTICS;diag_ui_open(UI_IR,s);}
        else if(in(x,y,10,244,220,30))diag_ui_open(UI_WIRELESS,s);
    } else if(page==UI_PROFILE) {
        if(in(x,y,0,24,40,45)){diag_ui_open(UI_HOME,s);return UI_ACTION_NONE;}
        if(in(x,y,184,29,46,31)&&profile_valid(s)){profile_all=!profile_all;profile_category=PDP_GROUP_ALL;profile_page=0;command_query[0]=0;diag_ui_profile_refresh(s,false);return UI_ACTION_NONE;}
        if(!profile_valid(s)||s->profile_uploading)return UI_ACTION_NONE;
        if(s->profile->kind&&in(x,y,10,251,220,27))return UI_ACTION_ACTIVITY_RUN;
        if(s->activity_running)return UI_ACTION_NONE;
        if(profile_all&&y>=79&&y<105){
            if(in(x,y,186,79,44,26)){osk_start(OSK_COMMANDS,command_query,page,s);return UI_ACTION_NONE;}
            for(unsigned i=0;i<PDP_GROUP_COUNT;++i)if(in(x,y,10+i*44,79,42,26)){profile_category=i;profile_page=0;diag_ui_profile_refresh(s,false);return UI_ACTION_NONE;}
        }
        for(unsigned i=0;i<profile_hit_count;++i){
            const profile_hit_t *h=&profile_hits[i];
            if(in(x,y,h->x,h->y,h->w,h->h)){profile_selected=h->index;return UI_ACTION_PROFILE_SEND;}
        }
    } else if(page==UI_IR){
        if(!s->rx_probe.active&&in(x,y,162,28,68,27))return UI_ACTION_IR_LOOP_VIEW;
        if(s->loop_view){
            if(s->rx_probe.active){
                if(in(x,y,10,251,220,27))return UI_ACTION_IR_PROBE_TOGGLE;
            }else if(s->loop.detail<PR_LOOP_FREQ_COUNT){
                if(in(x,y,10,251,220,27))return UI_ACTION_IR_LOOP_DETAIL;
            }else{
                if(in(x,y,10,251,107,27))return UI_ACTION_IR_LOOP_OPEN;
                if(in(x,y,123,251,107,27))return UI_ACTION_IR_LOOP_COVER;
                if(in(x,y,12,92,216,132)){
                    unsigned i=(y-92u)/22u;
                    if(s->loop.result[0][i].bursts||s->loop.result[1][i].bursts)return UI_ACTION_IR_LOOP_DETAIL;
                }
            }
            return UI_ACTION_NONE;
        }
        if(in(x,y,10,251,130,27))return UI_ACTION_IR_PROBE_TOGGLE;
        if(s->rx_probe.count&&(in(x,y,145,251,85,27)||in(x,y,12,95,216,38)))return UI_ACTION_RAW_DETAIL;
    } else if(page==UI_USB){
        if(in(x,y,10,185,220,40))return UI_ACTION_USB_MODE;
        if(s->studio_code_valid&&in(x,y,10,246,220,30))return UI_ACTION_STUDIO_REPLAY;
    }
    else if(page==UI_SYSTEM){
        if(in(x,y,10,250,220,29))return UI_ACTION_TOUCH_RETRY;
        
    }else if(page==UI_BLUETOOTH){
        const prb_link_t *l=&s->wireless;unsigned a=l->detail.auth;if(l->studio_owner)return UI_ACTION_NONE;
        if(a==1||a==2){
            if(in(x,y,10,245,106,24)){bt_value=0;return UI_ACTION_BT_STOP;}
            if(a==1&&in(x,y,124,245,106,24)){bt_value=1;return UI_ACTION_BT_AUTH;}
        }else if(a==3){
            for(unsigned i=0;i<12;i++)if(in(x,y,10+(i%3)*74,104+(i/3)*35,70,31)){
                if(i==9){if(bt_digits){bt_digits--;bt_value/=10;}}
                else if(i==11){if(bt_digits==6)return UI_ACTION_BT_AUTH;}
                else if(bt_digits<6){bt_value=bt_value*10+(i<9?i+1:0);bt_digits++;}
                bluetooth_draw(s);break;
            }
        }else if(bt_saved){
            if(l->bond_busy){if(in(x,y,10,245,106,24))return UI_ACTION_BT_STOP;return UI_ACTION_NONE;}
            if(bt_forget_confirm){
                if(in(x,y,10,245,106,24)){bt_forget_confirm=false;bluetooth_draw(s);}
                else if(in(x,y,124,245,106,24)&&bt_bond_selected<l->bond_count){
                    bt_forget_confirm=false;bt_selected=bt_bond_selected;bt_bond_selected=255;return UI_ACTION_BT_FORGET;
                }
                return UI_ACTION_NONE;
            }
            if(in(x,y,10,79,106,24)){bt_saved=false;bluetooth_draw(s);return UI_ACTION_NONE;}
            if(in(x,y,124,79,106,24)){bt_bond_selected=255;bt_bond_page=0;return UI_ACTION_BT_SAVED;}
            if(in(x,y,153,125,77,21)&&l->bond_count>3){bt_bond_page=(bt_bond_page+1)%((l->bond_count+2)/3);bluetooth_draw(s);return UI_ACTION_NONE;}
            if(l->bond_valid){
                for(unsigned i=0;i<3;i++)if(in(x,y,10,146+i*32,220,30)){
                    unsigned idx=bt_bond_page*3u+i;if(idx<l->bond_count){bt_bond_selected=(uint8_t)idx;bluetooth_draw(s);}return UI_ACTION_NONE;
                }
                if(bt_bond_selected<l->bond_count){
                    if(in(x,y,10,245,106,24)){bt_selected=bt_bond_selected;bt_saved=false;return UI_ACTION_BT_RECONNECT;}
                    if(in(x,y,124,245,106,24)){bt_forget_confirm=true;bluetooth_draw(s);return UI_ACTION_NONE;}
                }
            }
        }else{
            bool idle=l->remote.ble==PRB_OFF||l->remote.ble==PRB_DONE||l->remote.ble==PRB_ERROR;
            if((idle||l->remote.ble==PRB_ON)&&in(x,y,153,104,77,21)){
                bt_saved=true;bt_bond_selected=255;bt_bond_page=0;bt_forget_confirm=false;return UI_ACTION_BT_SAVED;
            }
            if(idle&&in(x,y,10,79,106,24)){bt_page=0;return UI_ACTION_BT_SCAN;}
            if(idle&&in(x,y,124,79,106,24))return UI_ACTION_BT_ADV;
            if(idle)for(unsigned i=0;i<3;i++)if(in(x,y,10,146+i*32,220,30)){
                unsigned idx=bt_page*3u+i;if(idx<l->peer_loaded&&l->peers[idx].connectable){bt_selected=idx;return UI_ACTION_BT_PAIR;}
            }
            if(in(x,y,10,245,106,24))return UI_ACTION_BT_STOP;
            if(in(x,y,124,245,106,24)&&l->peer_loaded>3){bt_page=(bt_page+1)%((l->peer_loaded+2)/3);bluetooth_draw(s);}
        }
    }else if(page==UI_WIRELESS){
        if(in(x,y,10,200,106,24))return UI_ACTION_BRIDGE_LINK;
        if(s->wireless.sleeping&&in(x,y,124,200,106,24))return UI_ACTION_BRIDGE_SLEEP;
        if(!s->wireless.online||s->wireless.sleeping||s->wireless.closing||s->wireless.close_requested)return UI_ACTION_NONE;
        if(in(x,y,124,200,106,24))return UI_ACTION_BRIDGE_POWER;
        if(s->wireless.remote.power!=PRB_ACTIVE)return UI_ACTION_NONE;
        if(in(x,y,10,227,106,24))return UI_ACTION_BRIDGE_WIFI;
        if(in(x,y,124,227,106,24))return UI_ACTION_BRIDGE_BLE;
        if(in(x,y,10,254,106,24))return UI_ACTION_BRIDGE_ADV;
        if(in(x,y,124,254,106,24))return UI_ACTION_BRIDGE_RGB;
    }
    else if(page==UI_DISPLAY){
        if(in(x,y,10,83,220,44))diag_ui_open(UI_COLOR,s);
        else if(in(x,y,10,132,220,39)){brightness_return=UI_DISPLAY;diag_ui_open(UI_BRIGHTNESS,s);}
        else if(in(x,y,10,179,220,44))return UI_ACTION_DISPLAY_BUS_TOGGLE;
    }else if(page==UI_APPEARANCE){
        if(in(x,y,10,79,220,32))diag_ui_open(UI_THEME,s);
        else if(in(x,y,10,115,220,32))diag_ui_open(UI_WALLPAPER,s);
        else if(in(x,y,10,151,220,32)){brightness_return=UI_APPEARANCE;diag_ui_open(UI_BRIGHTNESS,s);}
        else if(in(x,y,10,187,220,32))return UI_ACTION_BOOT_TOGGLE;
        else if(in(x,y,10,223,220,32))return UI_ACTION_REPLAY_SPLASH;
    }else if(page==UI_WALLPAPER){
        if(in(x,y,10,255,70,24)&&wall_page){--wall_page;diag_ui_open(page,s);}
        else if(in(x,y,160,255,70,24)&&!wall_page){++wall_page;diag_ui_open(page,s);}
        else if(!s->wallpaper_uploading)for(unsigned i=0;i<5;++i){
            unsigned index=wall_page*5+i,slot=index?index-1:PR_WALL_NONE;
            if(index<=PR_WALL_COUNT&&in(x,y,10,79+29*i,220,27)&&(!index||pr_wall_present(s->wallpapers,slot))){
                wall_selected=slot;return UI_ACTION_WALL_SELECT;
            }
        }
    }else if(page==UI_THEME){
        for(unsigned i=0;i<PR_THEME_COUNT;++i)if(in(x,y,10,79u+43u*i,220,39)){theme_selected=i;return UI_ACTION_THEME_SELECT;}
    }else if(page==UI_PREF_RESET){
        if(in(x,y,10,245,106,24))diag_ui_open(UI_MENU_MORE,s);
        else if(in(x,y,124,245,106,24))return UI_ACTION_PREF_DEFAULTS;
    }else if(page==UI_BUTTON_MAP){
        if(!profile_valid(s)&&in(x,y,10,83,220,44))return UI_ACTION_NONE;
        else if(profile_valid(s)&&in(x,y,10,255,70,24)&&mapping_page){--mapping_page;diag_ui_open(page,s);}
        else if(profile_valid(s)&&in(x,y,160,255,70,24)&&mapping_page<2){++mapping_page;diag_ui_open(page,s);}
    }else if(page==UI_POWER){
        if(in(x,y,10,204,220,24))return UI_ACTION_CONFIRM_BATTERY;
        if(in(x,y,10,230,220,31))diag_ui_open(UI_BATTERY_CAL,s);
    }else if(page==UI_BATTERY_CAL){
        if(in(x,y,10,219,220,25))return UI_ACTION_BAT_CAL_RESET;
        int change=0;
        if(in(x,y,10,157,106,24))change=-10;
        else if(in(x,y,124,157,106,24))change=10;
        else if(in(x,y,10,188,106,24))change=-50;
        else if(in(x,y,124,188,106,24))change=50;
        if(change){cal_meter_mv=cal_clamp((int)cal_meter_mv+change);battery_cal_data(&s->battery);}
    }
    return UI_ACTION_NONE;
}
/* Native-resolution artwork in the APP image; no new flash partition,
 * no framebuffer, no extra asset upload. Existing RGB565 tiles are reused
 * and only the mark region is repainted during the reveal. */
static void boot_art_frame(unsigned phase){
    const uint16_t bg=RGB(16,18,22),halo=RGB(65,49,111),edge=RGB(143,119,246);
    const uint16_t low=RGB(124,99,235),high=RGB(231,224,255);
    const unsigned d=PR_BOOT_DIM,rows=(unsigned)(sizeof pixels/sizeof pixels[0])/PR_BOOT_DIM;
    unsigned opacity=phase>=5u?15u:phase*3u;
    unsigned ring_opacity=phase>=5u?15u:phase*3u;
    for(unsigned y=0;y<d;y+=rows){
        unsigned h=d-y<rows?d-y:rows;
        for(unsigned j=0;j<h;++j){
            uint16_t mark_color=mix(high,low,(y+j)*15u/(d-1u));
            for(unsigned x=0;x<d;++x){
                unsigned i=(y+j)*d+x;
                uint16_t c=mix(bg,halo,(alpha_at(boot_halo,i)*ring_opacity+7u)/15u);
                c=mix(c,edge,(alpha_at(boot_ring,i)*ring_opacity+7u)/15u);
                pixels[j*d+x]=mix(c,mark_color,(alpha_at(boot_mark,i)*opacity+7u)/15u);
            }
        }
        display_pixels((LCD_WIDTH-d)/2,31+y,d,h,pixels);
    }
}
void diag_ui_splash(void) {
    /* Graphite & Iris is the device identity, independent of launcher theme.
       The animation is a short cosmetic reveal, not a readiness meter. */
    const uint16_t bg=RGB(16,18,22),fg=RGB(245,244,251),muted=RGB(164,160,183),iris=RGB(174,151,251);
    display_fill(0,0,LCD_WIDTH,LCD_HEIGHT,bg);
    centered(120,181,&font_brand,"PicoRem",fg,bg);
    centered(120,226,&font_small,"UNIVERSAL REMOTE",muted,bg);
    display_fill(104,250,32,2,iris);
    centered(120,285,&font_small,"Darkone Customs",muted,bg);
    for(unsigned phase=1;phase<=5u;++phase){boot_art_frame(phase);display_flush();sleep_ms(36);}
    sleep_ms(120);
}
