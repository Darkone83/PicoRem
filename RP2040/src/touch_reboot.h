#ifndef PR_TOUCH_REBOOT_H
#define PR_TOUCH_REBOOT_H
#include <stdbool.h>
#include <stdint.h>
/* Watchdog scratch 0/1 are project-owned, separate from the updater and
 * ROM reboot protocol in scratch 4..7. Two words reject unrelated values.
 * Pending -> locked at boot. Only a genuine accepted touch unlocks it;
 * INFO or an idle report cannot cause a repeated reboot loop. */
#define PR_TOUCH_REBOOT_PENDING UINT32_C(0x50525452)
#define PR_TOUCH_REBOOT_LOCKED  UINT32_C(0x5052544c)
static inline bool pr_touch_reboot_marked(uint32_t a,uint32_t b){
    return (a==PR_TOUCH_REBOOT_PENDING||a==PR_TOUCH_REBOOT_LOCKED)&&b==~a;
}
static inline bool pr_touch_reboot_pending(uint32_t a,uint32_t b){
    return a==PR_TOUCH_REBOOT_PENDING&&pr_touch_reboot_marked(a,b);
}
static inline void pr_touch_reboot_write(volatile uint32_t *scratch,uint32_t marker){
    scratch[1]=0;scratch[0]=marker;scratch[1]=marker?~marker:0;
}
typedef enum {PR_TOUCH_FALLBACK_BLOCKED,PR_TOUCH_FALLBACK_WAIT,PR_TOUCH_FALLBACK_RESET} pr_touch_fallback_t;
/* Decisions only after a failed initial validation and exhausted recovery.
 * Pending/locked is persistent, while the physical wake and safe service
 * state are runtime conditions. */
static inline pr_touch_fallback_t pr_touch_fallback_decide(bool physical_wake,bool locked,bool quiet_active){
    if(!physical_wake||locked)return PR_TOUCH_FALLBACK_BLOCKED;
    return quiet_active?PR_TOUCH_FALLBACK_RESET:PR_TOUCH_FALLBACK_WAIT;
}
#endif
