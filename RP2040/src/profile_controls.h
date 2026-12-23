#ifndef PR_PROFILE_CONTROLS_H
#define PR_PROFILE_CONTROLS_H
#include "profile_logic.h"

typedef enum {PDP_NAV_UP,PDP_NAV_LEFT,PDP_NAV_OK,PDP_NAV_RIGHT,PDP_NAV_DOWN,PDP_NAV_COUNT} pdp_nav_t;
typedef struct {
    uint8_t nav[PDP_NAV_COUNT], items[PDP_MAX_COMMANDS], layout_pos[PDP_MAX_COMMANDS];
    unsigned count,mapped_count;
    bool has_nav;
} pdp_control_plan_t;

/* Use the actual assignments instead of guessing from a command's name. */
static inline bool pdp_key_mapped(const pdp_view_t *v,unsigned index){
    for(unsigned k=0;k<PDP_KEY_COUNT;++k)if(v->keys[k]==index)return true;
    return false;
}
static inline void pdp_normalize_label(const char *label,char out[PDP_LABEL_BYTES]){
    unsigned n=0;
    for(;*label&&n+1<PDP_LABEL_BYTES;++label){
        char c=*label;
        if(c>='A'&&c<='Z')c=(char)(c+('a'-'A'));
        if((c>='a'&&c<='z')||(c>='0'&&c<='9'))out[n++]=c;
    }
    out[n]=0;
}
static inline int pdp_nav_role(const char *label){
    char n[PDP_LABEL_BYTES];pdp_normalize_label(label,n);
    static const char *const aliases[PDP_NAV_COUNT][10]={
        {"up","arrowup","uparrow","cursorup","navup","navigationup","directionup","dpadup","keyup",NULL},
        {"left","arrowleft","leftarrow","cursorleft","navleft","navigationleft","directionleft","dpadleft","keyleft",NULL},
        {"ok","enter","select","confirm","cursorok","navok","dpadok","keyok","buttonok",NULL},
        {"right","arrowright","rightarrow","cursorright","navright","navigationright","directionright","dpadright","keyright",NULL},
        {"down","arrowdown","downarrow","cursordown","navdown","navigationdown","directiondown","dpaddown","keydown",NULL}
    };
    for(unsigned i=0;i<PDP_NAV_COUNT;++i)
        for(unsigned j=0;j<10&&aliases[i][j];++j)if(!strcmp(n,aliases[i][j]))return (int)i;
    return -1;
}
/* UI-only classification. It never changes command identity or dispatch. */
typedef enum {PDP_GROUP_ALL,PDP_GROUP_MEDIA,PDP_GROUP_INPUT,PDP_GROUP_OTHER,PDP_GROUP_COUNT} pdp_group_t;
static inline unsigned pdp_group(const char *label){
    char n[PDP_LABEL_BYTES];pdp_normalize_label(label,n);
    if(strstr(n,"input")||strstr(n,"source")||strstr(n,"hdmi")||strstr(n,"component")||strstr(n,"av1")||strstr(n,"av2"))return PDP_GROUP_INPUT;
    if(strstr(n,"play")||strstr(n,"pause")||strstr(n,"stop")||strstr(n,"rewind")||strstr(n,"forward")||strstr(n,"track")||strstr(n,"record")||strstr(n,"skip")||strstr(n,"vol")||strstr(n,"mute"))return PDP_GROUP_MEDIA;
    return PDP_GROUP_OTHER;
}
static inline unsigned pdp_filter(const pdp_view_t *v,unsigned group,uint8_t items[PDP_MAX_COMMANDS],unsigned count){
    if(!group)return count;
    unsigned out=0;
    for(unsigned i=0;i<count;++i)if(pdp_group(pdp_label(v,items[i]))==group)items[out++]=items[i];
    return out;
}
static inline unsigned pdp_touch_priority(const char *label){
    char n[PDP_LABEL_BYTES];pdp_normalize_label(label,n);
    static const char *const common[]={"mute","keymute","input","source","keyinput","keysource",
        "home","keyhome","menu","keymenu","settings","back","keyback","return","exit","keyexit",
        "guide","epg","info","keyinfo","play","pause","playpause","stop","rewind","fastforward"};
    for(unsigned i=0;i<sizeof common/sizeof common[0];++i)if(!strcmp(n,common[i]))return i;
    return 100u;
}
static inline void pdp_control_plan(const pdp_view_t *v,bool all,pdp_control_plan_t *p){
    memset(p,0,sizeof *p);memset(p->nav,PDP_NO_KEY,sizeof p->nav);
    if(!v||!v->blob||!v->count)return;
    if(v->custom&&!all){
        /* Activity touch layouts may include the same code as a hard key.
         * Explicit directional tiles form a D-pad without changing other
         * tile labels/order. Non-activity custom layouts retain old behavior. */
        if(v->kind){
            unsigned directions=0;
            for(unsigned n=0;n<PDP_NAV_COUNT;++n)if(v->nav[n]<v->count){
                for(unsigned j=0;j<v->layout_count;++j)if(pdp_layout_index(v,j)==v->nav[n]&&pdp_nav_role(pdp_layout_label(v,j))==(int)n){
                    p->nav[n]=v->nav[n];if(n!=PDP_NAV_OK)++directions;break;
                }
            }
            p->has_nav=directions>=2;
            if(!p->has_nav)memset(p->nav,PDP_NO_KEY,sizeof p->nav);
        }
        for(unsigned j=0;j<v->layout_count;++j){
            unsigned index=pdp_layout_index(v,j);int role=pdp_nav_role(pdp_layout_label(v,j));
            if(p->has_nav&&role>=0&&p->nav[role]==index)continue;
            p->layout_pos[p->count]=(uint8_t)j;p->items[p->count++]=(uint8_t)index;
        }
        return;
    }
    bool eligible[PDP_MAX_COMMANDS]={0};unsigned role_hits[PDP_NAV_COUNT]={0};
    for(unsigned i=0;i<v->count;++i){
        bool mapped=pdp_key_mapped(v,i);if(mapped)++p->mapped_count;
        eligible[i]=all||!mapped;
        if(!all&&eligible[i]){
            int role=pdp_nav_role(pdp_label(v,i));
            if(!v->version2&&role>=0){++role_hits[role];p->nav[role]=(uint8_t)i;}
        }
    }
    if(v->version2&&!all)for(unsigned j=0;j<PDP_NAV_COUNT;++j){
        unsigned idx=v->nav[j];if(idx<v->count&&eligible[idx]){role_hits[j]=1;p->nav[j]=(uint8_t)idx;}
    }
    unsigned nav_count=0;
    for(unsigned i=0;i<PDP_NAV_COUNT;++i){
        if(role_hits[i]!=1)p->nav[i]=PDP_NO_KEY;
        else if(i!=PDP_NAV_OK)++nav_count;
    }
    /* No made-up directional commands; a single direction is just a tile. */
    p->has_nav=!all&&nav_count>=2;
    if(!p->has_nav)memset(p->nav,PDP_NO_KEY,sizeof p->nav);
    for(unsigned i=0;i<v->count;++i)if(eligible[i]){
        bool on_nav=false;
        for(unsigned j=0;j<PDP_NAV_COUNT;++j)if(p->nav[j]==i)on_nav=true;
        if(!on_nav)p->items[p->count++]=(uint8_t)i;
    }
    if(!all){
        // Stable insertion sort: common non-key commands first; unknown labels
        // retain catalog order, and every eligible code remains accessible.
        for(unsigned i=1;i<p->count;++i){
            uint8_t item=p->items[i];unsigned priority=pdp_touch_priority(pdp_label(v,item)),j=i;
            while(j&&pdp_touch_priority(pdp_label(v,p->items[j-1]))>priority){
                p->items[j]=p->items[j-1];--j;
            }
            p->items[j]=item;
        }
    }
}
#endif
