#include <stdio.h>
#include <inttypes.h>
#include "pico/stdlib.h"
#include "hardware/flash.h"
#include "hardware/sync.h"
#include "hardware/structs/adc.h"
#include "hardware/structs/io_bank0.h"
#include "hardware/structs/pads_bank0.h"
#include "hardware/structs/sio.h"
#include "hardware/structs/usb.h"
#include "hardware/regs/io_bank0.h"
#include "hardware/regs/pads_bank0.h"
#include "hardware/regs/adc.h"
#include "hardware/resets.h"
#include "flash_layout.h"
#include "display.h"
#include "touch.h"
#include "diag_ui.h"
#include "ir_hw.h"
#include "ir_blaster.h"
#include "ir_rx_irq.h"
#include "prm_usb.h"
#include "profile_storage.h"
#include "pdp4_layout.h"
#include "pdp4_input.h"
#include "key_repeat.h"
#include "bridge_hw.h"
#include "web_service.h"
#include "lan_session.h"
#include "update_flash.h"
#include "bridge_bonds.h"
#include "command_route.h"
#include "activity_engine.h"
#include "control_macro.h"
static pr_macro_t control_macro;
static pr_route_t radio_route;
static pr_wifi_session_t wifi_session,wifi_candidate;
static uint32_t radio_lease;
static bool radio_lease_valid;
static pr_activity_t activity={.active=PDP_NO_KEY,.source=PDP_NO_KEY,.target=PDP_NO_KEY};
#if defined(PICO_RP2040) && PICO_RP2040
#include "pico/multicore.h"
#include "pico/mutex.h"
typedef struct {
    uint16_t id,reply_n,last_bytes;
    uint8_t end_reason;
    uint32_t completed,failed,busy_replies,last_elapsed_ms,last_request_ms,last_send_ms;
} pr_web_view_t;
static pr_web_view_t web_service;
#else
static pr_web_t web_service;
#endif
static uint32_t lan_service_max_gap,lan_service_slow_gaps;
#if !defined(PICO_RP2040) || !PICO_RP2040
static uint32_t lan_service_last;
static bool lan_service_seen;
#endif
static pr_lan_t lan_session;
static pr_update_t fw_update;
static pr_update_job_t fw_job;
static bool wifi_verified,wifi_candidate_acked,fw_install_pending;
static uint8_t wifi_candidate_seq;
static uint32_t fw_install_at;
static uint32_t lan_access_key;
static bool update_connecting,update_owned_lan;
static prm_parser_t lan_parser;
#include "power_storage.h"
#include "runtime_clock.h"
#include "battery_sampler.h"
#include "wallpaper_storage.h"
#include "pico/stdio.h"
#include "usb_log.h"

bool pr_usb_text_mode=false;
static prm_parser_t studio_parser;
static ir_code_t studio_code;
static pdp_store_t profile_store;
static pdp_upload_t profile_upload;
static pr_power_store_t power_store;
static pr_wall_directory_t wall_store;
static pr_wall_upload_t wall_upload;
static uint32_t last_input;
static bool manual_sleep,remote_control;
static bool deep_draining,dormant_fault;
static uint32_t deep_retry_at,lan_last_use,lan_observed_completed,lan_observed_failed;
static uint32_t touch_poll_irq;
static bool touch_result_pending;
static touch_sample_t touch_cached;
static touch_result_t touch_cached_result;
static uint32_t touch_cached_irq,touch_poll_epoch,touch_cached_epoch;
static uint16_t route_inhibit;
static bool route_enabled_before=true;
static bool settings_save_pending;
static uint32_t settings_save_due,last_user_input,last_usb_activity;
static bool usb_activity_seen;
static pr_key_repeat_t key_repeat;

static uint8_t jedec[3];
static uint32_t physical_bytes;
// Physical touch alignment for the confirmed V2 module and rotated LCD.
static diag_state_t state={
    .transform={.swap_xy=false,.mirror_x=true,.mirror_y=true},
    .battery={.confirmed=true},.activity_active_slot=PDP_NO_KEY
};
static bool status_dirty=true, contact_blocked, brightness_drag, storage_dragging;
static uint16_t storage_drag_y;
static uint32_t storage_drag_at;
static bool dormant_touch_guard;
static uint32_t dormant_touch_at;
static uint32_t last_contact, last_log;
static pr_touch_gesture_t control_gesture;
static pdp4_input_t layout_contact;
static uint32_t gesture_crc,gesture_generation,gesture_epoch,gesture_directory;
static ui_page_t gesture_page;
static unsigned touch_empty_reports;
static uint32_t ui_epoch;
static unsigned consecutive_io_errors;
static battery_filter_t power_filter;
static ir_hw_state_t ir_hardware;
static uint32_t ui_loop_max_us,ui_loop_over_25ms;
static uint32_t rx_last_draw;
static void rx_stop(void);
static void rx_start(void);
static void rx_update(uint32_t now);

#include "network_worker.h"

static void probe_flash(void) {
    uint8_t tx[4]={0x9F,0,0,0}, rx[4]={0};
    // Boot flash probe runs before RX IRQ capture starts; prevent flash-resident IRQ execution.
    uint32_t irq=save_and_disable_interrupts();
    flash_do_cmd(tx,rx,sizeof tx);
    restore_interrupts(irq);
    jedec[0]=rx[1]; jedec[1]=rx[2]; jedec[2]=rx[3];
    physical_bytes=pr_jedec_capacity(jedec[0],jedec[1],jedec[2]);
}
static void report(void) {
    printf("\nPicoRem RC2 r0.20.2 / dual-core TCP bridge / Studio LAN / diagnostics / SDK 2.3.1 standard Pico\n");
    printf("Modem shutdown retries=%lu unconfirmed=%lu\n",(unsigned long)prb_shutdown_retries,(unsigned long)prb_shutdown_unconfirmed);
    printf("JEDEC: %02X %02X %02X; capacity: %" PRIu32 " bytes\n",(unsigned)jedec[0],(unsigned)jedec[1],(unsigned)jedec[2],physical_bytes);
    printf("Expected W25Q128 (16 MiB): %s\n",jedec[0]==0xEF && jedec[1]==0x40 && physical_bytes==PR_FLASH_BYTES?"MATCH":"CHECK DEVICE");
    for (unsigned i=0;i<PR_PARTITION_COUNT;i++) {
        const struct pr_partition *p=&pr_partitions[i];
        printf("%-7s 0x%06" PRIX32 "..0x%06" PRIX32 " %s\n",p->name,p->offset,p->offset+p->size-1,pr_partition_range(i,0,p->size,physical_bytes)?"fits":"not accessible");
    }
    printf("CST3530 probe 0x58: %s; IRQ edges=%" PRIu32 "; errors=%" PRIu32 "\n",
           state.touch_ready?"OK":"NO RESPONSE",touch_irq_count(),state.errors);
    touch_bus_report();
    printf("Display SPI=%u Hz (%s); touch I2C=%u Hz\n",display_bus_hz(),display_safe_bus()?"compatibility":"fast",touch_bus_hz());
    printf("Mapping swap=%u mirror_x=%u mirror_y=%u\n",
           (unsigned)state.transform.swap_xy,(unsigned)state.transform.mirror_x,
           (unsigned)state.transform.mirror_y);
    printf("KEY raw=%04X held=%04X tested=%04X released=%04X passed=%u/15\n",
           (unsigned)state.keys.raw,(unsigned)state.keys.stable,
           (unsigned)state.keys.tested,(unsigned)state.keys.released,key_passed(&state.keys));
    printf("POWER VBUS_N=%u CHRG_N=%u STDBY_N=%u; ADC %s raw=%u filtered=%u mV; cell %s; %s\n",
           (unsigned)!(state.battery.raw_pins&PR_POWER_USB),
           (unsigned)!(state.battery.raw_pins&PR_POWER_CHRG),
           (unsigned)!(state.battery.raw_pins&PR_POWER_STDBY),
           state.battery.adc_ok?"OK":"ERROR",(unsigned)state.battery.raw,
           (unsigned)state.battery.mv,state.battery.confirmed?"confirmed":"unconfirmed",
           battery_charge_text(&state.battery));
    printf("CPU: %lu kHz / %lu kHz | scaling %s | power state %s | low entries %lu\n",(unsigned long)(state.cpu.current_hz/1000u),(unsigned long)(state.cpu.boot_hz/1000u),state.cpu.available?(state.prefs.cpu_fixed?"fixed":"auto"):"unavailable",pr_power_state_text(state.screen_stage),(unsigned long)state.cpu.low_entries);
    printf("IR PIO completions %lu, legacy %lu, timeouts %lu; LCD DMA %lu transfers, %lu errors\n",(unsigned long)ir_hardware.async_frames,(unsigned long)ir_hardware.fallback_frames,(unsigned long)ir_hardware.timeouts,(unsigned long)display_dma_transfers(),(unsigned long)display_dma_errors());
    printf("Application loop max %lu us / over 25 ms %lu\n",(unsigned long)ui_loop_max_us,(unsigned long)ui_loop_over_25ms);
    printf("Dormant: %lu returns; last wake %s; status %u (%s)\n",(unsigned long)state.dormant.entries,pr_dormant_wake_text(state.dormant.last_wake),(unsigned)state.dormant.status,pr_dormant_status_text(state.dormant.status));
    const prb_link_t *link=&state.wireless;
    printf("LAN: baud=%lu TCP RTT last/avg/max=%lu/%lu/%lu ms; frame CRC=%lu format=%lu gap=%lu; timeouts=%lu\n",
        (unsigned long)prb_current_baud(link),(unsigned long)link->tcp_last_ms,
        (unsigned long)((link->tcp_avg_q8+128u)/256u),(unsigned long)link->tcp_max_ms,
        (unsigned long)link->frame_crc_errors,(unsigned long)link->frame_format_errors,
        (unsigned long)link->frame_gap_resets,(unsigned long)link->link_timeouts);
    printf("HTTP: completed=%lu failed=%lu last=%lu ms request=%lu ms send=%lu ms bytes=%u outcome=%u; max service gap=%lu ms\n",
        (unsigned long)web_service.completed,(unsigned long)web_service.failed,
        (unsigned long)web_service.last_elapsed_ms,(unsigned long)web_service.last_request_ms,
        (unsigned long)web_service.last_send_ms,web_service.last_bytes,web_service.end_reason,(unsigned long)lan_service_max_gap);
    printf("USB SOF=%s effective=%s\n",state.battery.usb_sof_active?"active":"idle",battery_usb_present(&state.battery)?"present":"not confirmed");
    if(battery_estimate_valid(&state.battery)) printf("Estimated battery: %u%%\n",(unsigned)state.battery.level);
    printf("IR IRQ phase=%u rise=%lu fall=%lu events=%lu\n",(unsigned)state.rx_probe.phase,
        (unsigned long)state.rx_probe.rise,(unsigned long)state.rx_probe.fall,(unsigned long)state.rx_probe.count);
    if(profile_store.view.count)printf("Profile: %s, %u commands, %s\n",profile_store.view.name,(unsigned)profile_store.view.count,profile_store.persistent?"flash":"RAM");
    printf("n=IR screen; l/q=arm or stop IRQ capture; *=dump events; e=replay last Studio code\n");
    printf("i=info m=home g=menu j=diagnostics k=key test d=color bars u=touch test\n"
           "v=power page f=toggle fitted cell c=clear touch r=reset key coverage p=splash t=touch retry a=I2C scan h/b=backlight x/y=mirror s=swap\n");
}
static uint32_t now_ms(void) {
    return to_ms_since_boot(get_absolute_time());
}
/* ADC3 is dedicated to the battery divider. Use the SDK register definitions
 * rather than adding a new hardware_adc link target; CMake stays unchanged. */
static pr_adc_batch_t adc_batch;
static bool adc_active,adc_converting;
static uint32_t adc_deadline;
static void power_adc_start(void){
    adc_batch.count=0;adc_active=true;adc_converting=false;
    adc_hw->cs=ADC_CS_EN_BITS|(3u<<ADC_CS_AINSEL_LSB);
    adc_deadline=time_us_32()+2000u;
}
static bool power_adc_finish(bool valid){
    adc_hw->cs=3u<<ADC_CS_AINSEL_LSB;
    adc_active=false;adc_converting=false;
    battery_sample(&state.battery,&power_filter,valid,valid?adc_batch.sample[4]:0);
    return true;
}
static bool power_adc_service(void){
    if(!adc_active)return false;
    if(!(adc_hw->cs&ADC_CS_READY_BITS)){
        if((int32_t)(time_us_32()-adc_deadline)>=0)return power_adc_finish(false);
        return false;
    }
    if(adc_converting){
        if(adc_hw->cs&ADC_CS_ERR_BITS)return power_adc_finish(false);
        if(pr_adc_batch_feed(&adc_batch,(uint16_t)(adc_hw->result&ADC_RESULT_BITS)))
            return power_adc_finish(true);
    }
    adc_converting=true;hw_set_bits(&adc_hw->cs,ADC_CS_START_ONCE_BITS);
    adc_deadline=time_us_32()+2000u;
    return false;
}
static void power_hw_init(void) {
    const unsigned inputs[]={20,22,25};
    for(unsigned i=0;i<3;++i) {
        gpio_init(inputs[i]);
        gpio_set_dir(inputs[i],GPIO_IN);
        // PCB has external 10k/100k pull-ups; never drive charger or VBUS nets.
        gpio_disable_pulls(inputs[i]);
    }
    // VBUS_PRESENT_N is the isolated active-low detector; add a weak
    // internal pull-up as a fallback to the external PCB pull-up.
    gpio_pull_up(25);
    gpio_init(29);
    gpio_set_dir(29,GPIO_IN);
    gpio_set_function(29,GPIO_FUNC_NULL);
    gpio_disable_pulls(29);
    gpio_set_input_enabled(29,false);
    reset_block(RESETS_RESET_ADC_BITS);
    unreset_block_wait(RESETS_RESET_ADC_BITS);
    adc_hw->cs=3u<<ADC_CS_AINSEL_LSB;
}
static void power_read_pins(void) {
    uint8_t bits=0;
    if(!gpio_get(25)) bits|=PR_POWER_USB;
    if(!gpio_get(20)) bits|=PR_POWER_CHRG;
    if(!gpio_get(22)) bits|=PR_POWER_STDBY;
    battery_pins(&state.battery,&power_filter,bits);
    battery_usb_sof(&state.battery,&power_filter,(uint16_t)usb_hw->sof_rd,now_ms());
}
/* Boot, explicit battery refresh and dormant wake retain a fresh result.
 * A periodic batch already in progress is completed, not restarted mid-conversion. */
static void power_read_adc(void) {
    if(!adc_active)power_adc_start();
    while(adc_active){(void)power_adc_service();if(adc_active)sleep_us(20);}
}
static void settings_dirty(void);
static void toggle_cell(void) {
    state.battery.confirmed=!state.battery.confirmed;
    state.prefs.battery_fitted=state.battery.confirmed;
    settings_dirty();
    printf("Battery fitted confirmation: %s.\n",
           state.battery.confirmed?"YES":"UNKNOWN");
    diag_ui_power(&state);diag_ui_settings_refresh(&state);
}
/* A touch wake is consumed only if the panel was asleep. An idle/dim
 * screen handles the original tap; physical keys retain normal routing. */
static void power_cpu_set(bool reduced){
    if(ir_hardware.running||touch_poll_busy())return; /* PIO and I2C depend on clk_sys. */
    if(pr_cpu_hw_apply(&state.cpu,reduced)){
        touch_clock_changed();display_clock_changed();
        status_dirty=true;
    }
}
static pr_cpu_gate_t cpu_gate;
static void power_cpu_boost(void){cpu_gate.quiet=false;power_cpu_set(false);}
static bool power_wake(uint32_t now,bool redraw){
    power_cpu_boost();
    bool slept=state.screen_stage>=PR_POWER_LIGHT_SLEEP;
    /* Studio changes settings/files without lighting the display or
       resetting its inactivity timer. Explicit local input still wakes. */
    if(remote_control){
        if(!slept)display_brightness(pr_policy_level(&state.policy,state.screen_stage));
        return false;
    }
    last_input=now;manual_sleep=false;deep_draining=false;dormant_fault=false;deep_retry_at=0;
    if(slept){
        dormant_touch_guard=state.touch_ready;contact_blocked=state.touch_ready;
        display_sleep(false);
        dormant_touch_at=now_ms();
        state.screen_stage=PR_POWER_ACTIVE;
        if(redraw)diag_ui_open(diag_ui_page(),&state);
    }else state.screen_stage=PR_POWER_ACTIVE;
    if(slept)display_flush(); /* Restore page before illuminating it. */
    display_brightness(state.policy.brightness);
    if(slept)last_input=now_ms();
    return slept;
}
static bool studio_wireless;
static uint32_t studio_wireless_at;
static uint8_t bt_intent,bt_len,bt_data[8];
static bool bt_was_open;
static pr_bond_flow_t bt_bonds;
static bool power_hold(void){
    ui_page_t p=diag_ui_page();
    /* Only local interactive diagnostics/pairing hold the panel awake.
       Network, transfers, activities and OTA keep the MCU awake separately. */
    return state.rx_probe.active||pr_blaster_running(&state.blaster)||
        (p==UI_UPDATE&&(update_connecting||pr_update_active(&fw_update)||fw_install_pending))||
        (p==UI_BLUETOOTH&&state.wireless.enabled&&(bt_intent||bt_bonds.action||
            state.wireless.remote.ble==PRB_ADVERTISING||state.wireless.remote.ble==PRB_SCANNING||
            state.wireless.remote.ble==PRB_STARTING||state.wireless.remote.ble==PRB_CONNECTING));
}
/* Radio presence / USB SOF prevent dormant entry, but are not themselves
 * CPU work. Core 1 keeps the UART and listener alive at either sys divider. */
static bool power_work_busy_ex(uint32_t now,bool poll){
    const prb_link_t *l=&state.wireless;
    bool request=l->pending&&l->op!=PRB_STATUS&&l->op!=PRB_INFO&&l->op!=PRB_DETAIL&&(l->op!=PRB_TCP_IO||web_service.id);
    return ir_hardware.running||display_busy()||(poll&&(touch_poll_busy()||touch_result_pending))||update_connecting||fw_install_pending||pr_update_active(&fw_update)||
        pr_lan_busy(&lan_session)||web_service.id||request||l->queued_op||prb_baud_busy(l)||control_macro.active||radio_route.active||
        (usb_activity_seen&&(uint32_t)(now-last_usb_activity)<2000u)||
        studio_parser.used||studio_parser.deferred||studio_wireless||
        profile_upload.active||wall_upload.active||state.activity_running||
        state.rx_probe.active||key_repeat.count||key_repeat.inflight||
        state.down||(state.keys.raw&KEY_VALID_MASK)||(state.keys.stable&KEY_VALID_MASK)||power_hold();
}
static bool power_work_busy(uint32_t now){return power_work_busy_ex(now,true);}
static bool power_service_busy(uint32_t now){
    return power_work_busy(now)||adc_active||touch_result_pending||state.battery.usb_sof_active||
        state.wireless.enabled||pr_lan_requested(&lan_session);
}
static void power_cpu_tick(uint32_t now){
    /* Brief IRQ-driven touch/ADC polls should not toggle the clock every
     * interval. I2C/PIO cannot change divider in flight (power_cpu_set). */
    bool busy=power_work_busy_ex(now,false);
    power_cpu_set(pr_cpu_gate_reduce(&cpu_gate,state.screen_stage,state.prefs.cpu_fixed,busy,now));
}
static void power_tick(uint32_t now){
    if(touch_result_pending)return; /* let a captured input win over sleep */
    if(power_hold()&&state.screen_stage<PR_POWER_LIGHT_SLEEP){
        if(state.screen_stage!=PR_POWER_ACTIVE)power_wake(now,true);
        last_input=now;return;
    }
    if(!manual_sleep&&(state.down||(state.keys.stable&KEY_VALID_MASK))){last_input=now;return;}
    pr_screen_stage_t next=pr_policy_stage(&state.policy,now-last_input,false);
    if(manual_sleep&&next<PR_POWER_LIGHT_SLEEP)next=PR_POWER_LIGHT_SLEEP;
    /* Deep sleep is an actual processor state, not a timer label. Keep
       the panel asleep but report LIGHT while USB, radios, transfers,
       input, flash saves or hardware prevent dormant entry. */
    if(next==PR_POWER_DEEP_SLEEP)next=PR_POWER_LIGHT_SLEEP;
    /* Once off, only local wake input turns on the panel; a remote
       setting change can affect the next cycle without lighting it now. */
    if(state.screen_stage>=PR_POWER_LIGHT_SLEEP&&next<PR_POWER_LIGHT_SLEEP)next=state.screen_stage;
    if(next==state.screen_stage)return;
    if(next>=PR_POWER_LIGHT_SLEEP&&state.screen_stage<PR_POWER_LIGHT_SLEEP){
        if(ir_hardware.running)return;
        /* Sleep Now is invoked from the still-held touch. Do not let
           that same contact immediately wake the device. */
        bool held=state.down;
        state.down=false;control_gesture.active=false;pdp4_input_cancel(&layout_contact);brightness_drag=false;storage_dragging=false;
        contact_blocked=held;dormant_touch_guard=held;dormant_touch_at=now;
        touch_result_pending=false;touch_poll_cancel();
        display_sleep(true);
    }
    state.screen_stage=next;status_dirty=true;
    display_brightness(pr_policy_level(&state.policy,next));
}
static void settings_dirty(void){
    state.policy_dirty=!pr_policy_equal(&state.policy,&power_store.saved);
    state.prefs_dirty=!pr_ui_equal(&state.prefs,&power_store.saved_ui);
    state.policy_notice=0;
    settings_save_pending=state.policy_dirty||state.prefs_dirty;
    settings_save_due=now_ms()+1500u;
}
static void power_policy_changed(bool brightness_only){
    settings_dirty();
    bool woke=power_wake(now_ms(),true);
    /* Wake redraw only happens when actually asleep. Refresh visible values
     * on every change, without repainting the entire 240x320 screen. */
    if(!woke){
        if(brightness_only)diag_ui_brightness_refresh(&state);
        else diag_ui_settings_refresh(&state);
    }
}
static void brightness_set(unsigned level){
    if(level<10u)level=10u;
    if(level>100u)level=100u;
    if(state.policy.brightness==level)return;
    state.policy.brightness=(uint8_t)level;
    power_policy_changed(true);
}
static bool power_commit_busy(void){
    return ir_hardware.running||update_connecting||pr_update_active(&fw_update)||control_macro.active||radio_route.active||profile_upload.active||wall_upload.active||state.activity_running||state.rx_probe.active||pr_blaster_running(&state.blaster);
}
static void power_save_local(void){
    power_cpu_boost();settings_save_pending=false;
    uint16_t r=PRM_BUSY;
    if(!power_commit_busy()&&!touch_poll_busy()&&pr_net_local_flash_begin()){
        r=pr_cfg_save(&power_store,&state.policy,&state.prefs);
        pr_net_local_flash_end();
    }
    state.policy_notice=r==PRM_OK?1u:r==PRM_BUSY?4u:3u;
    if(r==PRM_BUSY){settings_save_pending=true;settings_save_due=now_ms()+1500u;}
    state.policy_dirty=!pr_policy_equal(&state.policy,&power_store.saved);
    state.prefs_dirty=!pr_ui_equal(&state.prefs,&power_store.saved_ui);
    diag_ui_settings_refresh(&state);
}
static void settings_autosave(uint32_t now){
    if(!settings_save_pending||(int32_t)(now-settings_save_due)<0||
       (uint32_t)(now-last_user_input)<1500u||state.down||(state.keys.stable&KEY_VALID_MASK)||
       key_repeat.count||key_repeat.inflight||power_commit_busy()||state.wireless.pending||prb_baud_busy(&state.wireless))return;
    power_save_local();
}
/* Report preconditions instead of silently disabling the update menu.
 * Use the same real gates at local arm time, not cached UI state. */
static const char *update_preflight(void){
    if(!state.flash_ok||!power_store.persistent||!pr_update_identity_retained())return "Check flash / firmware";
    if(!battery_usb_present(&state.battery))return "Connect verified USB power";
    if(studio_wireless||bt_intent||bt_bonds.action||wifi_verified||wifi_candidate.len)return "Close Studio / radio setup";
    if(power_commit_busy())return "Remote is busy";
    if(!wifi_session.len&&lan_session.stage!=PR_LAN_READY)return "Save Wi-Fi in Studio first";
    return NULL;
}
static void network_ui_sync(void){
    state.wifi_saved=wifi_session.len!=0;pr_wifi_name(&wifi_session,state.wifi_name);
    state.lan_stage=lan_session.stage;state.lan_error=lan_session.error;state.lan_key=lan_access_key;state.update_connecting=update_connecting;
    state.update_state=fw_update.state;state.update_token=fw_update.token;
    state.update_received=fw_update.received;state.update_total=fw_update.image.size;
    state.update_power=battery_usb_present(&state.battery);
    state.update_error=fw_update.error?fw_update.error:fw_job.error;state.update_installing=fw_install_pending;
    state.update_block=(!update_connecting&&!pr_update_active(&fw_update))?update_preflight():NULL;
}
static uint16_t network_save(const pr_wifi_session_t *candidate){
    if(power_commit_busy())return PRM_BUSY;
    power_cpu_boost();
    uint16_t r=pr_cfg_save_network(&power_store,&power_store.saved,&power_store.saved_ui,candidate);
    if(r==PRM_OK){wifi_session=power_store.saved_wifi;state.wifi_save_status=1;}
    else if(r!=PRM_BUSY)state.wifi_save_status=2;
    network_ui_sync();status_dirty=true;return r;
}
static uint16_t network_forget(uint32_t now){
    if((studio_wireless&&state.wireless.remote.wifi!=PRB_OFF)||radio_route.active||bt_intent||bt_bonds.action||pr_update_active(&fw_update)||wifi_verified||wifi_candidate.len)return PRM_BUSY;
    pr_wifi_session_t empty={0};uint16_t r=network_save(&empty);
    if(r==PRM_OK){memset(&wifi_candidate,0,sizeof wifi_candidate);if(state.wireless.enabled&&!studio_wireless)pr_lan_stop(&lan_session,now);}
    return r;
}
static bool lan_local_start(uint32_t now){
    if(!wifi_session.len||studio_wireless||bt_intent||bt_bonds.action||radio_route.active||power_commit_busy())return false;
    pr_net_begin();
    pr_lan_begin(&lan_session,now);if(!state.wireless.enabled)prb_hw_open(&state.wireless,now);
    else if(state.wireless.sleeping&&!state.wireless.pending)(void)prb_request(&state.wireless,PRB_HELLO,NULL,0,now);
    pr_net_end();return true;
}
static uint32_t update_token(uint32_t now){
#if defined(PICO_RP2040) && PICO_RP2040
    uint32_t r=0;for(unsigned i=0;i<32u;i++){busy_wait_us_32(2);r=(r<<1)|(rosc_hw->randombit&1u);}
    r^=now^time_us_32();return r?r:1u;
#else
    return now?now:1u;
#endif
}
/* A stage write may begin only after the network worker completed the
 * HTTP acknowledgement and the existing UART transaction is drained.
 * The flash guard also handles a race with the next idle poll. */
static bool update_job_can_run(void){
    return fw_job.kind&&!web_service.id&&!state.wireless.pending&&!state.wireless.tcp_reply_ready&&!prb_baud_busy(&state.wireless);
}
static void update_cancel_local(uint32_t now){
    fw_install_pending=false;update_connecting=false;pr_update_job_clear(&fw_job);pr_update_cancel(&fw_update);
    if(update_owned_lan){lan_access_key=0;pr_lan_stop(&lan_session,now);update_owned_lan=false;}
    network_ui_sync();
}
static void activity_sync(void);
static void route_reset(void){
    ir_hw_forget(&ir_hardware,PR_IR_OWNER_KEY);
    pdp4_input_cancel(&layout_contact);
    pr_macro_cancel(&control_macro);
    pr_route_cancel(&radio_route);state.profile_radio_busy=false;
    pr_key_repeat_cancel(&key_repeat);
    route_inhibit|=(uint16_t)((state.keys.raw|state.keys.stable)&KEY_VALID_MASK);
    state.profile_key_notice=0;
}
static void route_page_change(ui_page_t before,ui_page_t after){
    if(before!=after){
        ++ui_epoch;if(before==UI_UPDATE)update_cancel_local(now_ms());
        if(before==UI_IR_BLASTER){ir_hw_forget(&ir_hardware,PR_IR_OWNER_BLASTER);pr_blaster_stop(&state.blaster);last_input=now_ms();}
    }
    if(pr_ui_routes_keys(before)!=pr_ui_routes_keys(after)){
        route_reset();route_enabled_before=pr_ui_routes_keys(after);
    }
}
static void active_remember(void){
    state.prefs.active_known=!profile_store.view.count||profile_store.view.version2;
    memset(state.prefs.active_id,0,sizeof state.prefs.active_id);
    if(profile_store.view.version2&&profile_store.view.count)
        memcpy(state.prefs.active_id,profile_store.view.id,16);
    settings_dirty();
}
static void active_changed(void){
    ++ui_epoch;
    route_reset();if(activity.running){ir_hw_forget(&ir_hardware,PR_IR_OWNER_ACTIVITY);pr_activity_cancel(&activity);}state.activity_running=false;state.profile_dispatch_valid=false;
    state.profile_tx_status=IR_IDLE;state.profile_sent=0;state.activity_step=0;
    active_remember();activity_sync();
}
static void show_page(ui_page_t page) {
    control_gesture.active=false;pdp4_input_cancel(&layout_contact);
    route_page_change(diag_ui_page(),page);
    if(page!=UI_IR) rx_stop();
    if(state.down) contact_blocked=true;
    brightness_drag=false;
    power_wake(now_ms(),false);
    diag_ui_open(page,&state);
    status_dirty=false;
}
/* Single RX owner: one IRQ handler, two-bank event buffer, no PIO, legacy
 * polling, PWM counter, input override or decoder. The optional loopback
 * uses the same IRQ while sending short, explicitly requested optical marks. */
static void rx_pin_status(rx_probe_view_t *d){
    uint32_t status=io_bank0_hw->io[PR_IR_RX].status;
    uint32_t ctrl=io_bank0_hw->io[PR_IR_RX].ctrl;
    uint32_t pad=pads_bank0_hw->io[PR_IR_RX];
    d->en=gpio_get(PR_IR_RX_EN);d->high=gpio_get(PR_IR_RX);
    d->input_ok=!!(pad&PADS_BANK0_GPIO0_IE_BITS)&&
        !(pad&(PADS_BANK0_GPIO0_PUE_BITS|PADS_BANK0_GPIO0_PDE_BITS))&&
        !(status&IO_BANK0_GPIO0_STATUS_OETOPAD_BITS)&&
        !(sio_hw->gpio_oe&(1u<<PR_IR_RX))&&
        (ctrl&IO_BANK0_GPIO0_CTRL_FUNCSEL_BITS)==GPIO_FUNC_SIO&&
        !(ctrl&(IO_BANK0_GPIO0_CTRL_INOVER_BITS|IO_BANK0_GPIO0_CTRL_OEOVER_BITS|IO_BANK0_GPIO0_CTRL_IRQOVER_BITS));
}
/* Copy the peak-bank summary while IRQs are excluded. Graph bins are
 * accumulated in the IRQ path, so no long scan or duplicate input owner. */
static void rx_copy(rx_probe_view_t *d){
    const volatile pr_rx_burst_t *b=pr_rx_peak(&pr_rx_log);
    d->phase=pr_rx_log.phase;
    d->rise=pr_rx_log.rise;d->fall=pr_rx_log.fall;d->count=pr_rx_log.count;
    d->coalesced=pr_rx_log.coalesced;d->bursts=pr_rx_log.bursts;
    d->startup_edges=pr_rx_log.startup_rise+pr_rx_log.startup_fall;
    d->initial_high=pr_rx_log.initial_high;d->armed_high=pr_rx_log.armed_high;d->armed_known=pr_rx_log.armed_known;
    d->peak_count=b->count;d->stored=b->stored;
    d->low_min=b->low_min;d->low_max=b->low_max;d->high_min=b->high_min;d->high_max=b->high_max;
    pr_rx_graph(&pr_rx_log,PR_RX_RECORD_US,d->graph);
    pr_rx_graph(&pr_rx_log,1000u,d->detail);
}
static void rx_snapshot(void){
    rx_probe_view_t *d=&state.rx_probe;
    uint32_t irq=save_and_disable_interrupts();
    rx_copy(d);
    uint32_t elapsed=time_us_32()-pr_rx_log.started;
    uint32_t limit=PR_RX_WAIT_US+PR_RX_SETTLE_US;
    d->remaining_s=(uint16_t)(elapsed<limit?(limit-elapsed+999999u)/1000000u:0u);
    rx_pin_status(d);
    restore_interrupts(irq);
}
static void rx_stop(void){
    if(!state.rx_probe.active)return;
    if(pr_loop_running(&state.loop))state.loop.status=PR_LOOP_STOPPED;
    rx_snapshot(); /* preserve the last powered digital input state */
    pr_rx_hw_stop();
    rx_probe_view_t *d=&state.rx_probe;
    rx_copy(d);d->active=false;d->en=false;d->remaining_s=0;
    printf("IR IRQ phase=%u total=%lu bursts=%lu peak=%lu stored=%lu merged=%lu low=%lu..%lu high=%lu..%lu us\n",
        (unsigned)d->phase,(unsigned long)d->count,(unsigned long)d->bursts,(unsigned long)d->peak_count,
        (unsigned long)d->stored,(unsigned long)d->coalesced,(unsigned long)d->low_min,(unsigned long)d->low_max,
        (unsigned long)d->high_min,(unsigned long)d->high_max);
    diag_ui_rx_probe(&state);
}
static bool rx_can_start(void){
    return !ir_hardware.running&&!state.rx_probe.active&&diag_ui_page()==UI_IR&&state.touch_ready&&
       !pr_update_active(&fw_update)&&!pr_blaster_running(&state.blaster)&&
       !profile_upload.active&&!wall_upload.active&&!state.activity_running&&!radio_route.active&&!control_macro.active;
}
static void rx_begin_acquisition(void){
    power_cpu_boost();
    state.rx_probe=(rx_probe_view_t){.active=true,.phase=PR_RX_SETTLING,.remaining_s=60};
    pr_rx_hw_start();
    rx_last_draw=now_ms();rx_snapshot();diag_ui_rx_probe(&state);
}
static void rx_start(void){
    if(!rx_can_start())return;
    if(state.loop_view){state.loop_view=false;diag_ui_open(UI_IR,&state);}
    rx_begin_acquisition();
}
static void rx_loop_start(unsigned pass){
    if(!rx_can_start()||pass>1u)return;
    state.loop_view=true;
    pr_loop_begin(&state.loop,pass,now_ms());
    rx_begin_acquisition();
    /* Settle after actual RX enable and first display update. */
    state.loop.due=now_ms()+PR_LOOP_SETTLE_MS;
}
static void rx_loop_step(uint32_t now){
    pr_loopback_t *l=&state.loop;
    if(!pr_loop_due(l,now))return;
    uint32_t hz=pr_loop_hz(l->index),duration=pr_loop_mark_us(l->index);
    rx_probe_view_t pin={0};
    rx_pin_status(&pin);
    if(!pin.en||!pin.input_ok){l->status=PR_LOOP_ERROR;rx_stop();return;}
    /* Paired, approximately equal windows. No flash, LCD drawing, or
     * normal remote transmission between the baseline and optical mark.
     * GPIO IRQs stay enabled during both waits. */
    pr_rx_window_begin();
    busy_wait_us_32(duration+PR_LOOP_TAIL_US);
    pr_loop_metrics_t ambient=pr_rx_window_end();
    pr_rx_window_begin();
    bool sent=ir_hw_loop_mark(hz,duration);
    busy_wait_us_32(PR_LOOP_TAIL_US);
    pr_loop_metrics_t mark=pr_rx_window_end();
    if(!sent){l->status=PR_LOOP_ERROR;rx_stop();return;}
    ir_hardware.tx_done=true;ir_hardware.last_tx=time_us_32();
    ir_hardware.paced=false;ir_hardware.last_signature=0;
    pr_loop_record(l,now_ms(),&ambient,&mark,pin.high,pin.input_ok);
    if(!pr_loop_running(l)){rx_stop();return;}
    rx_snapshot();diag_ui_rx_probe(&state);
    /* Display work may take longer than the interval. Guarantee off-time
     * rather than catching up by sending adjacent high-duty marks. */
    l->due=now_ms()+PR_LOOP_GAP_MS;
}
static void rx_update(uint32_t now){
    if(!state.rx_probe.active)return;
    if(diag_ui_page()!=UI_IR||!state.touch_ready){rx_stop();return;}
    uint32_t irq=save_and_disable_interrupts();
    pr_rx_advance(&pr_rx_log,time_us_32(),gpio_get(PR_IR_RX));
    bool done=!pr_rx_active(pr_rx_log.phase);
    restore_interrupts(irq);
    if(done){rx_stop();return;}
    if(pr_loop_running(&state.loop)){rx_loop_step(now);return;}
    if(now-rx_last_draw>=250u){rx_last_draw=now;rx_snapshot();diag_ui_rx_probe(&state);}
}
/* Best burst, exact service timestamps and flags, no decoding. Continuous
 * session totals and retained-record count are explicitly separate. */
static void rx_dump(void){
    if(state.rx_probe.active){puts("Stop capture before export.");return;}
    if(state.rx_probe.phase==PR_RX_IDLE){puts("No capture yet.");return;}
    const volatile pr_rx_burst_t *b=pr_rx_peak(&pr_rx_log);
    printf("IRQ2 units=us phase=%u startup_rise=%lu startup_fall=%lu total=%lu coalesced=%lu bursts=%lu peak=%lu count=%lu initial=%u armed=%u armed_known=%u\n",
        (unsigned)pr_rx_log.phase,(unsigned long)pr_rx_log.startup_rise,(unsigned long)pr_rx_log.startup_fall,
        (unsigned long)pr_rx_log.count,(unsigned long)pr_rx_log.coalesced,(unsigned long)pr_rx_log.bursts,
        (unsigned long)b->count,(unsigned long)b->stored,(unsigned)pr_rx_log.initial_high,(unsigned)pr_rx_log.armed_high,(unsigned)pr_rx_log.armed_known);
    for(uint32_t i=0;i<b->stored;++i){
        uint32_t w=b->event[i];
        printf("%lu,%u\n",(unsigned long)(w>>2),(unsigned)(w&3u));
    }
    puts("IRQ2 END");
}
/* Only an explicit validated request may transmit. No automatic TX at boot.
 * RX stays off; active IRQ capture gets BUSY rather than a hidden mode change. */
static uint16_t studio_tx_result(const ir_code_t *code,ir_status_t r){
    state.studio_tx_status=r;
    if(r==IR_REPLAY_SENT){
        studio_code=*code;state.studio_code_valid=true;
        state.studio_carrier=code->carrier_hz;state.studio_timings=code->count;
        state.studio_duration_us=code->total_us;++state.studio_sent;
    }
    if(diag_ui_page()==UI_USB)diag_ui_studio_replay(&state);
    return r==IR_REPLAY_SENT?PRM_OK:(r==IR_TX_COOLDOWN?PRM_BUSY:PRM_BAD_ARGUMENT);
}
static bool studio_tx_blocked(void){
    return pr_update_active(&fw_update)||pr_blaster_running(&state.blaster)||
        state.rx_probe.active||profile_upload.active||wall_upload.active||state.activity_running;
}
static uint16_t studio_transmit(const ir_code_t *code,void *ctx) {
    (void)ctx;
    if(ir_hardware.running||ir_hardware.complete||studio_tx_blocked())return PRM_BUSY;
    if(!ir_wave_safe(code))return PRM_BAD_ARGUMENT;
    power_cpu_boost();
    return studio_tx_result(code,ir_hw_send(&ir_hardware,code,IR_REPLAY_SENT));
}
/* USB request is kept in the PRM parser until PIO completion. The wire
 * status, request ID, and duplicate suppression stay exactly the same. */
static uint16_t studio_usb_transmit(const ir_code_t *code,void *ctx){
    (void)ctx;
    if(!ir_hw_owned(&ir_hardware,PR_IR_OWNER_USB)){
        if(ir_hardware.running||ir_hardware.complete||studio_tx_blocked())return PRM_BUSY;
        if(!ir_wave_safe(code))return PRM_BAD_ARGUMENT;
        power_cpu_boost();
    }
    ir_status_t r=ir_hw_send_async(&ir_hardware,code,IR_REPLAY_SENT,false,PR_IR_OWNER_USB,0);
    if(r==IR_TX_COOLDOWN&&ir_hw_owned(&ir_hardware,PR_IR_OWNER_USB))return PRM_DEFERRED;
    return studio_tx_result(code,r);
}
/* Each profile is independently journaled; UI selection does not emit IR.
 * All UI and storage operations stay on core 0. No flash writes by TX. */
static void profile_upload_changed(void) {
    bool syncing=profile_upload.active||wall_upload.active;
    if(syncing){ir_hw_forget(&ir_hardware,PR_IR_OWNER_KEY);pr_key_repeat_cancel(&key_repeat);layout_contact.invalid=true;}
    if(state.profile_uploading!=syncing||state.wallpaper_uploading!=wall_upload.active){
        state.profile_uploading=syncing;state.wallpaper_uploading=wall_upload.active;
        diag_ui_profile_refresh(&state,false);
        ui_page_t screen=diag_ui_page();
        if(screen==UI_HOME||screen==UI_DEVICES||screen==UI_ACTIVITIES||screen==UI_STORAGE||screen==UI_BUTTON_MAP||screen==UI_WALLPAPER||screen==UI_WALL_PREVIEW)diag_ui_open(screen,&state);
    }
}
static void profile_info(const pdp_view_t *v,uint8_t *out,size_t *n){
    prm_put32(out,v->generation);prm_put32(out+4,v->crc);prm_put32(out+8,v->len);
    prm_put16(out+12,v->count);
    out[14]=(v->count?1u:0u)|(profile_store.persistent?2u:0u)|(profile_upload.active?4u:0u)|(profile_store.available?8u:0u);
    out[15]=0;
    memcpy(out+16,v->name,PDP_NAME_BYTES);*n=48;
}
/* Appearance and wallpaper USB extension, independent of PDP journals.
 * Only explicit user operations select a wallpaper or persist settings. */
static uint8_t visible_wallpaper(const pr_ui_preferences_t *p){
    return pr_wall_present(&wall_store,p->wallpaper)?p->wallpaper:PR_WALL_NONE;
}
static bool appearance_changed(void){
    return state.prefs.theme!=power_store.saved_ui.theme||
        state.prefs.startup_animation!=power_store.saved_ui.startup_animation||
        state.prefs.wallpaper!=power_store.saved_ui.wallpaper;
}
static void appearance_info(uint8_t *out,size_t *extra){
    out[0]=state.prefs.theme;out[1]=state.prefs.startup_animation;out[2]=visible_wallpaper(&state.prefs);
    out[3]=(power_store.persistent?1u:0u)|(appearance_changed()?2u:0u);
    out[4]=power_store.saved_ui.theme;out[5]=power_store.saved_ui.startup_animation;
    out[6]=power_store.saved_ui.wallpaper;out[7]=0;
    prm_put32(out+8,power_store.generation);*extra=12;
}
static void wallpaper_info(uint8_t *out,size_t *extra){
    out[0]=PR_WALL_COUNT;out[1]=wall_store.count;out[2]=wall_store.available?1u:0u;out[3]=0;
    for(unsigned i=0;i<PR_WALL_COUNT;++i){
        const pr_wall_entry_t *e=&wall_store.entries[i];uint8_t *q=out+4+44u*i;
        q[0]=(uint8_t)i;q[1]=(e->used?1u:0u)|(e->blocked?2u:0u);
        q[2]=q[3]=0;prm_put32(q+4,e->generation);prm_put32(q+8,e->crc);
        memcpy(q+12,e->name,PR_WALL_NAME);
    }
    *extra=4u+44u*PR_WALL_COUNT;
}
static void appearance_redraw(uint32_t now){
    power_wake(now,true);
    diag_ui_open(diag_ui_page(),&state);
}
static uint16_t wallpaper_usb(uint8_t op,const uint8_t *b,size_t n,uint32_t now,uint8_t *out,size_t *extra){
    pr_wall_expire(&wall_upload,now);
    if(op==PRM_GET_APPEARANCE){
        if(n)return PRM_BAD_ARGUMENT;
        appearance_info(out,extra);return PRM_OK;
    }
    if(op==PRM_SET_APPEARANCE){
        if(!power_store.persistent)return PRM_BAD_STATE;
        if(n!=8||b[0]>=PR_THEME_COUNT||b[1]>1u||b[3]||
            (b[2]!=PR_WALL_NONE&&!pr_wall_present(&wall_store,b[2])))return PRM_BAD_ARGUMENT;
        if(power_commit_busy())return PRM_BUSY;
        if(prm_get32(b+4)!=power_store.generation)return PRM_BAD_STATE;
        pr_ui_preferences_t candidate=power_store.saved_ui;
        candidate.theme=b[0];candidate.startup_animation=b[1]!=0;candidate.wallpaper=b[2];
        uint16_t status=pr_cfg_save(&power_store,&power_store.saved,&candidate);
        if(status!=PRM_OK)return status;
        /* Preserve locally unsaved brightness and fitted-cell confirmation. */
        state.prefs.theme=candidate.theme;state.prefs.startup_animation=candidate.startup_animation;state.prefs.wallpaper=candidate.wallpaper;
        state.prefs_dirty=!pr_ui_equal(&state.prefs,&power_store.saved_ui);
        state.policy_notice=1;appearance_redraw(now);appearance_info(out,extra);return PRM_OK;
    }
    if(op==PRM_WALL_LIST){
        if(n)return PRM_BAD_ARGUMENT;
        wallpaper_info(out,extra);return PRM_OK;
    }
    if(!wall_store.available)return PRM_BAD_STATE;
    if(op==PRM_WALL_READ){
        /* <BBHIII> slot, reserved, length, generation, crc, offset */
        if(n!=16||b[1]||!pr_wall_present(&wall_store,b[0]))return PRM_BAD_ARGUMENT;
        const pr_wall_entry_t *e=&wall_store.entries[b[0]];
        uint32_t off=prm_get32(b+12);unsigned len=prm_get16(b+2);
        if(e->generation!=prm_get32(b+4)||e->crc!=prm_get32(b+8))return PRM_BAD_STATE;
        if(!len||len>PR_WALL_CHUNK||off>PR_WALL_BYTES||len>PR_WALL_BYTES-off)return PRM_BAD_ARGUMENT;
        memcpy(out,(const uint8_t *)(const void *)e->pixels+off,len);*extra=len;return PRM_OK;
    }
    if(op==PRM_WALL_ABORT){
        if(n!=4||(wall_upload.active&&prm_get32(b)!=wall_upload.token))return PRM_BAD_ARGUMENT;
        wall_upload.active=false;profile_upload_changed();return PRM_OK;
    }
    if(op==PRM_WALL_BEGIN||op==PRM_WALL_DELETE){
        if(power_commit_busy())return PRM_BUSY;
    }else if(profile_upload.active||state.activity_running||state.rx_probe.active)return PRM_BUSY;
    uint16_t r=PRM_BAD_ARGUMENT;
    if(op==PRM_WALL_BEGIN){
        r=pr_wall_begin(&wall_store,&wall_upload,b,n,now);
        if(r==PRM_OK){wall_upload.last_ms=now_ms();power_wake(now_ms(),true);}
    }else if(op==PRM_WALL_WRITE){
        r=pr_wall_write(&wall_upload,b,n,now);
        if(r==PRM_OK){wall_upload.last_ms=now_ms();prm_put32(out,wall_upload.received);*extra=4;}
    }else if(op==PRM_WALL_END){
        r=pr_wall_finish(&wall_store,&wall_upload,b,n);
        if(r==PRM_OK)wallpaper_info(out,extra);
    }else if(op==PRM_WALL_DELETE){
        if(n!=8||b[0]>=PR_WALL_COUNT||b[1]||b[2]||b[3])return PRM_BAD_ARGUMENT;
        /* Don't remove a selected wallpaper behind the user's back. */
        if(state.prefs.wallpaper==b[0]||power_store.saved_ui.wallpaper==b[0])return PRM_BAD_STATE;
        r=pr_wall_delete(&wall_store,b[0],prm_get32(b+4));
        if(r==PRM_OK){
            wallpaper_info(out,extra);
            if(diag_ui_page()==UI_WALLPAPER||diag_ui_page()==UI_STORAGE)diag_ui_open(diag_ui_page(),&state);
        }
    }
    profile_upload_changed();return r;
}
/* USB diagnostic relay, no radio operation unless an explicit request arrives.
 * This validation checkpoint is restricted to the visible Wireless page. */
static uint16_t bridge_usb_locked(uint8_t op,const uint8_t *b,size_t n,uint32_t now,uint8_t *out,size_t *extra){
    prb_link_t *l=&state.wireless;
    if(op==PRM_BRIDGE_OPEN){
        if(n)return PRM_BAD_ARGUMENT;
        if(pr_update_active(&fw_update)||pr_lan_busy(&lan_session)||lan_session.stage==PR_LAN_READY||control_macro.active||radio_route.active||profile_upload.active||wall_upload.active||state.activity_running||state.rx_probe.active)return PRM_BUSY;
        if(l->closing||l->close_requested||bt_intent||bt_bonds.action||(diag_ui_page()==UI_BLUETOOTH&&(l->remote.ble==PRB_STARTING||l->remote.ble==PRB_SCANNING||l->remote.ble==PRB_CONNECTING||l->remote.ble==PRB_ADVERTISING)))return PRM_BUSY;
        studio_wireless=true;studio_wireless_at=now;
        if(!l->enabled)prb_hw_open(l,now);
        else if(l->sleeping&&!l->pending)(void)prb_request(l,PRB_HELLO,NULL,0,now);
        return PRM_OK;
    }
    if(!studio_wireless||!l->enabled)return PRM_BAD_STATE;
    studio_wireless_at=now;
    if(op==PRM_BRIDGE_DETAIL){
        if(n)return PRM_BAD_ARGUMENT;
        if(!(l->remote.caps&PRB_CAP_MENUS))return PRM_UNSUPPORTED;
        prb_detail_encode(out,&l->remote,&l->detail);*extra=PRB_DETAIL_SIZE;return PRM_OK;
    }
    if(op==PRM_BRIDGE_STATUS){
        if(n)return PRM_BAD_ARGUMENT;
        out[0]=l->enabled;out[1]=l->online;out[2]=l->pending||l->queued_op||l->close_requested||l->closing||prb_baud_busy(l);out[3]=l->sleeping;
        out[4]=l->reply_seq;out[5]=l->reply_op;out[6]=l->reply_len;out[7]=l->timed_out;
        prb_info_encode(out+8,&l->remote);
        memcpy(out+8+PRB_INFO_SIZE,l->reply_data,l->reply_len);
        *extra=8+PRB_INFO_SIZE+l->reply_len;return PRM_OK;
    }
    if(l->pending||l->closing||l->queued_op||l->close_requested||prb_baud_busy(l))return PRM_BUSY;
    if(op==PRM_BRIDGE_CLOSE){
        if(n)return PRM_BAD_ARGUMENT;
        studio_wireless=false;
        if(l->detail.lan_seconds&&l->remote.wifi==PRB_CONNECTED)return PRM_OK;
        if(diag_ui_page()==UI_BLUETOOTH||diag_ui_page()==UI_WIRELESS)return PRM_OK;
        l->close_requested=true;
        return PRM_OK;
    }
    if(op!=PRM_BRIDGE_REQUEST||!n||n>PRB_MAX_PAYLOAD+1u||b[0]<PRB_POWER||(b[0]>PRB_WIFI_AP&&b[0]!=PRB_TCP_LISTEN&&b[0]!=PRB_EXT)||b[0]==PRB_INFO)return PRM_BAD_ARGUMENT;
    if(!l->online||l->sleeping)return PRM_BAD_STATE;
    if(b[0]==PRB_TCP_LISTEN&&!(l->remote.caps&PRB_CAP_TCP))return PRM_UNSUPPORTED;
    if(b[0]>=PRB_WIFI_CONNECT&&!(l->remote.caps&PRB_CAP_CONNECTIONS))return PRM_UNSUPPORTED;
    if(b[0]==PRB_EXT){
        /* Studio provisions Wi-Fi, never manipulates the remote's bond store
           or opens arbitrary listeners through the provisioning interface. */
        if(n!=2||(b[1]!=PRX_INFO&&b[1]!=PRX_DIAG&&b[1]!=PRX_WIFI_INFO))return PRM_BAD_ARGUMENT;
        if(!prb_request(l,PRB_EXT,b+1,1,now))return PRM_BUSY;
    }else if(b[0]==PRB_TCP_LISTEN){
        /* Studio asks the RP2040 application to enable its local web service;
           only a generic listen port and lease are sent to the ESP32. */
        if(n!=2||b[1]>1)return PRM_BAD_ARGUMENT;
        uint8_t req[4];prb_put16(req,PR_WEB_PORT);prb_put16(req+2,b[1]?(l->modem?PRX_MODEM_PERSIST:PR_WEB_SESSION_SECONDS):0);
        if(!prb_request(l,PRB_TCP_LISTEN,req,sizeof req,now))return PRM_BUSY;
        if(b[1])lan_session=(pr_lan_t){.stage=PR_LAN_LISTEN,.started=now,.waiting=true,.op=PRB_TCP_LISTEN,.seq=l->seq,.managed=l->modem};
        else{lan_access_key=0;pr_lan_stop(&lan_session,now);}
    }else {
        if(b[0]==PRB_WIFI_CONNECT&&(!pr_wifi_session_valid(b+1,n-1)||!power_store.persistent))return PRM_BAD_ARGUMENT;
        if(b[0]==PRB_WIFI_CONNECT&&(wifi_verified||l->remote.wifi==PRB_CONNECTED||l->remote.wifi==PRB_CONNECTING||l->remote.wifi==PRB_SCANNING))return PRM_BUSY;
        if(!prb_request(l,b[0],b+1,(uint8_t)(n-1),now))return PRM_BUSY;
        if(b[0]==PRB_WIFI_CONNECT){
            /* A failed join must never become the offline reconnect target. */
            wifi_verified=false;wifi_candidate_acked=false;wifi_candidate_seq=l->seq;memset(&wifi_candidate,0,sizeof wifi_candidate);
            state.wifi_save_status=0;
            wifi_candidate.len=(uint8_t)(n-1);memcpy(wifi_candidate.data,b+1,n-1);
        }
        if(b[0]==PRB_WIFI_OFF&&!wifi_verified){wifi_candidate_acked=false;memset(&wifi_candidate,0,sizeof wifi_candidate);}
    }
    out[0]=l->seq;*extra=1;
    return PRM_OK;
}
static uint16_t bridge_usb(uint8_t op,const uint8_t *b,size_t n,uint32_t now,uint8_t *out,size_t *extra){
    pr_net_begin();
    uint16_t r=bridge_usb_locked(op,b,n,now,out,extra);
    pr_net_end();
    if(r==PRM_OK&&(op==PRM_BRIDGE_OPEN||op==PRM_BRIDGE_REQUEST))power_wake(now,true);
    return r;
}
/* Existing A/B journal and selection behavior shared by legacy and PDP4 install. */
static uint16_t profile_commit(const pdp_view_t *candidate,uint8_t *out,size_t *extra){
    bool had_active=profile_store.view.count!=0;
    uint16_t status=candidate->version2?pdp_store_commit(&profile_store,candidate):PRM_BAD_VERSION;
    if(status!=PRM_OK)return status;
    state.profile=&profile_store.view;state.profile_persistent=profile_store.persistent;
    if(!had_active&&state.prefs.active_known)pdp_store_deselect(&profile_store);
    else if(profile_store.committed==profile_store.dir.selected){
        ++ui_epoch;route_reset();ir_hw_forget(&ir_hardware,PR_IR_OWNER_ACTIVITY);state.activity_running=false;state.profile_dispatch_valid=false;state.profile_tx_status=IR_IDLE;state.profile_sent=0;state.activity_step=0;
        if(!had_active)active_remember();
    }
    state.profile_uploading=false;activity_sync();
    diag_ui_profile_refresh(&state,profile_store.committed==profile_store.dir.selected);
    ui_page_t screen=diag_ui_page();
    if(screen==UI_HOME||screen==UI_DEVICES||screen==UI_ACTIVITIES||screen==UI_STORAGE||screen==UI_BUTTON_MAP)diag_ui_open(screen,&state);
    profile_info(&profile_store.dir.entries[profile_store.committed].view,out,extra);
    return PRM_OK;
}
static uint16_t profile_usb(uint8_t op,const uint8_t *b,size_t n,uint32_t now,uint8_t *out,size_t *extra,void *ctx){
    (void)ctx;*extra=0;
    if(op==PRM_WIFI_CONFIG){
        if(n!=1||b[0]>1)return PRM_BAD_ARGUMENT;
        if(b[0]==1){uint16_t r=network_forget(now);if(r!=PRM_OK)return r;}
        out[0]=wifi_session.len?wifi_session.data[0]:0;out[1]=state.wifi_save_status;
        if(out[0])memcpy(out+2,wifi_session.data+2,out[0]);
        *extra=2u+out[0];return PRM_OK;
    }
    if(pr_update_active(&fw_update))return PRM_BUSY;
    if(op>=PRM_BRIDGE_OPEN&&op<=PRM_BRIDGE_DETAIL)return bridge_usb(op,b,n,now,out,extra);
    pdp_expire(&profile_upload,now);
    if(op==PRM_PDP4_INSTALL){
        if(n!=8)return PRM_BAD_ARGUMENT;
        if(power_commit_busy()||diag_ui_page()==UI_LAYOUT_PREVIEW||state.down)return PRM_BUSY;
        pdp_view_t candidate;
        uint16_t r=pdp4_install_candidate(&profile_upload,state.layout_candidate,state.layout_candidate_len,b,n,&candidate);
        return r==PRM_OK?profile_commit(&candidate,out,extra):r;
    }
    if(op>=PRM_PDP4_LIMITS&&op<=PRM_PDP4_ABORT){
        /* Reuse the exclusive profile scratch; validation never commits. */
        uint16_t r=pdp4_rpc(&profile_upload,op,b,n,now,power_commit_busy()||diag_ui_page()==UI_LAYOUT_PREVIEW,out,extra);
        if(r==PRM_OK&&op==PRM_PDP4_BEGIN){state.layout_candidate=NULL;state.layout_candidate_len=0;}
        if(r==PRM_OK&&op==PRM_PDP4_FINISH){
            state.layout_candidate=profile_upload.bytes;state.layout_candidate_len=profile_upload.total;
        }
        if(op!=PRM_PDP4_LIMITS)profile_upload_changed();
        return r;
    }
    if(pdp4_blocks_legacy_upload(&profile_upload,op))return PRM_BUSY;
    if(op>=PRM_GET_APPEARANCE&&op<=PRM_WALL_READ)return wallpaper_usb(op,b,n,now,out,extra);
    uint16_t status=PRM_BAD_ARGUMENT;
    if(op==PRM_RUNTIME_GET||op==PRM_RUNTIME_SET){
        if(op==PRM_RUNTIME_SET){
            pr_power_policy_t p;
            if(n!=17||b[16]>1||!pr_policy_unpack(b,&p))return PRM_BAD_ARGUMENT;
            if(power_commit_busy())return PRM_BUSY;
            pr_ui_preferences_t prefs=power_store.saved_ui;prefs.cpu_fixed=b[16]!=0;
            uint16_t r=pr_cfg_save(&power_store,&p,&prefs);if(r!=PRM_OK)return r;
            state.policy=p;state.prefs.cpu_fixed=prefs.cpu_fixed;state.policy_dirty=false;
            state.prefs_dirty=!pr_ui_equal(&state.prefs,&power_store.saved_ui);state.policy_notice=1;
            power_wake(now,true);diag_ui_settings_refresh(&state);
        }else if(n)return PRM_BAD_ARGUMENT;
        out[0]=state.prefs.cpu_fixed;out[1]=state.cpu.available;out[2]=(uint8_t)state.screen_stage;
        out[3]=state.wireless.enabled;out[4]=state.wireless.remote.wifi;out[5]=state.wireless.remote.ble;
        out[6]=wifi_session.len!=0;out[7]=radio_route.active;prm_put32(out+8,state.cpu.current_hz);
        prm_put32(out+12,state.cpu.boot_hz);*extra=16;return PRM_OK;
    }
    if(op==PRM_GET_POWER_POLICY||op==PRM_SET_POWER_POLICY){
        if(op==PRM_SET_POWER_POLICY){
            pr_power_policy_t p;
            if(n!=16||!pr_policy_unpack(b,&p))return PRM_BAD_ARGUMENT;
            if(power_commit_busy())return PRM_BUSY;
            /* A Studio policy update preserves the last saved UI preferences,
             * not an unsaved local preview. The wire format is unchanged. */
            uint16_t result=pr_cfg_save(&power_store,&p,&power_store.saved_ui);
            if(result!=PRM_OK)return result;
            state.policy=p;state.policy_dirty=false;state.policy_notice=1;
            power_wake(now,true);
            state.prefs_dirty=!pr_ui_equal(&state.prefs,&power_store.saved_ui);
            diag_ui_settings_refresh(&state);
        }else if(n)return PRM_BAD_ARGUMENT;
        pr_policy_pack(out,&state.policy);prm_put32(out+16,power_store.generation);
        out[20]=(power_store.persistent?1u:0u)|(state.policy_dirty?2u:0u);
        out[21]=(uint8_t)state.screen_stage;out[22]=out[23]=0;*extra=24;return PRM_OK;
    }
    if(op==PRM_GET_PROFILE){
        if(n)return PRM_BAD_ARGUMENT;
        profile_info(&profile_store.view,out,extra);return PRM_OK;
    }
    if(op==PRM_GET_PROFILE_LIST){
        if(n!=1)return PRM_BAD_ARGUMENT;
        const pdp_directory_t *d=&profile_store.dir;
        out[0]=d->count;out[1]=d->capacity;out[2]=d->selected;out[3]=255;*extra=4;
        for(unsigned i=b[0];i<d->capacity;++i)if(d->entries[i].used){
            const pdp_view_t *v=&d->entries[i].view;uint8_t *q=out+4;
            out[3]=(i+1<d->capacity)?(uint8_t)(i+1):255;
            q[0]=(uint8_t)i;q[1]=v->kind;prm_put16(q+2,v->count);
            prm_put32(q+4,v->generation);prm_put32(q+8,v->crc);prm_put32(q+12,v->len);
            memcpy(q+16,v->id,16);memcpy(q+32,v->name,32);*extra=68;break;
        }
        return PRM_OK;
    }
    if(op==PRM_PROFILE_SELECT){
        if(control_macro.active||radio_route.active||profile_upload.active||wall_upload.active||state.activity_running||state.rx_probe.active)return PRM_BUSY;
        bool changed=n==21u&&b[0]!=profile_store.dir.selected;
        uint16_t result=pdp_store_select_checked(&profile_store,b,n);
        if(result!=PRM_OK)return result;
        if(changed||!state.prefs.active_known)active_changed();
        state.profile=&profile_store.view;
        /* Preserve the current page and settings isolation. Refresh the active
         * profile display; the next normal physical press uses the new map. */
        ui_page_t screen=diag_ui_page();
        if(screen==UI_PROFILE)diag_ui_profile_refresh(&state,true);
        else if(screen==UI_HOME||screen==UI_DEVICES||screen==UI_ACTIVITIES||screen==UI_BUTTON_MAP)diag_ui_open(screen,&state);
        return PRM_OK;
    }
    if(op==PRM_PROFILE_READ){
        if(!profile_store.available)return PRM_BAD_STATE;
        if(profile_upload.active||wall_upload.active)return PRM_BUSY;
        return pdp_read_chunk(&profile_store.dir,b,n,out,extra);
    }
    if(!profile_store.available)return PRM_BAD_STATE;
    if(wall_upload.active)return PRM_BUSY;
    if(op==PRM_ABORT_UPLOAD){
        if(n!=4)return PRM_BAD_ARGUMENT;
        if(profile_upload.active&&prm_get32(b)!=profile_upload.token)return PRM_BAD_ARGUMENT;
        profile_upload.active=false;profile_upload_changed();return PRM_OK;
    }
    if(control_macro.active||radio_route.active||state.activity_running||state.rx_probe.active)return PRM_BUSY;
    if(op==PRM_DELETE_PROFILE){
        if(profile_upload.active)return PRM_BUSY;
        if(n!=21)return PRM_BAD_ARGUMENT;
        bool selected=b[0]==profile_store.dir.selected;
        bool had_active=profile_store.view.count!=0;
        status=pdp_store_delete(&profile_store,b[0],prm_get32(b+1),b+5);
        if(status==PRM_OK){
            if(selected){pdp_store_deselect(&profile_store);active_changed();}
            else if(!had_active&&state.prefs.active_known)pdp_store_deselect(&profile_store);
            ui_page_t screen=diag_ui_page();
            if(selected&&screen==UI_PROFILE)diag_ui_open(UI_HOME,&state);
            else if(screen==UI_HOME||screen==UI_DEVICES||screen==UI_ACTIVITIES||screen==UI_STORAGE||screen==UI_BUTTON_MAP)diag_ui_open(screen,&state);
        }
        return status;
    }
    if(op==PRM_BEGIN_UPLOAD){
        if(diag_ui_page()==UI_LAYOUT_PREVIEW)return PRM_BUSY;
        if(n!=16||(memcmp(b,"PDP2",4)&&memcmp(b,"PDP3",4)))return PRM_BAD_VERSION;
        status=pdp_begin(&profile_upload,b,n,now);
        if(status==PRM_OK){state.layout_candidate=NULL;state.layout_candidate_len=0;}
    }
    else if(op==PRM_WRITE_CHUNK){
        status=pdp_chunk(&profile_upload,b,n,now);
        if(status==PRM_OK){prm_put32(out,profile_upload.received);*extra=4;}
    }else if(op==PRM_END_UPLOAD){
        pdp_view_t candidate;
        status=pdp_finish(&profile_upload,b,n,&candidate);
        if(status==PRM_OK)status=profile_commit(&candidate,out,extra);
    }
    profile_upload_changed();return status;
}
static ir_status_t command_dispatch(const pdp_view_t *v,unsigned index,uint32_t now,bool repeat,unsigned owner){
    if(pr_blaster_running(&state.blaster))return IR_TX_ERROR;
    if(ir_hardware.running&&!ir_hw_owned(&ir_hardware,owner))return IR_TX_COOLDOWN;
    const uint8_t *payload;size_t n;unsigned type=pdp_route(v,index,&payload,&n);
    if(type==PDP_ROUTE_IR){
        static ir_code_t code;if(!pdp_code(v,index,&code))return IR_NO_CODE;
        power_cpu_boost();return ir_hw_send_async(&ir_hardware,&code,IR_REPLAY_SENT,repeat,owner,index);
    }
    if(type!=PDP_ROUTE_UDP&&type!=PDP_ROUTE_BLE)return IR_NO_CODE;
    if(studio_wireless||bt_intent||bt_bonds.action||diag_ui_page()==UI_BLUETOOTH||diag_ui_page()==UI_WIRELESS)return IR_TX_ERROR;
    power_cpu_boost();
    pr_net_begin();
    ir_status_t result=pr_route_step(&radio_route,&state.wireless,&wifi_session,type,payload,n,now);
    pr_net_end();
    if(result==IR_REPLAY_SENT){radio_lease=now;radio_lease_valid=true;}
    return result;
}
static ir_status_t profile_send(unsigned index,uint8_t input_slot,bool quiet_cooldown){
    if(!pr_ui_routes_keys(diag_ui_page())||profile_upload.active||wall_upload.active||state.rx_probe.active)return IR_TX_ERROR;
    const pdp_view_t *v=&profile_store.view;
    const uint8_t *payload;size_t payload_len;
    unsigned type=pdp_route(v,index,&payload,&payload_len);
    ir_status_t result;
    if(type==PDP_ROUTE_MACRO){
        /* A macro is one press, never a volume/channel hold repeat. The
         * queue owns it through delays, cooldown and async radio ACKs. */
        if(key_repeat.inflight_repeat){pr_key_hold_clear(&key_repeat);return IR_REPLAY_SENT;}
        unsigned child;uint32_t now=now_ms();
        if(!pr_macro_next(&control_macro,v,index,now,&child))result=IR_TX_COOLDOWN;
        else {ir_status_t leaf=command_dispatch(v,child,now,false,PR_IR_OWNER_KEY);result=pr_macro_result(&control_macro,v,now_ms(),leaf);}
        if(result!=IR_TX_COOLDOWN&&input_slot<PDP_KEY_COUNT&&key_repeat.key==(uint16_t)(1u<<input_slot))pr_key_hold_clear(&key_repeat);
    }else result=command_dispatch(v,index,now_ms(),key_repeat.inflight_repeat||
        (input_slot==PR_KEY_TOUCH&&key_repeat.count&&key_repeat.queue[key_repeat.head].touch_repeat),PR_IR_OWNER_KEY);
    state.profile_radio_busy=radio_route.active;
    /* A held key waiting for the global hardware cooldown must not cause
     * continuous redraws or be recorded as another successful send. */
    if(result==IR_TX_COOLDOWN&&quiet_cooldown)return result;
    bool changed=!state.profile_dispatch_valid||state.profile_dispatch_slot!=input_slot||state.profile_last!=index||state.profile_tx_status!=result;
    state.profile_dispatch_slot=input_slot;state.profile_dispatch_valid=true;
    state.profile_last=(uint16_t)index;
    state.profile_tx_status=result;
    if(result==IR_REPLAY_SENT)++state.profile_sent;
    if(changed||result==IR_REPLAY_SENT)diag_ui_profile_feedback(&state);
    if(result!=IR_TX_COOLDOWN)printf("KEY TX slot=%u index=%u result=%u sent=%lu\n",(unsigned)input_slot,index,(unsigned)result,(unsigned long)state.profile_sent);
    return result;
}
static void activity_sync(void){
    const pdp_view_t *v=pr_activity_view(&profile_store.dir,activity.active,activity.active_generation);
    if(!activity.running&&!v)activity.active=PDP_NO_KEY;
    state.activity_active_slot=activity.active;
    state.activity_running=activity.running;state.activity_step=activity.step;
    state.activity_stopping=activity.stopping;state.activity_failed=activity.failed;
}
static void activity_stop_pending(void){
    ir_hw_forget(&ir_hardware,PR_IR_OWNER_ACTIVITY);
    pr_route_cancel(&radio_route);state.profile_radio_busy=false;pr_activity_cancel(&activity);activity_sync();
}
static void activity_start_slot(unsigned slot,bool end,uint32_t now){
    if(profile_upload.active||wall_upload.active||state.rx_probe.active)return;
    route_reset();
    if(pr_activity_begin(&activity,&profile_store.dir,slot,end,now)){
        state.profile_dispatch_valid=false;state.profile_key_notice=0;state.profile_tx_status=IR_IDLE;
        power_wake(now,false);activity_sync();diag_ui_profile_refresh(&state,false);
    }
}
static void activity_toggle(uint32_t now){
    if(activity.running||state.activity_running){activity_stop_pending();diag_ui_profile_refresh(&state,false);return;}
    activity_start_slot(profile_store.dir.selected,activity.active==profile_store.dir.selected,now);
}
static void activity_end_global(uint32_t now){
    if(activity.running){activity_stop_pending();return;}
    if(activity.active==PDP_NO_KEY)return;
    /* Select the running activity's controls without forgetting its session. */
    unsigned slot=activity.active;
    if(!pr_activity_view(&profile_store.dir,slot,activity.active_generation))return;
    if(pdp_store_select(&profile_store,slot)){active_changed();show_page(UI_PROFILE);activity_start_slot(slot,true,now);}
}
static void activity_update(uint32_t now){
    bool was=state.activity_running;uint8_t step=state.activity_step,prior=state.activity_active_slot;bool stopping=state.activity_stopping;
    if(activity.running){
        if(diag_ui_page()!=UI_PROFILE||profile_upload.active||wall_upload.active){activity_stop_pending();return;}
        if(key_repeat.count||key_repeat.inflight)return;
        const pdp_view_t *v=NULL;unsigned index=0;
        if(pr_activity_next(&activity,&profile_store.dir,now,&v,&index)){
            ir_status_t result=command_dispatch(v,index,now,false,PR_IR_OWNER_ACTIVITY);
            if(result==IR_TX_COOLDOWN){activity_sync();if(stopping!=state.activity_stopping)diag_ui_profile_refresh(&state,false);return;}
            state.profile_last=(uint16_t)index;state.profile_tx_status=result;
            if(result==IR_REPLAY_SENT)++state.profile_sent;
            pr_activity_complete_step(&activity,v,now_ms(),result==IR_REPLAY_SENT);
        }
    }
    activity_sync();
    if(was!=state.activity_running||step!=state.activity_step||stopping!=state.activity_stopping||prior!=state.activity_active_slot){
        if(diag_ui_page()==UI_HOME)diag_ui_open(UI_HOME,&state);else diag_ui_profile_refresh(&state,false);
    }
}
static prm_context_t studio_context(void){
    return (prm_context_t){.battery=&state.battery,.flash_ok=state.flash_ok,.transmit=studio_transmit,
        .profile=profile_usb,.profile_caps=PRM_CAP_PDP4_VALIDATE|(profile_store.available?PRM_CAP_PDP4_INSTALL:0u)|PRM_CAP_LAN_RPC|PRM_CAP_WIFI_PERSIST|PRM_CAP_ACTIVITY_MACRO|PRM_CAP_IR_EXTENDED|PRM_CAP_IR_REPEAT|PRM_CAP_PDP3|PRM_CAP_RUNTIME|PRM_CAP_BRIDGE|PRM_CAP_BRIDGE_V1|PRM_CAP_POWER_POLICY|PRM_CAP_LONG_SPACE|PRM_CAP_APPEARANCE|(wall_store.available?PRM_CAP_WALLPAPER:0u)|(profile_store.available?(PRM_CAP_PROFILE|PRM_CAP_MULTI|PRM_CAP_PROFILE_READ|PRM_CAP_PROFILE_SELECT|(profile_store.persistent?PRM_CAP_PROFILE_PERSIST:0u)):0u)};
}
static size_t lan_rpc(const uint8_t *buf,size_t n,uint8_t *out,uint32_t now){
    /* Provisioning and bridge ownership remain USB-exclusive. */
    if(!prm_lan_frame(buf,n))return 0;
    power_cpu_boost();
    prm_context_t ctx=studio_context();
    ctx.profile_caps&=~(PRM_CAP_BRIDGE|PRM_CAP_BRIDGE_V1|PRM_CAP_WIFI_PERSIST);
    memcpy(lan_parser.buf,buf,n);lan_parser.used=n;lan_parser.last_ms=now;
    remote_control=true;
    size_t reply=prm_next(&lan_parser,now,&ctx,out);
    remote_control=false;
    return reply;
}
static void lan_diagnostics(char *out,size_t n,uint32_t now){
    const prb_link_t *l=&state.wireless;
    snprintf(out,n,"{\"System\":{\"firmware\":\"0.20.2\",\"transport_core\":1,\"uptime_ms\":%lu,\"flash_bytes\":%lu,\"flash_ok\":%s,\"jedec\":\"%02X %02X %02X\"},"
        "\"Power\":{\"battery_mv\":%u,\"battery_adc_valid\":%s,\"battery_estimate_valid\":%s,\"battery_percent\":%u,\"usb_power\":%s,\"brightness\":%u,\"screen_stage\":%u,\"power_state\":\"%s\",\"dormant_entries\":%lu,\"dormant_status\":%u,\"last_dormant_wake\":%u,\"idle_timeout_s\":%lu,\"idle_after_s\":%lu,\"light_sleep_after_s\":%lu,\"deep_sleep_after_s\":%lu},"
        "\"Input\":{\"touch_ready\":%s,\"touch_irq\":%lu,\"touch_errors\":%lu,\"key_raw_mask\":%u,\"key_stable_mask\":%u},"
        "\"IR\":{\"commands_sent\":%lu,\"raw_probe_active\":%s,\"raw_rising_edges\":%lu,\"raw_falling_edges\":%lu},"
        "\"Wireless\":{\"bridge_online\":%s,\"wifi_state\":%u,\"ble_state\":%u,\"uart_replies\":%lu,\"lan_requests\":%lu,\"uart_baud\":%lu,\"uart_rx_overruns\":%lu,\"uart_hw_errors\":%lu,\"tcp_block_bytes\":%u,\"bulk_replies\":%lu,\"uart_timeouts\":%lu,\"baud_fallbacks\":%lu,\"wifi_recoveries\":%lu,\"last_wifi_error\":%lu},"
        "\"HTTP transport\":{\"tcp_roundtrips\":%lu,\"uart_rtt_last_ms\":%lu,\"uart_rtt_avg_ms\":%lu,\"uart_rtt_max_ms\":%lu,\"crc_errors\":%lu,\"format_errors\":%lu,\"frame_gaps\":%lu,\"service_gap_max_ms\":%lu,\"service_gaps_over_50ms\":%lu,"
        "\"http_completed\":%lu,\"http_failed\":%lu,\"http_last_ms\":%lu,\"http_request_ms\":%lu,\"http_send_ms\":%lu,\"http_last_bytes\":%u,\"http_outcome\":%u,\"http_busy_replies\":%lu},"
        "\"Storage\":{\"profiles_available\":%s,\"wallpapers_available\":%s,\"update_state\":\"%s\"}}",
        (unsigned long)now,(unsigned long)state.flash_bytes,state.flash_ok?"true":"false",state.jedec[0],state.jedec[1],state.jedec[2],
        state.battery.mv,state.battery.adc_ok?"true":"false",battery_estimate_valid(&state.battery)?"true":"false",state.battery.level,battery_usb_present(&state.battery)?"true":"false",state.policy.brightness,(unsigned)state.screen_stage,pr_power_state_text(state.screen_stage),
        (unsigned long)state.dormant.entries,(unsigned)state.dormant.status,(unsigned)state.dormant.last_wake,(unsigned long)state.policy.idle_s,
        (unsigned long)state.policy.dim_s,(unsigned long)state.policy.sleep_s,(unsigned long)state.policy.idle_s,
        state.touch_ready?"true":"false",(unsigned long)state.irq_count,(unsigned long)state.errors,state.keys.raw,state.keys.stable,
        (unsigned long)state.profile_sent,state.rx_probe.active?"true":"false",(unsigned long)state.rx_probe.rise,(unsigned long)state.rx_probe.fall,
        l->online?"true":"false",l->remote.wifi,l->remote.ble,(unsigned long)l->valid_replies,(unsigned long)lan_parser.ok,
        (unsigned long)(l->online?prb_current_baud(l):0u),(unsigned long)l->rx_overruns,(unsigned long)l->uart_errors,(unsigned)(prb_bulk_supported(l)?PRB_BULK_BLOCK:PRB_TCP_TX_MAX),(unsigned long)l->bulk_replies,(unsigned long)l->link_timeouts,(unsigned long)l->baud_failures,(unsigned long)lan_session.total_recoveries,(unsigned long)lan_session.last_error,
        (unsigned long)l->tcp_roundtrips,(unsigned long)l->tcp_last_ms,(unsigned long)((l->tcp_avg_q8+128u)/256u),(unsigned long)l->tcp_max_ms,
        (unsigned long)l->frame_crc_errors,(unsigned long)l->frame_format_errors,(unsigned long)l->frame_gap_resets,
        (unsigned long)lan_service_max_gap,(unsigned long)lan_service_slow_gaps,
        (unsigned long)web_service.completed,(unsigned long)web_service.failed,(unsigned long)web_service.last_elapsed_ms,
        (unsigned long)web_service.last_request_ms,(unsigned long)web_service.last_send_ms,(unsigned)web_service.last_bytes,
        (unsigned)web_service.end_reason,(unsigned long)web_service.busy_replies,
        profile_store.available?"true":"false",wall_store.available?"true":"false",pr_update_name(fw_update.state));
}
static void studio_service(void){
    prm_context_t ctx=studio_context();ctx.transmit=studio_usb_transmit;
    uint8_t response[PRM_REPLY_MAX];
    /* Binary protocol only: never route payload bytes into legacy shortcuts. */
    remote_control=true;
    for(unsigned i=0;i<128u;++i){
        uint32_t now=now_ms();
        size_t n=prm_next(&studio_parser,now,&ctx,response);
        if(n){(void)stdio_put_string((const char*)response,(int)n,false,false);continue;}
        if(studio_parser.deferred)break;
        int c=getchar_timeout_us(0);
        if(c<0)break;
        usb_activity_seen=true;last_usb_activity=now;power_cpu_boost();
        n=prm_feed(&studio_parser,(uint8_t)c,now,&ctx,response);
        if(n)(void)stdio_put_string((const char*)response,(int)n,false,false);
        if(studio_parser.deferred)break;
    }
    remote_control=false;
}
static void studio_toggle_usb(void){
    // Explicit local-only control. Discard pending stream bytes before switching.
    for(unsigned i=0;i<PRM_MAX_FRAME&&getchar_timeout_us(0)>=0;++i){}
    ir_hw_forget(&ir_hardware,PR_IR_OWNER_USB);studio_parser.used=0;studio_parser.deferred=false;profile_upload.active=false;wall_upload.active=false;state.layout_candidate=NULL;state.layout_candidate_len=0;profile_upload_changed();
    pr_usb_text_mode=!pr_usb_text_mode;state.usb_text_mode=pr_usb_text_mode;
    if(pr_usb_text_mode)puts("PicoRem text diagnostics; switch back on USB page for Studio.");
    show_page(UI_USB);
}

static void show_color(void) {
    show_page(UI_COLOR);
    puts("LCD color pattern sent; tap after release or send m/u to return.");
}
static void matrix_init(void) {
    // r0.4 wiring: column pull-ups, diode cathode at row. Only one row
    // is ever driven low; every other row is high impedance, never high.
    for(unsigned pin=8;pin<=11;++pin) {
        gpio_init(pin); gpio_set_dir(pin,GPIO_IN);
        gpio_disable_pulls(pin); gpio_put(pin,false);
    }
    for(unsigned pin=12;pin<=15;++pin) {
        gpio_init(pin); gpio_set_dir(pin,GPIO_IN);
        // PCB has external 47k pull-ups; internal pulls are a bring-up fallback.
        gpio_pull_up(pin);
    }
}
static uint16_t matrix_raw(void) {
    uint16_t mask=0;
    for(unsigned row=0;row<4;++row) {
        gpio_set_dir(8u+row,GPIO_OUT);
        sleep_us(25);
        for(unsigned col=0;col<4;++col)
            if(!gpio_get(12u+col)) mask|=(uint16_t)(1u<<(row*4u+col));
        gpio_set_dir(8u+row,GPIO_IN);
    }
    return mask;
}
static void matrix_update_raw(uint32_t now,uint16_t sampled) {
    // Track the real matrix everywhere; only normal UI pages may route IR.
    key_debounce(&state.keys,sampled,now);
    bool page_routes=pr_ui_routes_keys(diag_ui_page());
    if(page_routes!=route_enabled_before){
        route_reset();route_enabled_before=page_routes;
    }
    route_inhibit&=(uint16_t)(state.keys.raw|state.keys.stable);
    if(state.keys.presses || state.keys.releases) {
        printf("KEY down=%04X up=%04X held=%04X passed=%u/15%s\n",
            (unsigned)state.keys.presses,(unsigned)state.keys.releases,
            (unsigned)state.keys.stable,key_passed(&state.keys),
            state.keys.stable&0x8000u?" SPARE ACTIVE":"");
        if((state.keys.presses|state.keys.releases)&KEY_VALID_MASK)last_user_input=now;
        if(state.keys.presses&KEY_VALID_MASK)power_wake(now,true);
        diag_ui_keys(&state);
    }
    uint16_t presses=(uint16_t)(state.keys.presses&~route_inhibit&KEY_VALID_MASK);
    bool allowed=!manual_sleep&&state.screen_stage<PR_POWER_LIGHT_SLEEP&&page_routes&&
        !profile_upload.active&&!wall_upload.active&&!state.rx_probe.active&&
        profile_store.view.count!=0;
    if(presses&&layout_contact.active)layout_contact.invalid=true;
    if(allowed&&presses&&state.activity_running){
        // Explicit physical input takes priority over an automatic startup sequence.
        activity_stop_pending();state.activity_step=0;
        diag_ui_profile_feedback(&state);
    }
    if(!radio_route.active&&!ir_hw_owned(&ir_hardware,PR_IR_OWNER_KEY)&&(!state.down||layout_contact.invalid||!layout_contact.active))pr_key_drop_touch_repeat(&key_repeat);
    unsigned index=pr_key_repeat_scan(&key_repeat,(uint16_t)(state.keys.raw&~route_inhibit),
        (uint16_t)(state.keys.stable&~route_inhibit),presses,profile_store.view.keys,allowed,now);
    if(!allowed){
        ir_hw_forget(&ir_hardware,PR_IR_OWNER_KEY);
        pr_macro_cancel(&control_macro);
        if(!state.activity_running)pr_route_cancel(&radio_route);
        if(page_routes&&state.keys.presses&&profile_store.view.count){
            state.profile_key_notice=3;diag_ui_profile_feedback(&state);
        }
        return;
    }
    if(presses){
        for(unsigned k=0;k<PDP_KEY_COUNT;k++)if(presses&(1u<<k)){
            unsigned c=profile_store.view.keys[k];
            printf("KEY ROUTE slot=%u index=%u label=%s raw=%04X stable=%04X\n",k,c,
                   c<profile_store.view.count?pdp_label(&profile_store.view,c):"<unmapped>",
                   (unsigned)state.keys.raw,(unsigned)state.keys.stable);
        }
    }
    if(presses||key_repeat.overflow||key_repeat.unmapped){
        uint8_t before_notice=state.profile_key_notice;
        state.profile_key_notice=0;
        if(key_repeat.unmapped){state.profile_key_notice=1;state.profile_key_slot=key_repeat.unmapped_slot;}
        if(key_repeat.overflow)state.profile_key_notice=2;
        key_repeat.overflow=false;key_repeat.unmapped=false;
        if(state.profile_key_notice||before_notice)diag_ui_profile_feedback(&state);
    }
    if(index!=PDP_NO_KEY){
        /* Never treat cooldown as a rejected key. The queue head remains
         * pending until a real transmission or genuine validation error. */
        bool quiet=state.profile_tx_status==IR_TX_COOLDOWN;
        if(!quiet&&state.profile_key_notice==1){state.profile_key_notice=0;diag_ui_profile_feedback(&state);}
        uint8_t slot=key_repeat.inflight_repeat?(uint8_t)__builtin_ctz((unsigned)key_repeat.key):key_repeat.queue[key_repeat.head].slot;
        ir_status_t result=profile_send(index,slot,quiet);
        /* A radio repeat already dispatched must drain even if the key is released. */
        if(result==IR_TX_COOLDOWN&&(radio_route.active||ir_hw_owned(&ir_hardware,PR_IR_OWNER_KEY))&&key_repeat.inflight_repeat)pr_key_repeat_pin_pending(&key_repeat,slot);
        pr_key_repeat_result(&key_repeat,result,now_ms());
        if(slot==PR_KEY_TOUCH&&layout_contact.active&&layout_contact.held&&
           index==prm_get16(layout_contact.record+6)&&result!=IR_TX_COOLDOWN){
            if(result!=IR_REPLAY_SENT)layout_contact.invalid=true;
            else if(ir_hardware.paced){
                const uint8_t *p;size_t n;
                if(pdp_route(&profile_store.view,index,&p,&n)==PDP_ROUTE_IR){
                    int32_t remaining=(int32_t)(ir_hardware.next_tx-time_us_32());
                    layout_contact.due=now_ms()+(remaining>0?(uint32_t)remaining/1000u:0u);
                }
            }
        }
        /* IR cadence is in microseconds from actual frame start. Do not add a
         * generic 230/80ms delay to a protocol-defined hold interval. */
        if(result==IR_REPLAY_SENT&&key_repeat.sent&&ir_hardware.paced&&
           slot<PDP_KEY_COUNT&&key_repeat.key==(uint16_t)(1u<<slot)&&key_repeat.command==index){
            const uint8_t *p;size_t n;
            if(pdp_route(&profile_store.view,index,&p,&n)==PDP_ROUTE_IR){
                uint32_t current=time_us_32();
                int32_t remaining=(int32_t)(ir_hardware.next_tx-current);
                key_repeat.due=now_ms()+(remaining>0?(uint32_t)remaining/1000u:0u);
            }
        }
    }
}
static void matrix_update(uint32_t now){matrix_update_raw(now,matrix_raw());}
static void reset_keys(void) {
    ir_hw_forget(&ir_hardware,PR_IR_OWNER_KEY);
    pr_key_repeat_cancel(&key_repeat);
    key_reset_coverage(&state.keys);
    diag_ui_keys(&state);
    puts("Key coverage reset; release any held keys and retest.");
}
static void replay_splash(void) {
    ui_page_t previous=diag_ui_page();
    if(previous==UI_COLOR) previous=UI_HOME;
    if(state.down) contact_blocked=true;
    diag_ui_splash();
    show_page(previous);
}
static void probe_touch(void) {
    // Retry does not pulse reset: the LCD may share reset circuitry.
    state.touch_ready=touch_probe();
    dormant_touch_guard=false;
    state.down=false;
    contact_blocked=false;brightness_drag=false;control_gesture.active=false;
    consecutive_io_errors=0;
    if (!state.touch_ready) ++state.errors;
    printf("CST3530 I2C0 0x58: %s\n",
           state.touch_ready?"register access OK":"no register response");
    status_dirty=true;
}
static void remap(void) {
    state.mapped=state.have_sample &&
        touch_map(state.sample,state.transform,&state.x,&state.y);
    printf("Mapping swap=%u mirror_x=%u mirror_y=%u\n",
           (unsigned)state.transform.swap_xy,(unsigned)state.transform.mirror_x,
           (unsigned)state.transform.mirror_y);
    diag_ui_clear_touch();
    status_dirty=true;
}
/* Preserve selection identity across a gesture: USB profile transfers may
 * mutate the directory even while the displayed library page stays open. */
static uint32_t directory_signature(void){
    uint32_t hash=2166136261u;
    for(unsigned i=0;i<profile_store.dir.capacity;++i){
        const pdp_entry_t *e=&profile_store.dir.entries[i];
        hash=(hash^(uint32_t)e->used)*16777619u;
        if(e->used){hash=(hash^e->generation)*16777619u;hash=(hash^e->view.crc)*16777619u;}
    }
    return hash;
}
static void open_selected_profile(bool start){
    unsigned slot=diag_ui_profile_selected();bool changed=slot!=profile_store.dir.selected;
    if(!profile_upload.active&&!wall_upload.active&&pdp_store_select(&profile_store,slot)){
        if(changed)active_changed();
        else if(!state.prefs.active_known&&profile_store.view.version2)active_remember();
        show_page(UI_PROFILE);
        if(start&&profile_store.view.kind&&!state.activity_running)activity_start_slot(slot,false,now_ms());
    }
}
static bool layout_contact_current(void){
    return layout_contact.active&&!layout_contact.invalid&&!contact_blocked&&
        gesture_epoch==ui_epoch&&gesture_crc==profile_store.view.crc&&
        gesture_generation==profile_store.view.generation&&diag_ui_layout_active()&&
        !profile_upload.active&&!wall_upload.active&&state.screen_stage<PR_POWER_LIGHT_SLEEP;
}
static void layout_enqueue(pdp4_input_event_t e){
    if(e.command>=profile_store.view.count||state.activity_running)return;
    if(!pr_key_enqueue_kind(&key_repeat,e.command,PR_KEY_TOUCH,e.repeat)){
        state.profile_key_notice=2;diag_ui_profile_feedback(&state);
    }else state.profile_key_notice=0;
}
/* The 16th matrix position is unpopulated and can read active.
 * Match the physical dispatcher's KEY_VALID_MASK in BOTH contact paths. */
static bool layout_physical_busy(void){
    return ((state.keys.raw|state.keys.stable)&KEY_VALID_MASK)!=0u;
}
static void layout_contact_move_step(int hit,unsigned x,unsigned y,uint32_t now){
    bool ready=!state.activity_running&&!key_repeat.count&&!key_repeat.inflight&&
        !radio_route.active&&!layout_physical_busy();
    layout_enqueue(pdp4_input_move(&layout_contact,hit,x,y,now,ready));
}
static void layout_contact_release_step(int hit,unsigned x,unsigned y,uint32_t now){
    if(!pdp4_input_is_pad(&layout_contact)||!layout_physical_busy())
        layout_enqueue(pdp4_input_release(&layout_contact,hit,x,y,now));
}
/* During an actual captured pad gesture defer periodic canvas/status
 * refresh. The normal battery strip and immediate error feedback remain
 * independent. On release/cancellation the deferred refresh runs. */
static bool layout_pad_active(void){
    return state.down&&layout_contact.active&&!layout_contact.invalid&&
        pdp4_input_is_pad(&layout_contact);
}
/* A freshly queued first pad event must not wait behind periodic LCD
 * work or the next 5ms matrix timer. Use the SAME scanner/dispatcher
 * (therefore the same physical-key priority, routes and IR cooldown).
 * Never extra-scan a busy queue or spin on a pending radio/cooldown. */
static bool layout_pad_dispatch_new(bool pad_before,unsigned queued_before,uint32_t *last_keys){
    if(queued_before||!key_repeat.count||key_repeat.inflight||radio_route.active||
       layout_physical_busy()||key_repeat.queue[key_repeat.head].slot!=PR_KEY_TOUCH||
       (!pad_before&&!layout_pad_active()))return false;
    *last_keys=now_ms();matrix_update(*last_keys);
    return true;
}
static void profile_control_release(uint32_t now){
    pr_touch_gesture_t g=control_gesture;control_gesture.active=false;
    diag_ui_touch_feedback(0,0,false);
    if(layout_contact.active){
        bool current=layout_contact_current()&&g.active&&!g.invalid;
        int hit=layout_contact.hit;
        if(current){
            int end=diag_ui_layout_hit(g.x,g.y);
            bool pad=pdp4_input_is_pad(&layout_contact);
            layout_contact_release_step(end,g.x,g.y,now);
            if(!pad&&!layout_contact.invalid&&pr_gesture_result(&g)==0&&hit==end){
                ui_action_t action=diag_ui_layout_release(hit,g.x,g.y,&state);
                bool active=activity.active==profile_store.dir.selected;
                if(action==UI_ACTION_LAYOUT_ACTIVITY_START&&!active&&!activity.running)activity_start_slot(profile_store.dir.selected,false,now);
                else if(action==UI_ACTION_LAYOUT_ACTIVITY_STOP&&active&&!activity.running)activity_start_slot(profile_store.dir.selected,true,now);
                route_page_change(gesture_page,diag_ui_page());
            }else if(hit==PDP4_HIT_NONE&&g.y0>=24u&&g.y0<288u&&g.y>=24u&&g.y<288u&&pr_gesture_result(&g)>0){
                (void)diag_ui_swipe((int)g.x-g.x0,(int)g.y-g.y0,&state);
            }
            status_dirty=true;
        }
        pdp4_input_cancel(&layout_contact);
        if(!radio_route.active&&!ir_hw_owned(&ir_hardware,PR_IR_OWNER_KEY))pr_key_drop_touch_repeat(&key_repeat);
        return;
    }
    if(gesture_page==UI_STORAGE&&g.active){
        bool dragging=storage_dragging;storage_dragging=false;
        if(contact_blocked||g.invalid||diag_ui_page()!=UI_STORAGE||gesture_epoch!=ui_epoch||state.screen_stage>=PR_POWER_LIGHT_SLEEP)return;
        if(dragging){diag_ui_storage_scroll((int)storage_drag_y-g.y,&state);return;}
        if(!g.moved){(void)diag_ui_tap(g.x0,g.y0,&state);route_page_change(UI_STORAGE,diag_ui_page());status_dirty=true;}
        return;
    }
    if(contact_blocked||!g.active||diag_ui_page()!=gesture_page||gesture_epoch!=ui_epoch||
       profile_upload.active||wall_upload.active||state.screen_stage>=PR_POWER_LIGHT_SLEEP)return;
    if(gesture_page==UI_LAYOUT_PREVIEW){
        if(pr_gesture_result(&g)==0){
            diag_ui_preview_release(g.x0,g.y0,g.x,g.y,&state);
            route_page_change(gesture_page,diag_ui_page());status_dirty=true;
        }
        return;
    }
    bool profile=gesture_page==UI_PROFILE;
    if(profile?(profile_store.view.crc!=gesture_crc||profile_store.view.generation!=gesture_generation):
        directory_signature()!=gesture_directory)return;
    int gesture=profile?pr_gesture_result(&g):pr_library_gesture_result(&g);
    if(gesture>0){(void)diag_ui_swipe((int)g.x-g.x0,(int)g.y-g.y0,&state);return;}
    if(gesture<0)return;
    ui_action_t action=diag_ui_tap(g.x0,g.y0,&state);
    route_page_change(gesture_page,diag_ui_page());
    if(action==UI_ACTION_PROFILE_OPEN||action==UI_ACTION_PROFILE_START)open_selected_profile(action==UI_ACTION_PROFILE_START);
    else if(action==UI_ACTION_ACTIVITY_RUN)activity_toggle(now);
    else if(action==UI_ACTION_PROFILE_SEND){
        unsigned index=diag_ui_profile_selected();
        if(index<profile_store.view.count){
            state.profile_key_notice=0;
            if(!pr_key_enqueue(&key_repeat,(uint8_t)index,PR_KEY_TOUCH)){
                state.profile_key_notice=2;diag_ui_profile_feedback(&state);
            }
        }
    }
    status_dirty=true;
}
/* True means the report has been consumed by sleep/wake handling.
 * A still-held Sleep Now touch is suppressed until release; a fresh
 * touch in light sleep wakes the current page without activating a control. */
static bool power_touch_sleep_step(touch_result_t result,uint32_t now,bool irq_high){
    if(dormant_touch_guard){
        if(result==TOUCH_POINT){
            dormant_touch_at=now;contact_blocked=true;
        }else if((result==TOUCH_RELEASE||((uint32_t)(now-dormant_touch_at)>=140u&&
                  result!=TOUCH_IO_ERROR&&result!=TOUCH_BAD_FRAME))&&irq_high){
            dormant_touch_guard=false;contact_blocked=false;
        }
    }
    if(state.screen_stage!=PR_POWER_LIGHT_SLEEP)return false;
    if(result==TOUCH_POINT&&!dormant_touch_guard){
        last_user_input=now;
        (void)power_wake(now,true);
        state.down=true;last_contact=now_ms();last_user_input=last_contact;
    }
    return true;
}
/* Core 0 exclusively owns IR hardware and this scratch waveform. Network
 * service remains on core 1. Only a local single-contact touch can start. */
static bool blaster_conflict(void){
    return pr_update_active(&fw_update)||fw_install_pending||control_macro.active||
        radio_route.active||profile_upload.active||wall_upload.active||
        activity.running||state.activity_running||state.rx_probe.active||
        key_repeat.count||key_repeat.inflight;
}
static ir_status_t blaster_send(const ir_code_t *code,void *ctx){
    (void)ctx;power_cpu_boost();return ir_hw_send_async(&ir_hardware,code,IR_REPLAY_SENT,false,PR_IR_OWNER_BLASTER,state.blaster.processed);
}
static uint32_t blaster_clock(void *ctx){(void)ctx;return now_ms();}
static void blaster_tick(uint32_t now){
    if(!pr_blaster_running(&state.blaster)){ir_hw_forget(&ir_hardware,PR_IR_OWNER_BLASTER);return;}
    if(diag_ui_page()!=UI_IR_BLASTER||!state.touch_ready||state.screen_stage>=PR_POWER_LIGHT_SLEEP||blaster_conflict()){
        ir_hw_forget(&ir_hardware,PR_IR_OWNER_BLASTER);pr_blaster_stop(&state.blaster);status_dirty=true;
    }else{
        static ir_code_t scratch;
        if(pr_blaster_step(&state.blaster,now,&scratch,blaster_send,blaster_clock,NULL))status_dirty=true;
    }
    if(!pr_blaster_running(&state.blaster))last_input=now_ms();
}
static void update_touch(uint32_t now,touch_result_t result,touch_sample_t sample,uint32_t irq) {
    if(!state.touch_ready||!pr_power_touch_enabled(state.screen_stage))return;
    if (irq!=state.irq_count) {
        state.irq_count=irq;
        status_dirty=true;
    }
    if(result==TOUCH_NONE){if(touch_empty_reports<255u)++touch_empty_reports;}
    else touch_empty_reports=0;
    if (result==TOUCH_IO_ERROR || result==TOUCH_BAD_FRAME) {
        control_gesture.invalid=true;layout_contact.invalid=true;diag_ui_touch_feedback(0,0,false);
        ++state.errors;
        status_dirty=true;
        if (result==TOUCH_IO_ERROR && ++consecutive_io_errors>=8u) {
            state.touch_ready=false;
            state.down=false;dormant_touch_guard=false;
            contact_blocked=false;brightness_drag=false;
            puts("Touch I2C failed repeatedly; send t to retry.");
            return;
        }
        if (result==TOUCH_BAD_FRAME) {
            consecutive_io_errors=0;
            if ((uint32_t)(now-last_log)>=200u) {
                puts("CST3530 invalid frame/checksum; check touch wiring.");
                last_log=now;
            }
        }
    } else {
        consecutive_io_errors=0;
    }
    if(power_touch_sleep_step(result,now,gpio_get(19)))return;
    if (result!=TOUCH_POINT) {
        // Acknowledging a report may leave no new frame between updates;
        // treat sustained report silence (not a single empty read) as UP.
        bool irq_high=gpio_get(19);
        bool cancelled=state.down&&((uint32_t)(now-last_contact)>=200u)&&
            ((result==TOUCH_NONE&&touch_empty_reports>=2u&&!irq_high)||result==TOUCH_IO_ERROR||result==TOUCH_BAD_FRAME);
        if(cancelled){control_gesture.invalid=true;layout_contact.invalid=true;}
        if (state.down && (pr_touch_release(result,now-last_contact,touch_empty_reports,irq_high)||cancelled)) {
            state.down=false;
            profile_control_release(now);
            contact_blocked=false;brightness_drag=false;
            status_dirty=true;
            puts("TOUCH UP");
        }
        return;
    }
    const bool first=!state.down;
    const bool moved=!state.have_sample || sample.x!=state.sample.x ||
                     sample.y!=state.sample.y;
    state.sample=sample;
    state.have_sample=true;
    state.down=true;
    last_contact=now;last_user_input=now;
    state.mapped=touch_map(sample,state.transform,&state.x,&state.y);
    if (first || moved) status_dirty=true;
    if (first || (moved && (uint32_t)(now-last_log)>=80u)) {
        if (state.mapped)
            printf("TOUCH %s raw=%u,%u mapped=%u,%u count=%u pressure=%u\n",
                   first?"DOWN":"MOVE",(unsigned)sample.x,(unsigned)sample.y,
                   (unsigned)state.x,(unsigned)state.y,(unsigned)sample.count,
                   (unsigned)sample.pressure);
        else
            printf("TOUCH raw=%u,%u outside portrait bounds; try s/x/y\n",
                   (unsigned)sample.x,(unsigned)sample.y);
        last_log=now;
    }
    if(first&&power_wake(now,true)){contact_blocked=true;return;}
    if(!state.mapped||contact_blocked||dormant_touch_guard){if(control_gesture.active){control_gesture.invalid=true;layout_contact.invalid=true;diag_ui_touch_feedback(0,0,false);}return;}
    ui_page_t before=diag_ui_page();
    if(before==UI_STORAGE){
        if(first&&sample.count==1u){
            pr_gesture_begin(&control_gesture,state.x,state.y);gesture_page=before;gesture_epoch=ui_epoch;
            storage_dragging=false;storage_drag_y=state.y;storage_drag_at=now;
        }else if(control_gesture.active&&gesture_page==UI_STORAGE){
            pr_gesture_move(&control_gesture,state.x,state.y,sample.count==1u);
            int dx=(int)state.x-control_gesture.x0,dy=(int)state.y-control_gesture.y0;
            unsigned ax=(unsigned)(dx<0?-dx:dx),ay=(unsigned)(dy<0?-dy:dy);
            if(!control_gesture.invalid&&control_gesture.y0>=65u&&control_gesture.y0<282u){
                if(!storage_dragging&&ay>=9u&&ay>ax)storage_dragging=true;
                if(storage_dragging&&(uint32_t)(now-storage_drag_at)>=32u){
                    diag_ui_storage_scroll((int)storage_drag_y-state.y,&state);storage_drag_y=state.y;storage_drag_at=now;
                }
            }
        }else if(first)contact_blocked=true;
        return;
    }
    if(before==UI_PROFILE&&diag_ui_layout_active()){
        if(first&&sample.count==1u&&!profile_upload.active&&!wall_upload.active){
            pr_gesture_begin(&control_gesture,state.x,state.y);
            gesture_page=before;gesture_epoch=ui_epoch;gesture_crc=profile_store.view.crc;gesture_generation=profile_store.view.generation;
            int hit=diag_ui_layout_hit(state.x,state.y);uint8_t record[PDP4_WIDGET_BYTES];
            bool has=diag_ui_layout_widget(hit,record);
            pdp4_input_begin(&layout_contact,hit,has?record:NULL,state.x,state.y,now);
            diag_ui_touch_feedback(state.x,state.y,true);
        }else if(layout_contact.active){
            pr_gesture_move(&control_gesture,state.x,state.y,sample.count==1u);
            if(!layout_contact_current()||control_gesture.invalid)layout_contact.invalid=true;
            layout_contact_move_step(diag_ui_layout_hit(state.x,state.y),state.x,state.y,now);
            if(layout_contact.invalid||(!layout_contact.has_widget&&control_gesture.moved))diag_ui_touch_feedback(0,0,false);
        }else if(first)contact_blocked=true;
        return;
    }
    if(before==UI_PROFILE||before==UI_DEVICES||before==UI_ACTIVITIES||before==UI_LAYOUT_PREVIEW){
        if(first&&sample.count==1u){
            pr_gesture_begin(&control_gesture,state.x,state.y);
            gesture_page=before;gesture_directory=directory_signature();
            gesture_crc=profile_store.view.crc;gesture_generation=profile_store.view.generation;gesture_epoch=ui_epoch;
            if(!profile_upload.active&&!wall_upload.active)diag_ui_touch_feedback(state.x,state.y,true);
        }else if(control_gesture.active){
            pr_gesture_move(&control_gesture,state.x,state.y,sample.count==1u);
            if(before==UI_LAYOUT_PREVIEW&&diag_ui_preview_hit(control_gesture.x0,control_gesture.y0)!=diag_ui_preview_hit(state.x,state.y))control_gesture.invalid=true;
            if(control_gesture.moved||control_gesture.invalid)diag_ui_touch_feedback(0,0,false);
        }else if(first)contact_blocked=true;
        return;
    }
    control_gesture.active=false;
    if(brightness_drag){
        if((before==UI_BRIGHTNESS||before==UI_POWER_SETTINGS)&&sample.count==1u)brightness_set(pr_brightness_from_x(state.x));
        else brightness_drag=false;
        return;
    }
    if(first) {
        if(sample.count!=1u&&before!=UI_TOUCH){contact_blocked=true;return;}
        ui_action_t action=diag_ui_tap(state.x,state.y,&state);
        route_page_change(before,diag_ui_page());
        if(action==UI_ACTION_BLASTER_OPEN){
            contact_blocked=true;
            pr_blaster_prepare(&state.blaster);
            show_page(UI_IR_BLASTER);
            return;
        }
        if(action>=UI_ACTION_BLASTER_REGION&&action<=UI_ACTION_BLASTER_EXIT){
            contact_blocked=true;
            if(action==UI_ACTION_BLASTER_EXIT){pr_blaster_stop(&state.blaster);show_page(UI_SYSTEM);return;}
            if(action==UI_ACTION_BLASTER_REGION)pr_blaster_region(&state.blaster,!state.blaster.eu);
            else if(action==UI_ACTION_BLASTER_START){
                if(blaster_conflict())state.blaster.status=PR_BLASTER_BUSY;
                else pr_blaster_start(&state.blaster,now);
            }else if(action==UI_ACTION_BLASTER_STOP){ir_hw_forget(&ir_hardware,PR_IR_OWNER_BLASTER);pr_blaster_stop(&state.blaster);}
            last_input=now;status_dirty=true;return;
        }
        if(action==UI_ACTION_ACTIVITY_END){contact_blocked=true;activity_end_global(now);return;}
        if(action==UI_ACTION_PROFILE_RENAME){
            contact_blocked=true;
            const ui_delete_target_t *target=diag_ui_delete_target();
            /* Rename reuses the upload scratch; invalidate before writing. */
            if(!power_commit_busy()){state.layout_candidate=NULL;state.layout_candidate_len=0;}
            uint16_t r=power_commit_busy()?PRM_BUSY:
                pdp_store_rename(&profile_store,target->slot,target->generation,target->id,diag_ui_osk_text(),
                                 profile_upload.bytes,sizeof profile_upload.bytes);
            if(r==PRM_OK){
                state.profile=&profile_store.view;state.profile_dispatch_valid=false;state.profile_key_notice=0;
                if(activity.active==target->slot&&activity.active_generation==target->generation)
                    activity.active_generation=profile_store.dir.entries[target->slot].generation;
                activity_sync();
            }
            diag_ui_rename_result(&state,r);
            route_page_change(UI_OSK,diag_ui_page());return;
        }
        if(action==UI_ACTION_PROFILE_DELETE){
            contact_blocked=true;
            const ui_delete_target_t *target=diag_ui_delete_target();
            bool selected=target->slot==profile_store.dir.selected;
            bool had_active=profile_store.view.count!=0;
            uint16_t r=power_commit_busy()?PRM_BUSY:pdp_store_delete(&profile_store,target->slot,target->generation,target->id);
            if(r==PRM_OK&&selected){pdp_store_deselect(&profile_store);active_changed();}
            else if(r==PRM_OK&&!had_active&&state.prefs.active_known)pdp_store_deselect(&profile_store);
            diag_ui_delete_result(&state,r);return;
        }
        if(action==UI_ACTION_BRIGHT_SLIDER){
            if(sample.count==1u){brightness_drag=true;brightness_set(pr_brightness_from_x(state.x));}
            else contact_blocked=true;
            return;
        }
        if(action==UI_ACTION_BRIGHT_DOWN||action==UI_ACTION_BRIGHT_UP){
            contact_blocked=true;
            brightness_set(pr_brightness_step(state.policy.brightness,action==UI_ACTION_BRIGHT_UP));return;
        }
        if((action>=UI_ACTION_DIM_NEXT&&action<=UI_ACTION_IDLE_NEXT)||
           (action>=UI_ACTION_DIM_PREV&&action<=UI_ACTION_IDLE_PREV)){
            contact_blocked=true;
            bool forward=action>=UI_ACTION_DIM_NEXT&&action<=UI_ACTION_IDLE_NEXT;
            unsigned field=(unsigned)(action-(forward?UI_ACTION_DIM_NEXT:UI_ACTION_DIM_PREV));
            if(pr_policy_step(&state.policy,field,forward))power_policy_changed(false);
            return;
        }
        if(action==UI_ACTION_WALL_SELECT){
            contact_blocked=true;
            if(wall_upload.active)return;
            unsigned slot=diag_ui_wall_selected();
            if(slot!=PR_WALL_NONE&&!pr_wall_present(&wall_store,slot))return;
            state.prefs.wallpaper=(uint8_t)slot;settings_dirty();
            show_page(slot==PR_WALL_NONE?UI_WALLPAPER:UI_WALL_PREVIEW);return;
        }
        if(action==UI_ACTION_THEME_SELECT){
            contact_blocked=true;
            unsigned selected=diag_ui_theme_selected();
            if(selected<PR_THEME_COUNT&&selected!=state.prefs.theme){
                state.prefs.theme=(uint8_t)selected;settings_dirty();diag_ui_open(UI_THEME,&state);
            }
            return;
        }
        if(action==UI_ACTION_BOOT_TOGGLE){
            contact_blocked=true;state.prefs.startup_animation=!state.prefs.startup_animation;
            settings_dirty();diag_ui_settings_refresh(&state);return;
        }
        if(action==UI_ACTION_PREF_DEFAULTS){
            contact_blocked=true;
            bool fitted=state.prefs.battery_fitted;
            pr_ui_preferences_t previous=state.prefs;
            state.prefs=pr_ui_defaults();state.prefs.battery_fitted=fitted;
            state.prefs.battery_gain_permille=previous.battery_gain_permille;
            state.prefs.active_known=previous.active_known;memcpy(state.prefs.active_id,previous.active_id,16);
            state.policy=pr_policy_default();settings_dirty();show_page(UI_MENU_MORE);return;
        }
        if(action>=UI_ACTION_LAN_START&&action<=UI_ACTION_UPDATE_INSTALL){
            contact_blocked=true;
            if(action==UI_ACTION_LAN_START){if(!lan_local_start(now))pr_lan_fail(&lan_session,0x50570206u);}
            else if(action==UI_ACTION_LAN_STOP){
                if(!studio_wireless&&!radio_route.active){update_cancel_local(now);lan_access_key=0;pr_lan_stop(&lan_session,now);}
            }else if(action==UI_ACTION_WIFI_FORGET){(void)network_forget(now);}
            else if(action==UI_ACTION_UPDATE_ARM){
                if(!update_connecting&&!pr_update_active(&fw_update)){
                    const char *block=update_preflight();
                    if(!block){
                        route_reset();pr_update_job_clear(&fw_job);update_owned_lan=update_owned_lan||lan_session.stage!=PR_LAN_READY;
                        if(lan_session.stage==PR_LAN_READY){pr_update_arm(&fw_update,update_token(now),now);update_connecting=false;}
                        else if(lan_local_start(now)){update_connecting=true;pr_update_cancel(&fw_update);}
                        else {update_owned_lan=false;pr_update_fail(&fw_update,"wifi_unavailable");}
                    }
                    network_ui_sync();show_page(UI_UPDATE);return;
                }
            }else if(action==UI_ACTION_UPDATE_CANCEL){update_cancel_local(now);show_page(UI_WIFI_INFO);return;}
            else if(action==UI_ACTION_UPDATE_INSTALL&&fw_update.state==PR_UPDATE_READY&&!fw_install_pending&&battery_usb_present(&state.battery)){
                /* Drain the last HTTP response before installing; the
                   user does not have to time a tap between UART polls. */
                fw_install_pending=true;fw_install_at=now;

            }
            network_ui_sync();diag_ui_status(&state);status_dirty=true;return;
        }
        if(action>=UI_ACTION_BT_SAVED&&action<=UI_ACTION_BT_RECONNECT){
            PR_NET_LEASE;
            contact_blocked=true;prb_link_t *l=&state.wireless;
            if(studio_wireless||bt_intent||bt_bonds.action){status_dirty=true;return;}
            if(!l->enabled)prb_hw_open(l,now_ms());
            else if(l->sleeping&&!l->pending)(void)prb_request(l,PRB_HELLO,NULL,0,now_ms());
            uint8_t op=action==UI_ACTION_BT_SAVED?PR_BONDS_LIST:action==UI_ACTION_BT_FORGET?PR_BONDS_FORGET:PR_BONDS_RECONNECT;
            (void)pr_bond_begin(&bt_bonds,l,op,diag_ui_bt_selected(),now_ms());
            status_dirty=true;return;
        }
        if(action>=UI_ACTION_BT_SCAN&&action<=UI_ACTION_BT_AUTH){
            PR_NET_LEASE;
            contact_blocked=true;prb_link_t *l=&state.wireless;
            if(action==UI_ACTION_BT_STOP&&!l->enabled){l->peer_loaded=0;status_dirty=true;return;}
            if(studio_wireless){status_dirty=true;return;}
            if(bt_bonds.action){
                if(action!=UI_ACTION_BT_STOP){status_dirty=true;return;}
                pr_bond_finish(&bt_bonds,l,0);
            }
            if(!bt_intent){
                if(action==UI_ACTION_BT_SCAN)bt_intent=PRB_BLE_SCAN;
                else if(action==UI_ACTION_BT_ADV)bt_intent=PRB_BLE_PAIR_ADV;
                else if(action==UI_ACTION_BT_STOP){bt_intent=PRB_BLE_OFF;l->peer_loaded=0;l->detail.peer_count=0;}
                else if(action==UI_ACTION_BT_PAIR){
                    uint8_t i=diag_ui_bt_selected();if(i>=l->peer_loaded)return;
                    bt_intent=PRB_BLE_PAIR;bt_data[0]=l->peers[i].type;memcpy(bt_data+1,l->peers[i].addr,6);bt_len=7;
                }else if(action==UI_ACTION_BT_AUTH){
                    bt_intent=PRB_BLE_AUTH;bt_data[0]=l->detail.auth;prb_put32(bt_data+1,diag_ui_bt_value());bt_len=5;
                }
                if(!l->enabled)prb_hw_open(l,now_ms());
                else if(l->sleeping&&!l->pending)(void)prb_request(l,PRB_HELLO,NULL,0,now_ms());
            }
            status_dirty=true;return;
        }
        if(action>=UI_ACTION_BRIDGE_LINK&&action<=UI_ACTION_BRIDGE_SLEEP){
            PR_NET_LEASE;
            contact_blocked=true;
            prb_link_t *l=&state.wireless;
            const uint32_t now=now_ms();
            if(studio_wireless){status_dirty=true;return;}
            if(pr_lan_requested(&lan_session)){
                /* Manual bridge shutdown must cancel automatic LAN recovery. */
                if((action==UI_ACTION_BRIDGE_LINK&&l->enabled)||
                   (action==UI_ACTION_BRIDGE_SLEEP&&!l->sleeping)||
                   (action==UI_ACTION_BRIDGE_POWER&&l->remote.power==PRB_ACTIVE)||
                   action==UI_ACTION_BRIDGE_WIFI){
                    update_cancel_local(now);lan_access_key=0;pr_lan_stop(&lan_session,now);network_ui_sync();
                    status_dirty=true;return;
                }
            }
            if(action==UI_ACTION_BRIDGE_LINK){
                if(!l->enabled)prb_hw_open(l,now);
                else {l->close_requested=true;l->queued_op=0;}
            }else if(action==UI_ACTION_BRIDGE_SLEEP){
                if(l->sleeping)(void)prb_local_queue(l,PRB_HELLO,0,0);
                else if(l->online&&(l->remote.caps&PRB_CAP_LIGHT_SLEEP))
                    (void)prb_local_queue(l,PRB_POWER,PRB_LIGHT_SLEEP,1);
            }else if(l->online&&!l->sleeping){
                uint8_t op=0,value=0,n=0;
                switch(action){
                    case UI_ACTION_BRIDGE_POWER:
                        op=PRB_POWER;value=l->remote.power==PRB_ACTIVE?PRB_STANDBY:PRB_ACTIVE;n=1;break;
                    case UI_ACTION_BRIDGE_WIFI:
                        op=(l->remote.wifi==PRB_SCANNING||l->remote.wifi==PRB_CONNECTING||l->remote.wifi==PRB_CONNECTED)?PRB_WIFI_OFF:PRB_WIFI_SCAN;break;
                    case UI_ACTION_BRIDGE_BLE:
                        op=(l->remote.ble==PRB_SCANNING||l->remote.ble==PRB_ADVERTISING||l->remote.ble==PRB_STARTING||l->remote.ble==PRB_CONNECTING||l->remote.ble==PRB_CONNECTED)?PRB_BLE_OFF:PRB_BLE_SCAN;break;
                    case UI_ACTION_BRIDGE_ADV:
                        op=(l->remote.ble==PRB_ADVERTISING||l->remote.ble==PRB_SCANNING||l->remote.ble==PRB_STARTING||l->remote.ble==PRB_CONNECTING||l->remote.ble==PRB_CONNECTED)?PRB_BLE_OFF:PRB_BLE_ADV;break;
                    case UI_ACTION_BRIDGE_RGB:{
                        static uint8_t test_color;
                        test_color=(uint8_t)(test_color%((l->remote.caps&PRB_CAP_CONNECTIONS)?6u:3u)+1u);
                        op=PRB_RGB;value=test_color;n=1;break;}
                    default:break;
                }
                if(op)(void)prb_local_queue(l,op,value,n);
            }
            status_dirty=true;return;
        }
        if(action==UI_ACTION_DISPLAY_BUS_TOGGLE){contact_blocked=true;display_use_safe_bus(!display_safe_bus());diag_ui_open(UI_DISPLAY,&state);return;}
        if(action==UI_ACTION_TOUCH_RETRY){
            contact_blocked=true;probe_touch();
            if(state.touch_ready){state.down=true;contact_blocked=true;last_contact=now_ms();}
            diag_ui_status(&state);return;
        }
        if(action==UI_ACTION_CPU_TOGGLE){
            contact_blocked=true;
            if(state.cpu.available){state.prefs.cpu_fixed=!state.prefs.cpu_fixed;power_cpu_boost();settings_dirty();diag_ui_open(UI_POWER_MENU,&state);}
            return;
        }
        if(action==UI_ACTION_POLICY_SAVE){contact_blocked=true;power_save_local();return;}
        if(action==UI_ACTION_POLICY_SLEEP){
            contact_blocked=true;
            if(power_hold()){state.policy_notice=4;diag_ui_settings_refresh(&state);}
            else{manual_sleep=true;power_tick(now);}
            return;
        }
        if(action==UI_ACTION_PROFILE_OPEN||action==UI_ACTION_PROFILE_START){
            contact_blocked=true;
            open_selected_profile(action==UI_ACTION_PROFILE_START);
            return;
        }
        if(action==UI_ACTION_ACTIVITY_RUN){contact_blocked=true;activity_toggle(now_ms());return;}
        if(action==UI_ACTION_PROFILE_SEND){
            contact_blocked=true;
            unsigned index=diag_ui_profile_selected();
            if(index<profile_store.view.count){
                state.profile_key_notice=0;
                if(!pr_key_enqueue(&key_repeat,(uint8_t)index,PR_KEY_TOUCH)){
                    state.profile_key_notice=2;diag_ui_profile_feedback(&state);
                }
            }
            return;
        }
        if(action==UI_ACTION_IR_LOOP_VIEW){
            contact_blocked=true;
            if(!state.rx_probe.active){
                state.loop_view=!state.loop_view;
                state.loop.detail=PR_LOOP_OVERVIEW;
                diag_ui_open(UI_IR,&state);
            }
            return;
        }
        if(action==UI_ACTION_IR_LOOP_OPEN||action==UI_ACTION_IR_LOOP_COVER){
            contact_blocked=true;rx_loop_start(action==UI_ACTION_IR_LOOP_COVER?1u:0u);return;
        }
        if(action==UI_ACTION_IR_LOOP_DETAIL){
            contact_blocked=true;
            if(!state.rx_probe.active){
                if(state.loop.detail<PR_LOOP_FREQ_COUNT)state.loop.detail=PR_LOOP_OVERVIEW;
                else if(state.y>=92u&&state.y<224u)state.loop.detail=(uint8_t)((state.y-92u)/22u);
                diag_ui_open(UI_IR,&state);
            }
            return;
        }
        if(action==UI_ACTION_IR_PROBE_TOGGLE){
            contact_blocked=true;
            if(state.rx_probe.active)rx_stop();else if(!state.loop_view)rx_start();
            return;
        }
        if(action==UI_ACTION_RAW_DETAIL){
            contact_blocked=true;state.rx_probe.detail_view=!state.rx_probe.detail_view;
            diag_ui_rx_probe(&state);return;
        }
        if(action==UI_ACTION_IR_PROBE_BACK){
            contact_blocked=true;show_page(UI_DIAGNOSTICS);return;
        }
        if(action==UI_ACTION_STUDIO_REPLAY) {
            contact_blocked=true;
            if(state.studio_code_valid)(void)studio_transmit(&studio_code,NULL);
            return;
        }
        if(action==UI_ACTION_USB_MODE){
            contact_blocked=true;studio_toggle_usb();return;
        }
        if(action==UI_ACTION_CLEAR_TOUCH) {
            diag_ui_clear_touch(); contact_blocked=true; return;
        }
        if(action==UI_ACTION_CLEAR_KEYS) {
            reset_keys(); contact_blocked=true; return;
        }
        if(action==UI_ACTION_BAT_CAL_APPLY||action==UI_ACTION_BAT_CAL_RESET){
            contact_blocked=true;
            uint16_t gain=0;
            if(action==UI_ACTION_BAT_CAL_APPLY){
                /* Fresh median read using the current stable physical voltage.
                 * Never use cached ADC data if the latest read failed. */
                power_read_pins();power_read_adc();
                if(!battery_calibration_ready(&state.battery)||
                    !battery_meter_gain(state.battery.raw,diag_ui_battery_meter_mv(),&gain)){
                    diag_ui_power(&state);return;
                }
            }
            state.prefs.battery_gain_permille=gain;
            state.battery.gain_permille=gain;
            power_filter.filter_valid=false;
            power_read_adc();
            settings_dirty();
            show_page(UI_POWER);
            power_save_local();
            return;
        }
        if(action==UI_ACTION_CONFIRM_BATTERY) {
            toggle_cell(); contact_blocked=true; return;
        }
        if(action==UI_ACTION_REPLAY_SPLASH) {
            replay_splash(); contact_blocked=true; return;
        }
        if(before!=diag_ui_page()) {
            contact_blocked=true;
            status_dirty=true;
            return;
        }
    }
    if((first || moved) && before==UI_TOUCH) diag_ui_mark(state.x,state.y);
}

/* A USB host (including suspended hosts/power-only chargers) must not be
 * disconnected by the timer. A fitted-cell preference is not a hardware
 * signal; only stable no-VBUS/charge pins and no USB SOF establish battery. */
static bool power_battery_only(void){
    return battery_usb_state(&state.battery)==PR_USB_BATTERY&&
        state.battery.raw_pins==0u&&gpio_get(25)&&gpio_get(20)&&gpio_get(22);
}
/* Called with the network lease held. Preserve active TCP requests and
 * profile/wallpaper/firmware uploads. An idle listener is not a perpetual
 * power lock; send the existing WIFI_OFF then allow normal modem close.
 * A 15-second quiet interval also protects multi-request Studio reads. */
static void power_lan_idle_tick(uint32_t now,bool lan){
    if(web_service.id||web_service.completed!=lan_observed_completed||
       web_service.failed!=lan_observed_failed||studio_wireless||
       profile_upload.active||wall_upload.active||pr_update_active(&fw_update)){
        lan_last_use=now;
        lan_observed_completed=web_service.completed;lan_observed_failed=web_service.failed;
    }
    if(state.screen_stage!=PR_POWER_LIGHT_SLEEP||!power_battery_only()||
       !pr_power_deep_due(&state.policy,now-last_input)){
        deep_draining=false;return;
    }
    if(studio_wireless||update_connecting||fw_install_pending||pr_update_active(&fw_update)||
       radio_route.active||radio_lease_valid||profile_upload.active||wall_upload.active||
       web_service.id||bt_intent||bt_bonds.action||state.activity_running||
       (uint32_t)(now-lan_last_use)<15000u)return;
    if(lan_session.stage==PR_LAN_READY||lan_session.stage==PR_LAN_JOIN||
       lan_session.stage==PR_LAN_LISTEN||lan_session.stage==PR_LAN_RECOVER||
       (lan&&lan_session.stage!=PR_LAN_STOP&&!deep_draining)){
        deep_draining=true;lan_access_key=0;pr_lan_stop(&lan_session,now);
        network_ui_sync();status_dirty=true;
    }
}
static bool power_dormant_tick(uint32_t now){
    if(state.screen_stage!=PR_POWER_LIGHT_SLEEP||!pr_power_deep_due(&state.policy,now-last_input))return false;
    if(dormant_fault)return false;
    if(deep_retry_at&&(int32_t)(now-deep_retry_at)<0)return false;
    deep_retry_at=0;
    bool battery_only=power_battery_only();
    bool keys=(((state.keys.raw|state.keys.stable)&KEY_VALID_MASK)!=0u);
    bool busy=power_service_busy(now)||settings_save_pending||radio_lease_valid||
        bt_intent||bt_bonds.action||control_gesture.active||layout_contact.active;
    state.dormant.status=pr_dormant_eligible(pr_dormant_hw_supported(&state.cpu),battery_only,busy,keys);
    if(battery_only&&state.dormant.status==PR_DORMANT_BUSY){
        if(settings_save_pending)state.dormant.status=PR_DORMANT_STORAGE;
        else if(state.wireless.enabled||pr_lan_requested(&lan_session)||pr_lan_busy(&lan_session))
            state.dormant.status=PR_DORMANT_MODEM;
        else if(keys)state.dormant.status=PR_DORMANT_INPUT;
    }
    if(state.dormant.status!=PR_DORMANT_READY)return false;
    /* Test the physical wake circuit before resetting a peripheral. The
     * unused 16th software bit must not hold the device awake, but a
     * genuinely stuck column cannot safely be armed as a wake input. */
    if(!pr_dormant_columns_clear()){
        state.dormant.status=PR_DORMANT_INPUT;deep_retry_at=now+1000u;return false;
    }
    power_cpu_boost();
    if(!pr_net_dormant_begin()){
        state.dormant.status=PR_DORMANT_MODEM;return false;
    }
    /* No display or UART traffic survives this point. Release I2C and hold
     * touch reset. Both processors, PLLs and system timer stop in dormant.
     * ADC has already been disabled by power_read_adc; IR/DMAs are idle. */
    bool was_touch_ready=state.touch_ready;
    display_touch_reset();touch_suspend();
    state.touch_ready=false;touch_result_pending=false;
    uint8_t wake=0;
    state.screen_stage=PR_POWER_DEEP_SLEEP;
    bool entered=pr_dormant_hw_wait(&state.cpu,&wake);
    state.screen_stage=PR_POWER_LIGHT_SLEEP;
    pr_net_dormant_end();
    if(entered){
        ++state.dormant.entries;state.dormant.last_wake=wake;
        state.dormant.status=PR_DORMANT_READY;
    }else{
        state.dormant.status=(wake&PR_WAKE_USB)?PR_DORMANT_USB:
            (wake&PR_WAKE_KEY)?PR_DORMANT_INPUT:PR_DORMANT_UNSUPPORTED;
        if(!wake)dormant_fault=true; /* Do not repeatedly reset the peripherals on a clock fault. */
        deep_retry_at=now_ms()+3000u;
    }
    /* Capture a still-held physical key before the controller reset
     * sequence. A very short/released press wakes only; never invent a
     * command from an ambiguous column. Keep the first key on the normal
     * dispatch path, after touch reset is released. */
    uint16_t raw=0;
    if(wake&PR_WAKE_KEY){
        uint32_t key_at=now_ms();
        raw=matrix_raw()&KEY_VALID_MASK;
        if(raw){
            key_debounce(&state.keys,raw,key_at);
            sleep_ms(KEY_DEBOUNCE_MS);
            raw&=matrix_raw()&KEY_VALID_MASK;
        }
    }
    touch_resume();
    state.touch_ready=was_touch_ready;
    state.irq_count=touch_irq_count();consecutive_io_errors=0;touch_empty_reports=0;
    display_clock_changed();
    if(wake&PR_WAKE_KEY){
        if(raw)matrix_update_raw(now_ms(),raw);
        if(state.screen_stage>=PR_POWER_LIGHT_SLEEP)power_wake(now_ms(),true);
        last_user_input=now_ms();
    }
    power_read_pins();power_read_adc();
    dormant_touch_guard=state.touch_ready;contact_blocked=state.touch_ready;
    dormant_touch_at=now_ms();status_dirty=true;
    return true;
}

/* Drawing is synchronous at the UI layer; hardware must not wait behind
 * its DMA queue. Only service hardware here, never dispatch/redraw from
 * inside a renderer. The main loop consumes the captured touch report. */
static void ui_hardware_pump(void){
    ir_hw_service(&ir_hardware);
    if(!touch_result_pending&&touch_poll_service(&touch_cached,&touch_cached_result)){
        touch_cached_irq=touch_poll_irq;touch_cached_epoch=touch_poll_epoch;touch_result_pending=true;
    }
}
static void ui_touch_dispatch(uint32_t *last_keys){
    ui_hardware_pump();
    if(!touch_result_pending)return;
    touch_sample_t sample=touch_cached;touch_result_t result=touch_cached_result;
    uint32_t irq=touch_cached_irq;touch_result_pending=false;
    if(touch_cached_epoch!=ui_epoch)return;
    bool pad_before=layout_pad_active();
    unsigned queued_before=key_repeat.count;
    update_touch(now_ms(),result,sample,irq);
    (void)layout_pad_dispatch_new(pad_before,queued_before,last_keys);
}

int main(void) {
    ir_hw_idle();
    probe_flash();
    pr_cpu_hw_init(&state.cpu);
    stdio_init_all();
    // Dedicated assembled PicoRem prototype. Managed profile commits only, no GPIO25 LED,
    // no automatic IR emission. Matrix GPIOs use r0.4 safe scan.
    state.flash_ok=jedec[0]==0xEF && jedec[1]==0x40 &&
                   physical_bytes==PR_FLASH_BYTES;
    state.flash_bytes=physical_bytes;
#if defined(PICO_RP2040) && PICO_RP2040
    extern char __flash_binary_end;
    uintptr_t end=(uintptr_t)&__flash_binary_end;
    if(end>=XIP_BASE&&end-XIP_BASE<=PR_APP_BYTES)state.firmware_bytes=(uint32_t)(end-XIP_BASE);
#endif
    state.settings_generation=&power_store.generation;
    pdp_store_boot(&profile_store,state.flash_ok);pr_wall_boot(&wall_store,state.flash_ok);
    state.wallpapers=&wall_store;
    pr_cfg_boot(&power_store,state.flash_ok);state.policy=power_store.saved;state.prefs=power_store.saved_ui;
    wifi_session=power_store.saved_wifi;state.wifi_save_status=wifi_session.len?1:0;network_ui_sync();
    state.policy_persistent=power_store.persistent;state.policy_notice=power_store.generation?1u:0u;
    if(state.prefs.active_known)(void)pdp_store_restore_identity(&profile_store,state.prefs.active_id);
    if(state.prefs.wallpaper!=PR_WALL_NONE&&!pr_wall_present(&wall_store,state.prefs.wallpaper)){
        state.prefs.wallpaper=PR_WALL_NONE;state.prefs_dirty=true;
    }
    state.battery.confirmed=state.prefs.battery_fitted;
    state.battery.gain_permille=state.prefs.battery_gain_permille;diag_ui_set_theme(state.prefs.theme);
    state.profile=&profile_store.view;state.directory=&profile_store.dir;state.profile_persistent=profile_store.persistent;
    for(unsigned i=0;i<3;++i) state.jedec[i]=jedec[i];
    touch_hw_prepare();
    display_init();
    probe_touch();
    matrix_init();
    power_hw_init();
    // Fitted cell is a user-confirmed preference, not automatic detection.
    sleep_ms(25);
    for(unsigned i=0;i<3;++i) { power_read_pins(); sleep_ms(20); }
    power_read_adc();network_ui_sync();
    display_brightness(state.policy.brightness);
    if(state.prefs.startup_animation)diag_ui_splash();
    show_page(UI_HOME);
    pr_net_start();
    report();
    uint32_t last_report=now_ms(), last_poll=last_report, last_ui=last_report;
    last_input=last_report;lan_last_use=last_report;deep_retry_at=0;
    uint32_t last_keys=last_report,last_pins=last_report,last_adc=last_report;
    display_set_wait_hook(ui_hardware_pump);
    while (true) {
        uint32_t loop_started=time_us_32();
        ir_hw_service(&ir_hardware);display_service();
        if(display_take_fault()&&state.screen_stage<PR_POWER_LIGHT_SLEEP)diag_ui_open(diag_ui_page(),&state);
        pr_net_refresh();
        ui_touch_dispatch(&last_keys);
        pdp_expire(&profile_upload,now_ms());pr_wall_expire(&wall_upload,now_ms());profile_upload_changed();
        rx_update(now_ms());
        if(!pr_usb_text_mode)studio_service();
        int c=pr_usb_text_mode?getchar_timeout_us(1000):-1;
        // Only stop/arm aliases are accepted while acquiring.
        if(c>=0){usb_activity_seen=true;last_usb_activity=now_ms();power_wake(now_ms(),true);}
        if(state.rx_probe.active && c>=0 && c!='l' && c!='L' && c!='q' && c!='Q' && c!=27) c=-1;
        switch(c) {
            case 'i': case 'I': report(); break;
            case 'd': case 'D': show_color(); break;
            case '[': display_use_safe_bus(true);show_page(UI_DISPLAY);break;
            case ']': display_use_safe_bus(false);show_page(UI_DISPLAY);break;
            case 'u': case 'U': show_page(UI_TOUCH); break;
            case 'm': case 'M': show_page(UI_HOME); break;
            case 'g': case 'G': show_page(UI_SETTINGS); break;
            case 'j': case 'J': show_page(UI_DIAGNOSTICS); break;
            case 'k': case 'K': show_page(UI_MATRIX); break;
            case 'n': case 'N': show_page(UI_IR); break;
            case 'l': case 'L': case 'q': case 'Q':
                if(state.rx_probe.active)rx_stop();else{show_page(UI_IR);rx_start();}break;
            case 27: rx_stop();break;
            case 'e': case 'E': if(state.studio_code_valid)(void)studio_transmit(&studio_code,NULL);break;
            case '*': rx_dump();break;
            case 'r': case 'R': reset_keys(); break;
            case 'v': case 'V': show_page(UI_POWER); break;
            case 'f': case 'F': toggle_cell(); break;
            case 'p': case 'P': replay_splash(); break;
            case 'h': case 'H': display_backlight(true); puts("GP7 commanded HIGH."); break;
            case 'b': case 'B': display_backlight(false); puts("GP7 commanded LOW."); break;
            case 't': case 'T': probe_touch(); break;
            case 'a': case 'A': touch_scan(); break;
            case 'x': case 'X': state.transform.mirror_x=!state.transform.mirror_x; remap(); break;
            case 'y': case 'Y': state.transform.mirror_y=!state.transform.mirror_y; remap(); break;
            case 's': case 'S': state.transform.swap_xy=!state.transform.swap_xy; remap(); break;
            case 'c': case 'C': diag_ui_clear_touch(); break;
            default: break;
        }
        uint32_t now=now_ms();
        pr_net_begin();
        prb_link_t *wl=&state.wireless;
        bool bt_open=diag_ui_page()==UI_BLUETOOTH&&state.screen_stage<PR_POWER_LIGHT_SLEEP;
        if(studio_wireless&&(uint32_t)(now-studio_wireless_at)>30000u)studio_wireless=false;
        bool lan=wl->online&&wl->remote.wifi==PRB_CONNECTED&&wl->detail.lan_seconds;
        if(radio_lease_valid&&(uint32_t)(now-radio_lease)>=PR_ROUTE_LEASE_MS)radio_lease_valid=false;
        power_lan_idle_tick(now,lan);
        bool wanted=pr_lan_busy(&lan_session)||lan_session.stage==PR_LAN_READY||pr_update_active(&fw_update)||radio_route.active||radio_lease_valid||studio_wireless||(lan&&!deep_draining)||((bt_open||diag_ui_page()==UI_WIRELESS)&&state.screen_stage<PR_POWER_LIGHT_SLEEP);
        if((radio_route.active||pr_lan_busy(&lan_session))&&!wl->enabled&&lan_session.stage!=PR_LAN_STOP)prb_hw_open(wl,now);
#if defined(PICO_RP2040) && PICO_RP2040
        /* The worker consumes UART responses; compare against the last
         * observed timeout, not two views of the same snapshot. */
        static uint32_t observed_timeouts;
        uint32_t link_timeouts=observed_timeouts;
        observed_timeouts=wl->link_timeouts;
#else
        /* Track main-loop starvation only while LAN is requested. Idle or
           dormant wall time is not counted as service latency. */
        bool measure_lan=lan_session.stage==PR_LAN_READY;
        if(measure_lan&&lan_service_seen){
            uint32_t gap=now-lan_service_last;
            if(gap>lan_service_max_gap)lan_service_max_gap=gap;
            if(gap>50u)++lan_service_slow_gaps;
        }
        lan_service_seen=measure_lan;lan_service_last=now;
        uint32_t link_timeouts=wl->link_timeouts;
        if(prb_hw_service(wl,now,wanted,(pr_lan_requested(&lan_session)||lan)))status_dirty=true;
#endif
        if(lan_session.stage==PR_LAN_READY&&!lan_session.managed&&wl->link_timeouts>link_timeouts){
            pr_lan_recover(&lan_session,now,0x50570207u);network_ui_sync();status_dirty=true;
        }
        if(wifi_candidate.len&&!wifi_verified&&!wl->pending){
            if(!wifi_candidate_acked){
                if(wl->online&&wl->reply_seq==wifi_candidate_seq&&wl->reply_op==PRB_WIFI_CONNECT&&wl->reply_len&&wl->reply_data[0]==PRB_OK)wifi_candidate_acked=true;
                else memset(&wifi_candidate,0,sizeof wifi_candidate);
            }
            if(wifi_candidate.len&&wifi_candidate_acked){
                if(wl->online&&wl->remote.wifi==PRB_CONNECTED)wifi_verified=true;
                else if(!wl->enabled||wl->timed_out||wl->remote.wifi==PRB_ERROR||wl->remote.wifi==PRB_OFF)memset(&wifi_candidate,0,sizeof wifi_candidate);
            }
        }
        pr_net_end();
        if(wifi_verified&&!power_commit_busy()&&!touch_poll_busy()&&pr_net_local_flash_begin()){
            uint16_t r=network_save(&wifi_candidate);pr_net_local_flash_end();
            if(r!=PRM_BUSY){wifi_verified=false;wifi_candidate_acked=false;memset(&wifi_candidate,0,sizeof wifi_candidate);}
        }
        pr_net_begin();
        uint8_t old_lan=lan_session.stage;
        /* Once requested, service listener start/renew independently of
           Studio and activity intents. The link's single pending command
           remains the arbitration point. Do not initiate an unrelated join
           while Studio is provisioning. */
        if((!studio_wireless&&!radio_route.active)||lan_session.stage==PR_LAN_LISTEN||lan_session.stage==PR_LAN_READY||
           (lan_session.managed&&lan_session.stage==PR_LAN_RECOVER)){
            if(lan_session.stage==PR_LAN_STOP&&!wl->enabled)lan_session.stage=PR_LAN_IDLE;
            else pr_lan_tick(&lan_session,wl,&wifi_session,now);
        }
        if(old_lan!=lan_session.stage){
            if(lan_session.stage==PR_LAN_READY){lan_last_use=now;if(!lan_access_key)lan_access_key=update_token(now);memset(&lan_parser,0,sizeof lan_parser);}
            else if(!pr_lan_requested(&lan_session))lan_access_key=0;
            network_ui_sync();status_dirty=true;
        }
        if(update_connecting){
            if(!battery_usb_present(&state.battery)||lan_session.stage==PR_LAN_FAILED||lan_session.stage==PR_LAN_IDLE){
                update_connecting=false;pr_update_fail(&fw_update,battery_usb_present(&state.battery)?"wifi_unavailable":"usb_power_lost");if(update_owned_lan){pr_lan_stop(&lan_session,now);update_owned_lan=false;}
                network_ui_sync();status_dirty=true;
            }else if(lan_session.stage==PR_LAN_READY){
                update_connecting=false;pr_update_arm(&fw_update,update_token(now),now);network_ui_sync();status_dirty=true;
            }
        }
        if(wl->studio_owner!=studio_wireless){wl->studio_owner=studio_wireless;status_dirty=true;}
        if(bt_was_open&&!bt_open){pr_bond_finish(&bt_bonds,wl,0);bt_intent=0;bt_len=0;if(wanted&&wl->enabled&&wl->online&&wl->remote.ble!=PRB_OFF){bt_intent=PRB_BLE_OFF;}}
        bt_was_open=bt_open;
        if(wl->timed_out){bt_intent=0;bt_len=0;if(bt_bonds.action)pr_bond_finish(&bt_bonds,wl,PR_BOND_ERR_LINK);}
        if(bt_open&&!studio_wireless&&bt_bonds.action&&pr_bond_step(&bt_bonds,wl,now))status_dirty=true;
        if(bt_intent&&!radio_route.active&&!studio_wireless&&wl->online&&!wl->sleeping&&!wl->closing&&!wl->close_requested&&!wl->pending&&!wl->queued_op){
            if(!bt_open&&bt_intent!=PRB_BLE_OFF){bt_intent=0;bt_len=0;}
            else if(!(wl->remote.caps&PRB_CAP_MENUS)){bt_intent=0;bt_len=0;}
            else if(wl->remote.power!=PRB_ACTIVE){(void)prb_local_queue(wl,PRB_POWER,PRB_ACTIVE,1);}
            else if(prb_request(wl,bt_intent,bt_data,bt_len,now)){bt_intent=0;bt_len=0;}
        }
        if(bt_open&&wl->online&&!studio_wireless&&!wl->pending&&!wl->queued_op&&!bt_intent&&!bt_bonds.action&&wl->remote.ble==PRB_DONE&&wl->peer_loaded<wl->detail.peer_count){
            uint8_t idx=wl->peer_loaded;(void)prb_request(wl,PRB_BLE_PEER,&idx,1,now);
        }
        if(pr_update_check_session(&fw_update,battery_usb_present(&state.battery),
                lan_session.stage==PR_LAN_FAILED||lan_session.stage==PR_LAN_IDLE||lan_session.stage==PR_LAN_STOP,now)){
            fw_install_pending=false;pr_update_job_clear(&fw_job);network_ui_sync();status_dirty=true;
        }
        if(!update_connecting&&!pr_update_active(&fw_update)&&update_owned_lan&&diag_ui_page()!=UI_UPDATE&&!web_service.id&&!wl->tcp_reply_ready){update_owned_lan=false;lan_access_key=0;pr_lan_stop(&lan_session,now);network_ui_sync();status_dirty=true;}
        const pr_update_storage_t storage=pr_update_storage();
        const pr_web_status_t web_status={.flash_ok=state.flash_ok,.touch_ready=state.touch_ready,
            .battery_valid=battery_estimate_valid(&state.battery),.battery_level=state.battery.level,
            .usb_power=battery_usb_present(&state.battery),.uart_baud=wl->online?prb_current_baud(wl):0,
            .tcp_block=prb_bulk_supported(wl)?PRB_BULK_BLOCK:PRB_TCP_TX_MAX,
            .brightness=state.policy.brightness,.sent=state.profile_sent,.bridge_major=wl->ext_major,.bridge_minor=wl->ext_minor,.ble=wl->remote.ble,
            .now=now,.management_key=lan_session.stage==PR_LAN_READY?lan_access_key:0,.rpc=lan_rpc,.diagnostics=lan_diagnostics,.update=&fw_update,.update_job=&fw_job,.storage=&storage,.stop_new=fw_install_pending};
        uint32_t old_received=fw_update.received;uint8_t old_update=fw_update.state;
        /* Listener state, not BLE/IR/Studio/UI state, governs HTTP.
           Explicit disconnect stops accepting new work immediately. */
        bool web_reset=lan_session.stage==PR_LAN_STOP;
#if defined(PICO_RP2040) && PICO_RP2040
        pr_net_publish(wanted,(pr_lan_requested(&lan_session)||lan),
            web_reset,lan,&web_status);
        pr_net_end();
        pr_net_application(&web_status);
        pr_net_refresh();
#else
        if(web_reset){
            pr_web_finish(&web_service,now,PR_WEB_END_LINK);wl->tcp_reply_ready=false;
        }else if(!prb_baud_busy(wl))pr_web_service(&web_service,wl,now,&web_status);
        /* HTTP has just queued a frame. Publish it to the UART ring NOW,
           before any SPI redraw, touch processing or periodic work. The
           IRQ drains it independently while the UI continues to run. */
        if(wl->enabled&&wl->pending&&wl->op==PRB_TCP_IO)prb_hw_tx_service(wl,now_ms());
        pr_net_end();
#endif
        if(update_job_can_run()&&!ir_hardware.running){
            power_read_pins();
            if(pr_update_check_session(&fw_update,battery_usb_present(&state.battery),
                    lan_session.stage==PR_LAN_FAILED||lan_session.stage==PR_LAN_IDLE||lan_session.stage==PR_LAN_STOP,now_ms())){
                pr_update_job_clear(&fw_job);network_ui_sync();status_dirty=true;
            }else if(pr_update_active(&fw_update)){
                power_cpu_boost();
                if(pr_update_job_run(&fw_job,&fw_update,&storage,now_ms())){network_ui_sync();status_dirty=true;}
            }else pr_update_job_clear(&fw_job);
        }
        if(fw_install_pending){
            if(fw_update.state!=PR_UPDATE_READY||diag_ui_page()!=UI_UPDATE||!battery_usb_present(&state.battery)){
                fw_install_pending=false;network_ui_sync();status_dirty=true;
            }else if((uint32_t)(now-fw_install_at)>=PR_UPDATE_DRAIN_MS){
                fw_install_pending=false;pr_update_fail(&fw_update,"install_drain_timeout");network_ui_sync();status_dirty=true;
            }else if(!ir_hardware.running&&!web_service.id&&!wl->pending&&!wl->tcp_reply_ready&&(uint32_t)(now-fw_install_at)>=500u){
                /* Refresh the physical power observation immediately before
                   the final image verification and irreversible APP write. */
                power_read_pins();
                if(!battery_usb_present(&state.battery)){
                    fw_install_pending=false;pr_update_fail(&fw_update,"usb_power_lost");network_ui_sync();status_dirty=true;
                }else{
                    power_cpu_boost();ir_hw_idle();
                    const char *err=pr_update_install(&fw_update.image);
                    fw_install_pending=false;pr_update_fail(&fw_update,err?err:"install_failed");network_ui_sync();status_dirty=true;
                }
            }
        }
        if(old_received!=fw_update.received||old_update!=fw_update.state){network_ui_sync();status_dirty=true;}
        if ((uint32_t)(now-last_keys)>=pr_power_key_period(state.screen_stage)) {
            last_keys=now;
            matrix_update(now);
        }
        now=now_ms();
        if((uint32_t)(now-last_pins)>=100u) {
            last_pins=now;
            power_read_pins();
            if(state.update_power!=battery_usb_present(&state.battery)){network_ui_sync();status_dirty=true;}
            if(state.screen_stage<PR_POWER_LIGHT_SLEEP)diag_ui_power(&state);
        }
        if(!adc_active&&(uint32_t)(now-last_adc)>=pr_power_adc_period(state.screen_stage,power_work_busy(now))) {
            last_adc=now;
            power_adc_start();
        }
        if(power_adc_service()&&state.screen_stage<PR_POWER_LIGHT_SLEEP)diag_ui_power(&state);
        now=now_ms();
        /* Pump the hardware I2C FIFO even while IR PIO/DMA is running.
         * Retain interrupt priority and a periodic fallback. Snapshot the
         * IRQ counter on START so an edge during a report is not lost. */
        ui_touch_dispatch(&last_keys);
        activity_update(now_ms());
        blaster_tick(now_ms());
        settings_autosave(now_ms());
        rx_update(now_ms());
        if (status_dirty && !layout_pad_active() && state.screen_stage<PR_POWER_LIGHT_SLEEP && (uint32_t)(now-last_ui)>=120u) {
            last_ui=now;
            if(diag_ui_page()==UI_UPDATE||diag_ui_page()==UI_WIFI_INFO)network_ui_sync();
            diag_ui_status(&state);
            status_dirty=false;
        }
        display_service();ir_hw_service(&ir_hardware);
        power_tick(now_ms());
        if(power_dormant_tick(now_ms())){
            /* The RP2040 timer pauses while dormant. Rebase periodic
             * polling after clock restoration rather than catching up. */
            last_keys=last_poll=last_pins=last_adc=last_ui=now_ms();
            continue;
        }
        now=now_ms();
        uint32_t touch_elapsed=now-last_poll;
        bool touch_edge=state.touch_ready&&touch_irq_count()!=state.irq_count;
        bool touch_low=state.touch_ready&&!gpio_get(19);
        if(state.touch_ready&&!touch_result_pending&&!touch_poll_busy()&&pr_power_touch_enabled(state.screen_stage)&&
           ((touch_edge&&touch_elapsed>=3u)||(touch_low&&touch_elapsed>=8u)||
            touch_elapsed>=(state.down?8u:pr_power_touch_period(state.screen_stage)))){
            last_poll=now;touch_poll_irq=touch_irq_count();touch_poll_epoch=ui_epoch;
            (void)touch_poll_start();
        }
        power_cpu_tick(now_ms());
        if (pr_usb_text_mode && !state.rx_probe.active && (uint32_t)(now-last_report)>=5000u) {
            last_report=now;
            report();
        }
        uint32_t loop_elapsed=time_us_32()-loop_started;
        if(loop_elapsed>ui_loop_max_us)ui_loop_max_us=loop_elapsed;
        if(loop_elapsed>25000u)++ui_loop_over_25ms;
        sleep_us(pr_power_wait_us(state.screen_stage,power_work_busy(now_ms())||adc_active));
    }
}
