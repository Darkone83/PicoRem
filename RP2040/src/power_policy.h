#ifndef PR_POWER_POLICY_H
#define PR_POWER_POLICY_H
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
typedef struct {
    uint8_t brightness; /* 10..100, zero reserved for screen off */
    /* Historical PRM1/PWR1 field order is retained for Studio and saved
       settings: dim_s=idle, sleep_s=light sleep, idle_s=deep sleep.
       All thresholds are seconds since last local activity; zero disables. */
    uint32_t dim_s,sleep_s,idle_s;
} pr_power_policy_t;
typedef enum {
    PR_POWER_ACTIVE=0,PR_POWER_IDLE=1,PR_POWER_LIGHT_SLEEP=2,PR_POWER_DEEP_SLEEP=3
} pr_screen_stage_t;
static inline const char *pr_power_state_text(pr_screen_stage_t stage){
    switch(stage){
        case PR_POWER_ACTIVE:return "Active";
        case PR_POWER_IDLE:return "Idle";
        case PR_POWER_LIGHT_SLEEP:return "Light sleep";
        case PR_POWER_DEEP_SLEEP:return "Deep sleep";
        default:return "Unknown";
    }
}
static inline bool pr_power_panel_awake(pr_screen_stage_t stage){return stage<PR_POWER_LIGHT_SLEEP;}
static inline bool pr_power_touch_enabled(pr_screen_stage_t stage){return stage!=PR_POWER_DEEP_SLEEP;}
static inline bool pr_power_deep_due(const pr_power_policy_t *p,uint32_t elapsed_ms){
    return p->idle_s&&elapsed_ms/1000u>=p->idle_s;
}
static inline pr_power_policy_t pr_policy_default(void){
    return (pr_power_policy_t){.brightness=60,.dim_s=30,.sleep_s=60,.idle_s=300};
}
static inline bool pr_policy_valid(const pr_power_policy_t *p){
    if(p->brightness<10||p->brightness>100)return false;
    const uint32_t v[]={p->dim_s,p->sleep_s,p->idle_s};uint32_t prev=0;
    for(unsigned i=0;i<3;++i)if(v[i]){
        if(v[i]>86400u||v[i]<prev)return false;
        prev=v[i];
    }
    return true;
}
static inline bool pr_policy_equal(const pr_power_policy_t *a,const pr_power_policy_t *b){
    return a->brightness==b->brightness&&a->dim_s==b->dim_s&&a->sleep_s==b->sleep_s&&a->idle_s==b->idle_s;
}
static inline pr_screen_stage_t pr_policy_stage(const pr_power_policy_t *p,uint32_t elapsed_ms,bool hold_awake){
    if(hold_awake)return PR_POWER_ACTIVE;
    uint32_t t=elapsed_ms/1000u;
    if(p->idle_s&&t>=p->idle_s)return PR_POWER_DEEP_SLEEP;
    if(p->sleep_s&&t>=p->sleep_s)return PR_POWER_LIGHT_SLEEP;
    if(p->dim_s&&t>=p->dim_s)return PR_POWER_IDLE;
    return PR_POWER_ACTIVE;
}
static inline unsigned pr_policy_level(const pr_power_policy_t *p,pr_screen_stage_t stage){
    if(stage>=PR_POWER_LIGHT_SLEEP)return 0;
    if(stage==PR_POWER_IDLE)return (p->brightness+3u)/4u;
    return p->brightness;
}
static inline uint32_t pr_policy_cycle_direction(uint32_t current,bool forward){
    static const uint32_t v[]={0,5,10,15,30,60,120,300,600,1800,3600,86400};
    if(forward){
        for(unsigned i=0;i<sizeof v/sizeof v[0];++i)if(v[i]>current)return v[i];
        return 0;
    }
    for(unsigned i=sizeof v/sizeof v[0];i>0;--i)if(v[i-1]<current)return v[i-1];
    return v[sizeof v/sizeof v[0]-1];
}
/* Device UI keeps enabled thresholds nondecreasing by cycling through valid choices. */
static inline bool pr_policy_step(pr_power_policy_t *p,unsigned field,bool forward){
    if(field>2)return false;
    pr_power_policy_t candidate=*p;
    uint32_t *v=field==0?&candidate.dim_s:field==1?&candidate.sleep_s:&candidate.idle_s;
    for(unsigned n=0;n<13;++n){
        *v=pr_policy_cycle_direction(*v,forward);
        if(pr_policy_valid(&candidate)){*p=candidate;return true;}
    }
    return false;
}
static inline bool pr_policy_next(pr_power_policy_t *p,unsigned field){
    return pr_policy_step(p,field,true);
}
static inline unsigned pr_brightness_step(unsigned level,bool up){
    if(level<10)level=10;
    if(level>100)level=100;
    return up?(level>=90?100:level+10):(level<=20?10:level-10);
}
/* Map the full slider track to the valid brightness range. */
#define PR_BRIGHT_X0 66u
#define PR_BRIGHT_X1 174u
static inline unsigned pr_brightness_from_x(unsigned x){
    if(x<=PR_BRIGHT_X0)return 10;
    if(x>=PR_BRIGHT_X1)return 100;
    return 10u+((x-PR_BRIGHT_X0)*90u+(PR_BRIGHT_X1-PR_BRIGHT_X0)/2u)/(PR_BRIGHT_X1-PR_BRIGHT_X0);
}
#endif
