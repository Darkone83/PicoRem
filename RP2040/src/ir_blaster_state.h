#ifndef PR_IR_BLASTER_STATE_H
#define PR_IR_BLASTER_STATE_H
#include <stdbool.h>
#include <stdint.h>
typedef enum {PR_BLASTER_READY,PR_BLASTER_RUNNING,PR_BLASTER_DONE,PR_BLASTER_STOPPED,PR_BLASTER_ERROR,PR_BLASTER_BUSY} pr_blaster_status_t;
typedef struct {
    bool eu;
    pr_blaster_status_t status;
    uint16_t processed,sent,skipped;
    uint32_t next_at;
} pr_blaster_t;
static inline unsigned pr_blaster_count(const pr_blaster_t *b){return b->eu?122u:135u;}
static inline bool pr_blaster_running(const pr_blaster_t *b){return b->status==PR_BLASTER_RUNNING;}
static inline void pr_blaster_region(pr_blaster_t *b,bool eu){if(!pr_blaster_running(b))*b=(pr_blaster_t){.eu=eu};}
static inline void pr_blaster_start(pr_blaster_t *b,uint32_t now){
    if(!pr_blaster_running(b))*b=(pr_blaster_t){.eu=b->eu,.status=PR_BLASTER_RUNNING,.next_at=now};
}
static inline void pr_blaster_stop(pr_blaster_t *b){if(pr_blaster_running(b))b->status=PR_BLASTER_STOPPED;}
/* Enter the service page in Ready state, preserving the region and
 * never arming the transmitter. Any previous run is discarded. */
static inline void pr_blaster_prepare(pr_blaster_t *b){*b=(pr_blaster_t){.eu=b->eu};}
#endif
