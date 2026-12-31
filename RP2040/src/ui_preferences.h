#ifndef PR_UI_PREFERENCES_H
#define PR_UI_PREFERENCES_H
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include "wallpaper_format.h"
#include "battery.h"

typedef enum {
    PR_THEME_GRAPHITE, PR_THEME_VIOLET, PR_THEME_AMBER, PR_THEME_DAYLIGHT,
    PR_THEME_COUNT
} pr_theme_t;
typedef struct {
    uint8_t theme,wallpaper;
    bool startup_animation;
    bool display_rotated; /* 180 degrees relative to the original portrait orientation */
    bool battery_fitted;
    bool cpu_fixed; /* false: adaptive clock; true: boot frequency */
    bool active_known; /* an explicit selection (including no active device) */
    uint8_t active_id[16];
    uint16_t battery_gain_permille; /* board voltage calibration; zero = nominal */
} pr_ui_preferences_t;
static inline pr_ui_preferences_t pr_ui_defaults(void){
    /* Prototype already has a confirmed fitted cell. Fitted is an explicit
     * user setting, not a hardware detection claim. */
    return (pr_ui_preferences_t){.theme=PR_THEME_GRAPHITE,.wallpaper=PR_WALL_NONE,.startup_animation=true,.battery_fitted=true};
}
static inline bool pr_ui_valid(const pr_ui_preferences_t *p){return battery_gain_valid(p->battery_gain_permille)&&p->theme<PR_THEME_COUNT&&(p->wallpaper==PR_WALL_NONE||p->wallpaper<PR_WALL_COUNT);}
static inline bool pr_ui_equal(const pr_ui_preferences_t *a,const pr_ui_preferences_t *b){
    return a->battery_gain_permille==b->battery_gain_permille&&a->theme==b->theme&&a->wallpaper==b->wallpaper&&a->startup_animation==b->startup_animation&&a->display_rotated==b->display_rotated&&a->battery_fitted==b->battery_fitted&&a->cpu_fixed==b->cpu_fixed&&a->active_known==b->active_known&&(!a->active_known||!memcmp(a->active_id,b->active_id,16));
}
static inline const char *pr_theme_name(unsigned theme){
    static const char *const names[PR_THEME_COUNT]={"Graphite","Violet","Amber","Daylight"};
    return names[theme<PR_THEME_COUNT?theme:0];
}
#endif
