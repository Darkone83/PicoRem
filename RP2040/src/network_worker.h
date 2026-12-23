#ifndef PR_NETWORK_WORKER_H
#define PR_NETWORK_WORKER_H
/* Included in main.c after the application state. Core 0 retains policy,
 * display, input, IR, USB, files, and OTA. Core 1 alone owns UART and HTTP
 * framing. A short mutex lease transfers the bridge protocol state to
 * existing Core 0 policy code; no display, flash or blocking I/O in leases.
 * HTTP application requests use a single, generation-bound mailbox. */
#if defined(PICO_RP2040) && PICO_RP2040
static mutex_t net_mutex;
static prb_link_t net_link;
#include "network_mailbox.h"
static pr_web_t net_web;
static pr_net_mailbox_t net_mailbox;
static pr_web_status_t net_status;
static volatile uint32_t net_epoch;
static volatile bool net_ready;
static bool net_started,net_wanted,net_fast,net_reset_web,net_measure,net_pause,net_dirty,net_local_flash;
static uint32_t net_gap_last,net_gap_max,net_gap_slow;
static bool net_gap_seen;
static uint32_t net_stack[2048] __attribute__((aligned(8)));

static void pr_net_signal(void){++net_epoch;__sev();}
static bool pr_net_defer(const pr_web_t *w){
    return pr_mailbox_enqueue(&net_mailbox,w);
}
/* A live listener always gets serviced. The UART protocol already serializes
 * commands via pending/queued_op; unrelated radio intents must not gate TCP.
 * Only explicit listener shutdown, baud handshakes and flash quiescence
 * suspend this pump. */
static void pr_net_http_step(uint32_t now){
    if(net_reset_web||!net_link.enabled||prb_baud_busy(&net_link)){
        pr_web_finish(&net_web,now,PR_WEB_END_LINK);net_link.tcp_reply_ready=false;return;
    }
    (void)pr_mailbox_deliver(&net_mailbox,&net_web,now);
    if(!net_pause){
        net_status.now=now;
        pr_web_service(&net_web,&net_link,now,&net_status);
    }
}
static void pr_net_worker(void){
    multicore_lockout_victim_init();
    __dmb();net_ready=true;__sev();
    for(;;){
        mutex_enter_blocking(&net_mutex);
        uint32_t now=to_ms_since_boot(get_absolute_time());
        if(net_measure&&net_gap_seen){
            uint32_t gap=now-net_gap_last;
            if(gap>net_gap_max)net_gap_max=gap;
            if(gap>50u)++net_gap_slow;
        }
        net_gap_seen=net_measure;net_gap_last=now;
        net_dirty|=prb_hw_service_ex(&net_link,now,net_wanted,net_fast,net_pause);
        pr_net_http_step(now);
        if(net_link.enabled&&net_link.pending)prb_hw_tx_service(&net_link,now);
        bool active=net_link.enabled;
        bool work=net_link.pending||net_link.queued_op||net_link.close_requested||
            prb_baud_busy(&net_link)||net_web.id||net_link.modem_tcp_hint;
        uint32_t epoch=net_epoch;
        mutex_exit(&net_mutex);
        /* Sleep between bounded service deadlines, instead of burning
         * Core 1 cycles. UART IRQ still drains the hardware FIFO. */
        if(active)sleep_us(pr_net_wait_us(work));
        else while(net_epoch==epoch)__wfe();
    }
}
static void pr_net_start(void){
    mutex_init(&net_mutex);
    multicore_launch_core1_with_stack(pr_net_worker,net_stack,sizeof net_stack);
    while(!net_ready)__wfe();
    __dmb();net_started=true;
}
static void pr_net_begin(void){
    if(!net_started)return;
    mutex_enter_blocking(&net_mutex);
    state.wireless=net_link;
    web_service=(pr_web_view_t){.id=net_web.id,.reply_n=net_web.reply_n,.last_bytes=net_web.last_bytes,
        .end_reason=net_web.end_reason,.completed=net_web.completed,.failed=net_web.failed,
        .busy_replies=net_web.busy_replies,.last_elapsed_ms=net_web.last_elapsed_ms,
        .last_request_ms=net_web.last_request_ms,.last_send_ms=net_web.last_send_ms};
    lan_service_max_gap=net_gap_max;lan_service_slow_gaps=net_gap_slow;
    if(net_dirty){status_dirty=true;net_dirty=false;}
}
static void pr_net_end(void){
    if(!net_started)return;
    bool opened=!net_link.enabled&&state.wireless.enabled;
    net_link=state.wireless;
    if(opened)net_wanted=true;
    if(opened)pr_net_signal();
    mutex_exit(&net_mutex);
}
static void pr_net_refresh(void){
    if(!net_started)return;
    pr_net_begin();mutex_exit(&net_mutex);
}
static void pr_net_publish(bool wanted,bool fast,bool reset,bool measure,const pr_web_status_t *s){
    net_wanted=wanted;net_fast=fast;net_reset_web=reset;net_measure=measure;
    net_status=*s;
    net_status.rpc=NULL;net_status.diagnostics=NULL;net_status.storage=NULL;net_status.update=NULL;net_status.update_job=NULL;
    net_status.defer=pr_net_defer;
}
static void pr_net_application(const pr_web_status_t *status){
    mutex_enter_blocking(&net_mutex);
    if(net_reset_web||!pr_mailbox_claim(&net_mailbox,&net_web)){mutex_exit(&net_mutex);return;}
    mutex_exit(&net_mutex);
    /* All mutation/flash/USB-related and live diagnostics endpoints execute
     * here, with the network mutex released. OTA/storage may lock out Core 1. */
    pr_web_status_t current=*status;
    current.now=to_ms_since_boot(get_absolute_time());
    pr_web_route(&net_mailbox.request,&current);
    mutex_enter_blocking(&net_mutex);
    pr_mailbox_complete(&net_mailbox);pr_net_signal();
    mutex_exit(&net_mutex);
}
/* Local settings writes can wait. Reserve a quiet transport window under
 * the same mutex that schedules traffic so a new request cannot race
 * the autosave into the long emergency flash drain. */
static bool pr_net_local_flash_begin(void){
    if(!net_started)return true;
    mutex_enter_blocking(&net_mutex);
    if(!net_link.enabled&&!net_web.id&&net_mailbox.phase!=NET_RUNNING)net_mailbox.phase=NET_EMPTY;
    bool ready=!net_pause&&!net_link.pending&&!net_link.queued_op&&
        !prb_baud_busy(&net_link)&&!net_web.id&&!net_link.modem_tcp_hint&&
        net_mailbox.phase==NET_EMPTY;
    if(ready)net_pause=net_local_flash=true;
    mutex_exit(&net_mutex);return ready;
}
static void pr_net_local_flash_end(void){
    if(!net_started)return;
    mutex_enter_blocking(&net_mutex);
    net_local_flash=net_pause=false;pr_net_signal();
    mutex_exit(&net_mutex);
}
/* Stop scheduling new UART work and drain any in-flight frame before XIP
 * is disabled. The mutex is acquired before lockout, so neither core can
 * be suspended while owning a resource needed by the flash writer.
 * A stuck bridge has a bounded drain; UART recovery handles any lost ACK. */
uint32_t pr_flash_guard_begin(void){
    display_flush(); /* Finish queued LCD work before XIP is disabled. */
    if(net_started){
        mutex_enter_blocking(&net_mutex);net_pause=true;mutex_exit(&net_mutex);
        uint32_t start=to_ms_since_boot(get_absolute_time());
        for(;;){
            mutex_enter_blocking(&net_mutex);
            if((!net_link.pending&&!prb_baud_busy(&net_link))||
               (uint32_t)(to_ms_since_boot(get_absolute_time())-start)>=6200u)break;
            mutex_exit(&net_mutex);sleep_us(200);
        }
        multicore_lockout_start_blocking();
    }
    return save_and_disable_interrupts();
}
void pr_flash_guard_end(uint32_t irq){
    restore_interrupts(irq);
    if(net_started){
        multicore_lockout_end_blocking();net_pause=net_local_flash;
        mutex_exit(&net_mutex);
    }
}
static bool pr_net_dormant_begin(void){
    if(net_started){
        mutex_enter_blocking(&net_mutex);
        if(net_link.enabled||net_wanted||net_web.id||net_mailbox.phase==NET_RUNNING){
            mutex_exit(&net_mutex);return false;
        }
        /* A disconnected generation may leave an undeliverable queued or
         * completed reply. Never replay it and never let it veto sleep. */
        net_mailbox.phase=NET_EMPTY;
        multicore_lockout_start_blocking();
    }
    return true;
}
static void pr_net_dormant_end(void){
    if(net_started){multicore_lockout_end_blocking();mutex_exit(&net_mutex);}
}
#else
static inline bool pr_net_local_flash_begin(void){return true;}
static inline void pr_net_local_flash_end(void){}
static inline void pr_net_begin(void){}
static inline void pr_net_end(void){}
static inline void pr_net_refresh(void){}
static inline void pr_net_start(void){}
static inline bool pr_net_dormant_begin(void){return true;}
static inline void pr_net_dormant_end(void){}
#endif
/* GCC scope cleanup guarantees early returns release the short policy lease. */
typedef unsigned pr_net_lease_t;
static inline pr_net_lease_t pr_net_acquire(void){pr_net_begin();return 1;}
static inline void pr_net_release(pr_net_lease_t *lease){if(*lease)pr_net_end();}
#define PR_NET_LEASE pr_net_lease_t lease __attribute__((cleanup(pr_net_release)))=pr_net_acquire()
#endif
