#ifndef PR_ACTIVITY_ENGINE_H
#define PR_ACTIVITY_ENGINE_H
#include "profile_logic.h"
/* The current screen/profile is NOT the powered-equipment session.
 * Only completed explicit startup sets active. No inferred toggle state.
 * Tags are opt-in, shared-equipment retention hints for discrete power steps. */
typedef struct{
    uint8_t active,source,target,step;
    uint32_t active_generation,source_generation,target_generation,due;
    bool running,stopping,explicit_end,failed;
} pr_activity_t;
static inline void pr_activity_init(pr_activity_t *a){*a=(pr_activity_t){.active=PDP_NO_KEY,.source=PDP_NO_KEY,.target=PDP_NO_KEY};}
static inline const pdp_view_t *pr_activity_view(const pdp_directory_t *d,unsigned slot,uint32_t gen){
    return slot<d->capacity&&d->entries[slot].used&&d->entries[slot].generation==gen?&d->entries[slot].view:NULL;
}
static inline void pr_activity_cancel(pr_activity_t *a){pr_activity_init(a);a->failed=true;}
static inline void pr_activity_phase(pr_activity_t *a,const pdp_directory_t *d,uint32_t now){
    const pdp_view_t *v=pr_activity_view(d,a->stopping?a->source:a->target,a->stopping?a->source_generation:a->target_generation);
    a->step=0;a->due=now;
    if(v&&(a->stopping?v->stop_count:v->seq_count))a->due+=prm_get16(pdp_step(v,a->stopping,0)+1);
}
static inline bool pr_activity_begin(pr_activity_t *a,const pdp_directory_t *d,unsigned slot,bool end,uint32_t now){
    if(a->running||slot>=d->capacity||!d->entries[slot].used||!d->entries[slot].view.kind)return false;
    const pdp_view_t *old=pr_activity_view(d,a->active,a->active_generation);
    if(end&&(!old||a->active!=slot))return false;
    if(!end&&old&&a->active==slot)return false;
    a->source=old?a->active:PDP_NO_KEY;a->source_generation=old?a->active_generation:0;
    a->target=end?PDP_NO_KEY:(uint8_t)slot;a->target_generation=end?0:d->entries[slot].generation;
    a->active=PDP_NO_KEY;a->explicit_end=end;a->stopping=old!=NULL;a->running=true;a->failed=false;
    pr_activity_phase(a,d,now);return true;
}
static inline bool pr_activity_skip(const pr_activity_t *a,const pdp_directory_t *d,const pdp_view_t *v){
    const uint8_t *tag=pdp_step_tag(v,a->stopping,a->step);
    if(!pdp_tag_present(tag)||a->explicit_end)return false;
    const pdp_view_t *other=pr_activity_view(d,a->stopping?a->target:a->source,a->stopping?a->target_generation:a->source_generation);
    /* A retention tag must be present in both start AND end of both
       activities. Otherwise it is not safe to omit either command. */
    return other&&pdp_has_tag(v,!a->stopping,tag)&&pdp_has_tag(other,false,tag)&&pdp_has_tag(other,true,tag);
}
static inline bool pr_activity_next(pr_activity_t *a,const pdp_directory_t *d,uint32_t now,const pdp_view_t **v,unsigned *index){
    while(a->running){
        *v=pr_activity_view(d,a->stopping?a->source:a->target,a->stopping?a->source_generation:a->target_generation);
        if(!*v){pr_activity_cancel(a);return false;}
        unsigned count=a->stopping?(*v)->stop_count:(*v)->seq_count;
        if(a->step>=count){
            if(a->stopping&&!a->explicit_end){a->stopping=false;pr_activity_phase(a,d,now);continue;}
            a->running=false;a->failed=false;a->active=a->explicit_end?PDP_NO_KEY:a->target;a->active_generation=a->target_generation;return false;
        }
        if((int32_t)(now-a->due)<0)return false;
        if(pr_activity_skip(a,d,*v)){
            ++a->step;if(a->step<count)a->due=now+prm_get16(pdp_step(*v,a->stopping,a->step)+1);
            continue;
        }
        *index=pdp_step(*v,a->stopping,a->step)[0];return true;
    }
    return false;
}
static inline void pr_activity_complete_step(pr_activity_t *a,const pdp_view_t *v,uint32_t now,bool success){
    if(!success){pr_activity_cancel(a);return;}
    ++a->step;
    if(a->step<(a->stopping?v->stop_count:v->seq_count))a->due=now+prm_get16(pdp_step(v,a->stopping,a->step)+1);
}
#endif
