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
#endif
