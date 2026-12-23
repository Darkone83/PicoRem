#ifndef PR_PDP4_INPUT_H
#define PR_PDP4_INPUT_H
#include "pdp4_render.h"
/* One contact owns exactly one widget. No pointers into mutable profile
 * storage survive a contact. Movement-driven steps are discrete commands;
 * only a held repeat button requests native IR repeat frames. */
typedef struct {
    uint8_t record[PDP4_WIDGET_BYTES];
    int hit;
    uint16_t x0,y0,anchor_x,anchor_y;
    uint32_t down_ms,due;
    uint8_t pending_command,pending_dir,pending_steps;
    bool active,has_widget,invalid,consumed,held,swiped,step_started;
} pdp4_input_t;
typedef struct {uint8_t command;bool repeat;} pdp4_input_event_t;
/* At most two earned steps are retained while the finger is down.
 * One is emitted at a time; release can retain only one final step. */
#define PDP4_PAD_MAX_PENDING 2u
static inline pdp4_input_event_t pdp4_no_event(void){return (pdp4_input_event_t){PDP_NO_KEY,false};}
static inline unsigned pdp4_abs(int v){return (unsigned)(v<0?-v:v);}
static inline int pdp4_direction(int dx,int dy,unsigned threshold){
    unsigned ax=pdp4_abs(dx),ay=pdp4_abs(dy);
    if(ax>=threshold&&ax>ay)return dx<0?PDP4_G_LEFT:PDP4_G_RIGHT;
    if(ay>=threshold&&ay>ax)return dy<0?PDP4_G_UP:PDP4_G_DOWN;
    return -1;
}
static inline void pdp4_input_begin(pdp4_input_t *g,int hit,const uint8_t *w,unsigned x,unsigned y,uint32_t now){
    *g=(pdp4_input_t){.hit=hit,.x0=x,.y0=y,.anchor_x=x,.anchor_y=y,.down_ms=now,.due=now+230u,.pending_command=PDP_NO_KEY,.pending_dir=PDP_NO_KEY,.active=true,.has_widget=w!=NULL};
    if(w)memcpy(g->record,w,PDP4_WIDGET_BYTES);
}
static inline void pdp4_input_cancel(pdp4_input_t *g){g->invalid=true;g->active=false;}
static inline bool pdp4_input_inside(const pdp4_input_t *g,int hit){return hit==g->hit;}
static inline bool pdp4_input_is_pad(const pdp4_input_t *g){
    return g->has_widget&&g->record[0]==PDP4_TOUCHPAD;
}
/* A pad captures only the contact which STARTED on it. Its finger may
 * leave the drawn rectangle, even crossing the protected footer, without
 * changing the gesture owner. Other controls keep strict hit cancellation. */
static inline void pdp4_pad_track(pdp4_input_t *g,unsigned x,unsigned y){
    const uint8_t *w=g->record;
    int dx=(int)x-g->x0,dy=(int)y-g->y0;
    if(pdp4_abs(dx)>=w[26]||pdp4_abs(dy)>=w[26])g->swiped=true;
    if(!(w[1]&PDP4_REPEAT))return;
    unsigned step=g->step_started?w[27]:w[26];
    int ax=(int)x-g->anchor_x,ay=(int)y-g->anchor_y;
    int dir=pdp4_direction(ax,ay,step);
    if(dir<0)return;
    /* The synchronous transmitter can leave a large jump between samples.
     * Count complete threshold-sized steps in that jump, but keep only a
     * tiny amount of earned movement. Never generate timing-based holds.
     * Use the current sample as anchor, so a definite reversal is not
     * delayed by the previous direction's leftover fractional distance. */
    unsigned distance=(dir==PDP4_G_UP||dir==PDP4_G_DOWN)?pdp4_abs(ay):pdp4_abs(ax);
    unsigned earned=1u;
    if(w[27]&&distance>step)earned+=(distance-step)/w[27];
    g->anchor_x=x;g->anchor_y=y;g->step_started=true;g->swiped=true;
    if(g->pending_dir!=(uint8_t)dir)g->pending_steps=0;
    g->pending_dir=(uint8_t)dir;g->pending_command=w[20+dir];
    if(g->pending_command==PDP_NO_KEY){g->pending_steps=0;return;}
    unsigned pending=(unsigned)g->pending_steps+earned;
    g->pending_steps=(uint8_t)(pending>PDP4_PAD_MAX_PENDING?PDP4_PAD_MAX_PENDING:pending);
}
static inline pdp4_input_event_t pdp4_pad_take(pdp4_input_t *g){
    if(!g->pending_steps||g->pending_command==PDP_NO_KEY)return pdp4_no_event();
    uint8_t cmd=g->pending_command;
    if(!--g->pending_steps)g->pending_command=PDP_NO_KEY;
    g->consumed=true;
    return (pdp4_input_event_t){cmd,false};
}
/* ready means no pending command, physical input, radio route or sequence.
 * Returning an event consumes one movement step or hold interval. */
static inline pdp4_input_event_t pdp4_input_move(pdp4_input_t *g,int hit,unsigned x,unsigned y,uint32_t now,bool ready){
    pdp4_input_event_t none=pdp4_no_event();
    if(!g->active||g->invalid)return none;
    if(!pdp4_input_inside(g,hit)&&!pdp4_input_is_pad(g)){g->invalid=true;return none;}
    if(!g->has_widget)return none;
    const uint8_t *w=g->record;
    int dx=(int)x-g->x0,dy=(int)y-g->y0;
    if(w[0]!=PDP4_TOUCHPAD){
        if(pdp4_abs(dx)>14u||pdp4_abs(dy)>14u){g->invalid=true;return none;}
        if(w[0]==PDP4_BUTTON&&(w[1]&PDP4_REPEAT)&&ready&&(int32_t)(now-g->due)>=0){
            pdp4_input_event_t event={(uint8_t)prm_get16(w+6),g->held};
            g->held=true;g->consumed=true;g->due=now+80u;return event;
        }
        return none;
    }
    if(!pdp4_input_inside(g,hit))g->swiped=true;
    pdp4_pad_track(g,x,y);
    return (w[1]&PDP4_REPEAT)&&ready?pdp4_pad_take(g):none;
}
static inline pdp4_input_event_t pdp4_input_release(pdp4_input_t *g,int hit,unsigned x,unsigned y,uint32_t now){
    pdp4_input_event_t none=pdp4_no_event();
    if(!g->active||g->invalid||!g->has_widget||(!pdp4_input_inside(g,hit)&&!pdp4_input_is_pad(g)))return none;
    const uint8_t *w=g->record;
    int dx=(int)x-g->x0,dy=(int)y-g->y0;
    if(w[0]==PDP4_BUTTON){
        if(g->consumed||pdp4_abs(dx)>14u||pdp4_abs(dy)>14u)return none;
        return (pdp4_input_event_t){(uint8_t)prm_get16(w+6),false};
    }
    if(w[0]!=PDP4_TOUCHPAD)return none;
    if(w[1]&PDP4_REPEAT){
        /* A fast flick may finish while the previous command is in flight.
         * Preserve at most one final discrete step, including release
         * before the next ready sample. Never replay a consumed step. */
        pdp4_pad_track(g,x,y);
        if(g->pending_steps){
            pdp4_input_event_t final=pdp4_pad_take(g);
            g->pending_steps=0;g->pending_command=PDP_NO_KEY;
            return final;
        }
        if(g->step_started||g->consumed)return none;
    }else{
        int dir=pdp4_direction(dx,dy,w[26]);
        if(dir>=0)return (pdp4_input_event_t){w[20+dir],false};
    }
    if(!pdp4_input_inside(g,hit)||g->swiped||pdp4_abs(dx)>=w[26]||pdp4_abs(dy)>=w[26])return none;
    unsigned i=(uint32_t)(now-g->down_ms)>=prm_get16(w+28)?PDP4_G_LONG:PDP4_G_TAP;
    return (pdp4_input_event_t){w[20+i],false};
}
#endif
