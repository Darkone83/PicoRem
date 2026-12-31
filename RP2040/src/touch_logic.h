#ifndef PR_TOUCH_LOGIC_H
#define PR_TOUCH_LOGIC_H
#include <stdbool.h>
#include <stdint.h>
#include <stddef.h>

typedef struct {
    uint16_t x, y;
    uint8_t count, pressure;
} touch_sample_t;

typedef struct {
    bool swap_xy, mirror_x, mirror_y;
} touch_transform_t;

typedef enum {
    TOUCH_IO_ERROR=-2, TOUCH_BAD_FRAME=-1, TOUCH_NONE=0, TOUCH_POINT=1, TOUCH_RELEASE=2
} touch_result_t;

// CST328 first-contact report (D000..D006), as documented in V2.2 datasheet.
touch_result_t touch_decode_cst328(const uint8_t *frame, size_t length,
                                   touch_sample_t *sample);
// CST3530 V2 report: 32 bytes, little-endian checksum, status, count,
// then five bytes per key/contact. The first active contact is selected.
touch_result_t touch_decode_cst3530(const uint8_t *frame, size_t length,
                                   touch_sample_t *sample);
/* The calibrated default is mirrored on both axes (MADCTL 0xC0).
 * Flipping the display by 180 degrees reverses both touch axes too. */
static inline touch_transform_t pr_touch_orientation(bool rotated){
    return (touch_transform_t){.mirror_x=!rotated,.mirror_y=!rotated};
}
// Map native coordinates into portrait 240x320. Reject invalid readings;
// permit exactly the reported far endpoint and map it to the last pixel.
bool touch_map(touch_sample_t raw, touch_transform_t transform,
               uint16_t *x, uint16_t *y);
/* Deferred gesture classifier: movement cannot trigger a command on release. */
typedef struct {uint16_t x0,y0,x,y;bool active,moved,invalid;} pr_touch_gesture_t;
static inline void pr_gesture_begin(pr_touch_gesture_t *g,uint16_t x,uint16_t y){
    *g=(pr_touch_gesture_t){.x0=x,.y0=y,.x=x,.y=y,.active=true};
}
static inline void pr_gesture_move(pr_touch_gesture_t *g,uint16_t x,uint16_t y,bool valid){
    if(!valid){g->invalid=true;return;}
    g->x=x;g->y=y;
    int dx=(int)x-g->x0,dy=(int)y-g->y0;
    if(dx>14||dx< -14||dy>14||dy< -14)g->moved=true;
}
/* Result: -1 cancelled, 0 tap, 1/2 swipe left/right. */
static inline int pr_gesture_result(const pr_touch_gesture_t *g){
    if(!g->active||g->invalid)return -1;
    int dx=(int)g->x-g->x0,dy=(int)g->y-g->y0;
    unsigned ax=(unsigned)(dx<0?-dx:dx),ay=(unsigned)(dy<0?-dy:dy);
    if(ax>=42u&&ax>=ay+20u)return dx<0?1:2;
    return g->moved?-1:0;
}
static inline int pr_library_gesture_result(const pr_touch_gesture_t *g){
    int r=pr_gesture_result(g);
    if(r>=0||!g->active||g->invalid)return r;
    int dx=(int)g->x-g->x0,dy=(int)g->y-g->y0;
    unsigned ax=(unsigned)(dx<0?-dx:dx),ay=(unsigned)(dy<0?-dy:dy);
    return ay>=42u&&ay>=ax+20u?(dy<0?3:4):-1;
}
static inline bool pr_touch_release(touch_result_t r,uint32_t elapsed,unsigned empty,bool irq_high){
    return r==TOUCH_RELEASE||(r==TOUCH_NONE&&elapsed>=80u&&empty>=2u&&irq_high);
}
/* The ordinary light-sleep guard still requires INT to be high. After
 * a hardware reset an explicit release or sustained empty reports can
 * establish an idle controller even if its IRQ line is stuck low.
 * Bad frames and bus errors never count as a release. */
static inline bool pr_touch_guard_released(touch_result_t r,uint32_t elapsed,
        unsigned empty,bool irq_high,bool after_reset){
    if(r==TOUCH_RELEASE)return irq_high||after_reset;
    if(r!=TOUCH_NONE||elapsed<140u)return false;
    return irq_high||(after_reset&&empty>=3u);
}
/* If reset-idle reports proved the interrupt stuck low, allow a cautious
 * poll-only release. Do not relax normal IRQ-based or explicit releases.
 * Four empty reports over 160 ms avoid treating sparse held reports as UP. */
static inline bool pr_touch_release_recovered(touch_result_t r,uint32_t elapsed,
        unsigned empty,bool irq_high,bool poll_only){
    return pr_touch_release(r,elapsed,empty,irq_high)||
        (poll_only&&r==TOUCH_NONE&&elapsed>=160u&&empty>=4u);
}
/* Confirmed reset-idle means the first real contact can be accepted even
 * with a low INT. Silence by itself is never evidence of touch failure. */
static inline bool pr_touch_poll_only_after_idle(bool reset_guard,bool irq_high){
    return reset_guard&&!irq_high;
}
/* At most three recovery attempts per dormant wake. Safe I2C, coordinated
 * hardware reset, then safe I2C again. The caller performs these only
 * while no other command or peripheral transaction is active. */
typedef struct {unsigned remaining;uint32_t due;bool armed;} pr_touch_recovery_t;
static inline void pr_touch_recovery_arm(pr_touch_recovery_t *r,uint32_t now){
    *r=(pr_touch_recovery_t){.remaining=3u,.due=now+250u,.armed=true};
}
static inline bool pr_touch_recovery_due(const pr_touch_recovery_t *r,uint32_t now){
    return r->remaining&&(int32_t)(now-r->due)>=0;
}
static inline bool pr_touch_recovery_full_reset(const pr_touch_recovery_t *r){
    return r->armed&&r->remaining==2u;
}
static inline bool pr_touch_recovery_exhausted(const pr_touch_recovery_t *r){
    return r->armed&&!r->remaining;
}
/* Outside the post-dormant recovery window, maintain the established
 * ordinary I/O-error handling. Malformed reports count during recovery. */
static inline bool pr_touch_failure_counted(touch_result_t r,bool wake_armed){
    return r==TOUCH_IO_ERROR||(wake_armed&&r==TOUCH_BAD_FRAME);
}
static inline void pr_touch_recovery_attempted(pr_touch_recovery_t *r,uint32_t now){
    if(r->remaining){--r->remaining;r->due=now+(250u<<(3u-r->remaining));}
}
#endif
