#ifndef PR_DIAG_UI_H
#define PR_DIAG_UI_H
#include "touch_logic.h"
#include "key_matrix.h"
#include "battery.h"
#include "ir_logic.h"
#include "ir_blaster_state.h"
#include "ir_capture_irq.h"
#include "profile_logic.h"
#include "power_policy.h"
#include "runtime_power.h"
#include "runtime_dormant.h"
#include "ui_preferences.h"
#include "bridge_link.h"
#include "ir_loopback.h"
typedef enum {
    UI_HOME, UI_DEVICES, UI_SETTINGS, UI_DIAGNOSTICS, UI_TOUCH,
    UI_MATRIX, UI_DISPLAY, UI_SYSTEM, UI_APPEARANCE, UI_COLOR,
    UI_MENU_MORE, UI_POWER, UI_STORAGE, UI_USB, UI_ACTIVITIES, UI_ADD_DEVICE, UI_IR, UI_PROFILE, UI_PROFILE_REMOVE, UI_POWER_SETTINGS, UI_THEME, UI_PREF_RESET, UI_BUTTON_MAP, UI_WALLPAPER, UI_WALL_PREVIEW, UI_WIRELESS, UI_BLUETOOTH, UI_POWER_MENU, UI_CONNECTIONS, UI_BRIGHTNESS, UI_WIFI_INFO, UI_ACTIVITY_CHOICE, UI_BATTERY_CAL, UI_PROFILE_MANAGE, UI_OSK, UI_UPDATE, UI_IR_BLASTER, UI_LAYOUT_PREVIEW, UI_PAGE_COUNT
} ui_page_t;
/* Fail closed: any new settings/diagnostic page is non-routing unless explicitly
 * included here. Browsing normal pages never changes the active profile. */
static inline bool pr_ui_routes_keys(ui_page_t p){
    return p==UI_HOME||p==UI_DEVICES||p==UI_ACTIVITIES||p==UI_PROFILE||
           p==UI_ADD_DEVICE||p==UI_PROFILE_REMOVE||p==UI_ACTIVITY_CHOICE;
}
typedef struct {
    bool active,en,high,input_ok,initial_high,armed_high,armed_known,detail_view;
    uint16_t remaining_s;
    pr_rx_phase_t phase;
    uint32_t startup_edges,rise,fall,coalesced,count;
    uint32_t bursts,peak_count,stored,low_min,low_max,high_min,high_max;
    uint8_t graph[PR_RX_GRAPH],detail[PR_RX_GRAPH];
} rx_probe_view_t;
typedef struct {
    bool flash_ok, touch_ready, have_sample, mapped, down;
    touch_sample_t sample;
    touch_transform_t transform;
    uint16_t x,y;
    uint32_t irq_count,errors,flash_bytes,firmware_bytes;
    const uint32_t *settings_generation;
    uint8_t jedec[3];
    key_matrix_t keys;
    battery_state_t battery;
    pr_power_policy_t policy;
    pr_ui_preferences_t prefs;
    const pr_wall_directory_t *wallpapers;
    bool wallpaper_uploading;
    pr_screen_stage_t screen_stage;
    pr_cpu_state_t cpu;
    pr_dormant_info_t dormant;
    bool policy_persistent,policy_dirty,prefs_dirty;
    uint8_t policy_notice;
    rx_probe_view_t rx_probe;
    bool loop_view;
    pr_loopback_t loop;
    pr_blaster_t blaster;
    bool usb_text_mode,studio_code_valid;
    ir_status_t studio_tx_status;
    uint32_t studio_carrier,studio_duration_us,studio_sent;
    uint16_t studio_timings;
    const uint8_t *layout_candidate; /* validated RAM scratch; never persistent */
    uint32_t layout_candidate_len;
    const pdp_view_t *profile;
    const pdp_directory_t *directory;
    bool activity_running;
    uint8_t activity_step,activity_active_slot;
    bool activity_stopping,activity_failed;
    bool profile_persistent,profile_uploading,profile_radio_busy;
    ir_status_t profile_tx_status;
    uint16_t profile_last;
    uint8_t profile_key_notice,profile_key_slot,profile_dispatch_slot;
    bool profile_dispatch_valid;
    uint32_t profile_sent;
    prb_link_t wireless;
    char wifi_name[33];
    uint8_t lan_stage,wifi_save_status,update_state;
    uint32_t lan_error,lan_key,update_token,update_received,update_total;
    bool wifi_saved,update_power,update_connecting,update_installing;
    const char *update_error,*update_block;
} diag_state_t;
typedef enum {
    UI_ACTION_NONE, UI_ACTION_CLEAR_TOUCH, UI_ACTION_CLEAR_KEYS,
    UI_ACTION_REPLAY_SPLASH, UI_ACTION_CONFIRM_BATTERY,
    UI_ACTION_IR_PROBE_TOGGLE, UI_ACTION_IR_PROBE_BACK,
    UI_ACTION_STUDIO_REPLAY, UI_ACTION_USB_MODE,
    UI_ACTION_PROFILE_SEND, UI_ACTION_PROFILE_OPEN, UI_ACTION_ACTIVITY_RUN, UI_ACTION_PROFILE_DELETE,
    UI_ACTION_BRIGHT_DOWN, UI_ACTION_BRIGHT_UP, UI_ACTION_DIM_NEXT, UI_ACTION_SLEEP_NEXT, UI_ACTION_IDLE_NEXT, UI_ACTION_POLICY_SAVE, UI_ACTION_POLICY_SLEEP,
    UI_ACTION_BRIGHT_SLIDER, UI_ACTION_DIM_PREV, UI_ACTION_SLEEP_PREV, UI_ACTION_IDLE_PREV,
    UI_ACTION_THEME_SELECT, UI_ACTION_BOOT_TOGGLE, UI_ACTION_PREF_DEFAULTS, UI_ACTION_TOUCH_RETRY, UI_ACTION_WALL_SELECT,
    UI_ACTION_BRIDGE_LINK, UI_ACTION_BRIDGE_POWER, UI_ACTION_BRIDGE_WIFI,
    UI_ACTION_BRIDGE_BLE, UI_ACTION_BRIDGE_ADV, UI_ACTION_BRIDGE_RGB, UI_ACTION_BRIDGE_SLEEP, UI_ACTION_BT_SCAN, UI_ACTION_BT_ADV, UI_ACTION_BT_STOP, UI_ACTION_BT_PAIR, UI_ACTION_BT_AUTH, UI_ACTION_BT_SAVED, UI_ACTION_BT_FORGET, UI_ACTION_BT_RECONNECT, UI_ACTION_CPU_TOGGLE, UI_ACTION_PROFILE_START, UI_ACTION_ACTIVITY_END, UI_ACTION_BAT_CAL_APPLY, UI_ACTION_BAT_CAL_RESET, UI_ACTION_PROFILE_RENAME, UI_ACTION_DISPLAY_BUS_TOGGLE, UI_ACTION_RAW_DETAIL, UI_ACTION_LAN_START, UI_ACTION_LAN_STOP, UI_ACTION_WIFI_FORGET, UI_ACTION_UPDATE_ARM, UI_ACTION_UPDATE_CANCEL, UI_ACTION_UPDATE_INSTALL,
    UI_ACTION_BLASTER_OPEN, UI_ACTION_BLASTER_REGION, UI_ACTION_BLASTER_START, UI_ACTION_BLASTER_STOP, UI_ACTION_BLASTER_EXIT, UI_ACTION_LAYOUT_ACTIVITY_START, UI_ACTION_LAYOUT_ACTIVITY_STOP,
    UI_ACTION_IR_LOOP_VIEW, UI_ACTION_IR_LOOP_OPEN, UI_ACTION_IR_LOOP_COVER, UI_ACTION_IR_LOOP_DETAIL
} ui_action_t;
typedef struct {uint8_t slot,kind,id[16];uint32_t generation;char name[32];} ui_delete_target_t;
const ui_delete_target_t *diag_ui_delete_target(void);
void diag_ui_delete_result(const diag_state_t *s,uint16_t status);
const char *diag_ui_osk_text(void);
void diag_ui_rename_result(const diag_state_t *s,uint16_t result);
void diag_ui_open(ui_page_t page, const diag_state_t *s);
void diag_ui_status(const diag_state_t *s);
void diag_ui_mark(uint16_t x,uint16_t y);
void diag_ui_clear_touch(void);
void diag_ui_keys(const diag_state_t *s);
void diag_ui_power(const diag_state_t *s);
void diag_ui_studio_replay(const diag_state_t *s);
void diag_ui_rx_probe(const diag_state_t *s);
ui_action_t diag_ui_tap(uint16_t x,uint16_t y,const diag_state_t *s);
ui_page_t diag_ui_page(void);
/* Library and control-page gestures never dispatch commands. */
void diag_ui_touch_feedback(uint16_t x,uint16_t y,bool on);
int diag_ui_preview_hit(uint16_t x,uint16_t y);
bool diag_ui_layout_active(void);
int diag_ui_layout_hit(uint16_t x,uint16_t y);
bool diag_ui_layout_widget(int hit,uint8_t record[32]);
ui_action_t diag_ui_layout_release(int hit,uint16_t x,uint16_t y,const diag_state_t *s);
void diag_ui_preview_release(uint16_t x0,uint16_t y0,uint16_t x,uint16_t y,const diag_state_t *s);
bool diag_ui_swipe(int dx,int dy,const diag_state_t *s);
void diag_ui_storage_scroll(int delta,const diag_state_t *s);
void diag_ui_splash(void);
void diag_ui_set_theme(unsigned theme);
unsigned diag_ui_theme_selected(void);
unsigned diag_ui_wall_selected(void);
unsigned diag_ui_battery_meter_mv(void);
void diag_ui_settings_refresh(const diag_state_t *s);
void diag_ui_brightness_refresh(const diag_state_t *s);
void diag_ui_profile_refresh(const diag_state_t *s,bool reset_page);
void diag_ui_profile_feedback(const diag_state_t *s);
unsigned diag_ui_profile_selected(void);
uint8_t diag_ui_bt_selected(void);
uint32_t diag_ui_bt_value(void);
#endif
