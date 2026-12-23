#ifndef PR_CONTROL_MACRO_H
#define PR_CONTROL_MACRO_H
#include "profile_logic.h"
typedef struct { bool active; uint8_t index,step; uint32_t due; } pr_macro_t;
static inline void pr_macro_cancel(pr_macro_t *m){memset(m,0,sizeof *m);}
static inline bool pr_macro_next(pr_macro_t *m,const pdp_view_t *v,unsigned index,uint32_t now,unsigned *child){
    const uint8_t *p;size_t n;
    if(pdp_route(v,index,&p,&n)!=PDP_ROUTE_MACRO||!n||n%3u||n/3u>PDP_MACRO_MAX_STEPS)return false;
    if(!m->active){*m=(pr_macro_t){.active=true,.index=(uint8_t)index,.due=now+prm_get16(p+1)};}
    if(m->index!=index||m->step>=n/3u||(int32_t)(now-m->due)<0)return false;
    *child=p[3u*m->step];return true;
}
static inline ir_status_t pr_macro_result(pr_macro_t *m,const pdp_view_t *v,uint32_t now,ir_status_t result){
    if(result==IR_TX_COOLDOWN)return result;
    if(result!=IR_REPLAY_SENT){pr_macro_cancel(m);return result;}
    const uint8_t *p;size_t n;
    if(!m->active||pdp_route(v,m->index,&p,&n)!=PDP_ROUTE_MACRO){pr_macro_cancel(m);return IR_TX_ERROR;}
    if(++m->step>=n/3u){pr_macro_cancel(m);return IR_REPLAY_SENT;}
    m->due=now+prm_get16(p+3u*m->step+1u);return IR_TX_COOLDOWN;
}
#endif
