#include <stdatomic.h>
#include <stdio.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "driver/uart.h"
#include "driver/gpio.h"
#include "driver/rmt_tx.h"
#include "driver/rmt_encoder.h"
#include "esp_sleep.h"
#include "sdkconfig.h"
#if defined(CONFIG_PM_ENABLE) && CONFIG_PM_ENABLE
#include "esp_pm.h"
#endif
#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "esp_random.h"
#include "host/ble_sm.h"
#include "services/gap/ble_svc_gap.h"
#include "services/gatt/ble_svc_gatt.h"
void ble_store_config_init(void);
#include "nvs_flash.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "host/ble_hs.h"
#include "host/ble_gap.h"
#include "host/util/util.h"
#include "bridge_protocol.h"
#include "radio_policy.h"
#include "wifi_join_policy.h"
#include "sleep_policy.h"
#include "modem_power_policy.h"
#include "host/ble_gatt.h"
#include "lwip/sockets.h"
#include <errno.h>
#include <unistd.h>
#include <fcntl.h>
#include "tcp_bridge.h"
#include "net_esp_v1.h"
#include "ble_v1.h"
#include "hid_transaction_policy.h"
#include "esp_system.h"
#include "esp_heap_caps.h"
#define PRX_BLE_IDLE_OP 125u
#define PRX_BLE_ADV_OP 126u
static uint8_t prx_adv_mode;
static uint16_t prx_adv_seconds;
static uint32_t bridge_baud=PRB_BAUD,baud_target,baud_switch_at,baud_confirm_at;
static bool baud_switch_pending,baud_unconfirmed;
static uint32_t prx_frames_rx,prx_frames_tx,prx_errors;

#if !CONFIG_ESP_CONSOLE_USB_SERIAL_JTAG
#error "PicoRem requires USB Serial/JTAG console; UART0 belongs to the RP2040."
#endif
#define BR_UART UART_NUM_0
#define BR_TX 43
#define BR_RX 44
#define RGB_PIN 21
/* PicoRem production/prototype uses GRB. Set to 0 for an RGB-order clone. */
#ifndef PRB_LED_GRB_ORDER
#define PRB_LED_GRB_ORDER 1
#endif
#if PRB_LED_GRB_ORDER != 0 && PRB_LED_GRB_ORDER != 1
#error "PRB_LED_GRB_ORDER must be 0 (RGB) or 1 (GRB)"
#endif
static const char *TAG="PicoRem";
static prb_status_t st={.caps=PRB_CAPS};
static prb_stream_t parser;
/* Static to avoid growing the IDF main task stack. */
static uint8_t bulk_body[PRB_BULK_PAYLOAD],bulk_wire[PRB_BULK_FRAME];
static rmt_channel_handle_t rgb_tx;
static rmt_encoder_handle_t rgb_encoder;
static bool rgb_ready,sleep_armed,rgb_test_active;
static uint32_t rgb_test_until;
static uint32_t sleep_due;
static prb_sleep_policy_t sleep_policy;
static prb_suspend_retry_t suspend_retry;
static prb_cpu_tail_t cpu_tail;
/* Retained storage stays valid even if a driver timeout occurs. */
static rmt_symbol_word_t rgb_words[25];
static bool wifi_initialized,wifi_started,ble_initialized,ble_host_stopped;
static atomic_bool wifi_done,ble_synced;
static pr_wifi_join_t wifi_join;
static pr_wifi_events_t wifi_events;
static portMUX_TYPE wifi_mux=portMUX_INITIALIZER_UNLOCKED;
static bool wifi_ip_seen,wifi_awake;
static uint32_t wifi_sample_at,wifi_stable_at,wifi_live_ip;
static uint32_t wifi_ps_attempt_at,wifi_last_transfer;
static bool wifi_transfer_seen,wifi_stabilizing;
static uint32_t wifi_ps_retry_ms;
static atomic_uint ble_handle;
static radio_led_t led;
static uint32_t wifi_deadline,ble_deadline,wifi_used,ble_used;
#define AP_LIMIT 32
static wifi_ap_record_t aps[AP_LIMIT];
static ble_addr_t ble_target;
static esp_netif_t *station;
static atomic_int wifi_event_error,ble_event_error,ble_mode;
static atomic_uint ble_reports;
static uint8_t ble_addr_type;
static uint32_t lease,mqtt_safety_retry_at;
static prb_tcp_t tcp=PRB_TCP_INIT;
/* Requested service intent is RAM-only. Wifi itself retains its existing
 * ESP-IDF association/DHCP retry state machine. Losing the IP drops sockets,
 * not the requested listener. Explicit off or terminal failure clears it. */
static bool modem_attached,modem_event_valid;
static uint16_t modem_port;
static uint32_t modem_event_at,modem_listen_at;
static uint8_t modem_listen_attempts;
static uint8_t modem_last_event[PRX_MODEM_EVENT_SIZE];
static prb_peer_t peer_cache[PRB_PEER_LIMIT];
static uint8_t peer_count;
static portMUX_TYPE peer_mux=portMUX_INITIALIZER_UNLOCKED;
static atomic_bool pairing,auth_window;
static atomic_uint auth_action,auth_code,security_flags;
/* Session intent belongs to the modem task; GAP reports completion/errors
 * asynchronously. Only one connection and one bounded retry chain. */
enum {BLE_SESSION_NONE,BLE_SESSION_CENTRAL,BLE_SESSION_HID};
static atomic_uint ble_session;
static atomic_bool ble_retryable,ble_secure_target;
static pr_ble_retry_t ble_retry;
static bool ble_retry_adv,ble_hid_target_valid,ble_require_bond,ble_hid_directed;
static pr_hid_tx_t hid_tx;
enum {HJ_IDLE,HJ_QUEUED,HJ_DONE};
enum {HJ_WAIT,HJ_SENT,HJ_LINK,HJ_ERROR,HJ_CANCEL};
static struct {uint16_t handle;uint32_t generation,deadline;uint8_t route[16];bool release;} hid_job;
static struct ble_npl_event hid_job_event;
static atomic_uint hid_job_state,hid_job_result;
static atomic_bool hid_job_cancel;
static uint8_t hid_conn_policy;
static ble_addr_t ble_hid_target,ble_bond_cache[12];
static int ble_bond_count;
static portMUX_TYPE ble_identity_mux=portMUX_INITIALIZER_UNLOCKED;
static void ble_target_clear(void){
    portENTER_CRITICAL(&ble_identity_mux);ble_hid_target_valid=false;ble_bond_count=0;portEXIT_CRITICAL(&ble_identity_mux);
}
static void ble_target_set(const ble_addr_t *addr){
    portENTER_CRITICAL(&ble_identity_mux);ble_hid_target=*addr;ble_hid_target_valid=true;portEXIT_CRITICAL(&ble_identity_mux);
}
static bool ble_target_get(ble_addr_t *addr){
    portENTER_CRITICAL(&ble_identity_mux);bool valid=ble_hid_target_valid;*addr=ble_hid_target;portEXIT_CRITICAL(&ble_identity_mux);return valid;
}
static bool ble_target_accept(const ble_addr_t *addr){
    ble_addr_t target;return !ble_target_get(&target)||pr_ble_identity_equal(addr->type,addr->val,target.type,target.val);
}
/* Cache identity addresses before GAP starts. No NVS enumeration from
 * callbacks. NimBLE resolves private addresses using its persisted bonds. */
static bool ble_known_bond(const ble_addr_t *addr){
    bool found=false;portENTER_CRITICAL(&ble_identity_mux);
    for(int i=0;i<ble_bond_count;++i)if(pr_ble_identity_equal(addr->type,addr->val,ble_bond_cache[i].type,ble_bond_cache[i].val)){found=true;break;}
    portEXIT_CRITICAL(&ble_identity_mux);return found;
}
static int ble_cache_bonds(void){
    ble_addr_t bonds[12];int count=0,rc=ble_store_util_bonded_peers(bonds,&count,12);
    portENTER_CRITICAL(&ble_identity_mux);ble_bond_count=(!rc&&count>=0&&count<=12)?count:0;
    memcpy(ble_bond_cache,bonds,(size_t)ble_bond_count*sizeof bonds[0]);portEXIT_CRITICAL(&ble_identity_mux);
    return rc?rc:((count<0||count>12)?BLE_HS_EINVAL:0);
}
static void ble_cancel_retry(void){pr_ble_retry_reset(&ble_retry,PR_BLE_RETRY_NONE);ble_retry_adv=false;}
static void ble_security_error(int rc){atomic_store(&ble_retryable,false);atomic_store(&ble_event_error,rc);atomic_store(&ble_mode,PRB_ERROR);}
/* Known identities must restore encryption from a bond, not silently
 * accept a fresh unbonded encrypted session under a saved profile. */
static bool ble_restored_identity(const struct ble_gap_conn_desc *d){
    if(atomic_load(&pairing))return true;
    if(atomic_load(&ble_session)==BLE_SESSION_HID)
        return d->sec_state.bonded&&ble_known_bond(&d->peer_id_addr)&&
            ble_target_accept(&d->peer_id_addr);
    if(atomic_load(&ble_secure_target))
        return d->sec_state.bonded&&pr_ble_identity_equal(d->peer_id_addr.type,d->peer_id_addr.val,ble_target.type,ble_target.val);
    return true;
}
static bool ble_hid_peer(uint16_t handle){
    struct ble_gap_conn_desc desc;return atomic_load(&ble_session)==BLE_SESSION_HID&&
        !ble_gap_conn_find(handle,&desc)&&desc.sec_state.encrypted;
}

static uint32_t now_ms(void){return (uint32_t)(esp_timer_get_time()/1000);}
static uint8_t fail(int err){st.error=(uint32_t)err;return PRB_HW_ERROR;}

#include "mqtt_transaction_runtime.h"

/* The UART is XTAL-clocked; allow DFS but never automatic light sleep,
 * which could consume a valid frame outside the agreed wake handshake. */
#if defined(CONFIG_PM_ENABLE) && CONFIG_PM_ENABLE
static esp_pm_lock_handle_t cpu_lock;
static bool cpu_lock_held;
static void modem_pm_init(void){
    const esp_pm_config_t cfg={.max_freq_mhz=CONFIG_ESP_DEFAULT_CPU_FREQ_MHZ,
        .min_freq_mhz=80,.light_sleep_enable=false};
    esp_err_t e=esp_pm_configure(&cfg);
    if(e==ESP_OK)e=esp_pm_lock_create(ESP_PM_CPU_FREQ_MAX,0,"pr_transport",&cpu_lock);
    if(e!=ESP_OK){cpu_lock=NULL;ESP_LOGW(TAG,"DFS setup: %s",esp_err_to_name(e));}
}
static void modem_pm_request(bool boost){
    if(!cpu_lock||boost==cpu_lock_held)return;
    esp_err_t e=boost?esp_pm_lock_acquire(cpu_lock):esp_pm_lock_release(cpu_lock);
    if(e==ESP_OK)cpu_lock_held=boost;
}
#else
static void modem_pm_init(void){ESP_LOGW(TAG,"DFS disabled in sdkconfig; enable CONFIG_PM_ENABLE for dynamic frequency scaling");}
static void modem_pm_request(bool boost){(void)boost;}
#endif
static bool modem_radio_transition(void){
    return st.wifi==PRB_SCANNING||st.wifi==PRB_CONNECTING||st.ble==PRB_STARTING||
        st.ble==PRB_SCANNING||st.ble==PRB_ADVERTISING||st.ble==PRB_CONNECTING;
}
static bool modem_socket_work(uint32_t now){
    if(pr_mqtt_active()||atomic_load(&dns_state)==1u)return true;
    for(unsigned i=0;i<PR_TCP_CLIENTS;++i){
        const pr_tcp_client_t *c=&tcp.client[i];
        if(c->fd>=0&&(c->rx_n||c->tx_n||(uint32_t)(now-c->last)<500u))return true;
    }
    for(unsigned i=0;i<PRX_NET_SLOTS;++i){
        const prx_socket_t *s=&net_v1.s[i];
        if(s->id&&(s->state==PRX_NET_CONNECTING||s->state==PRX_NET_HANDSHAKE||
            s->tx_pending||s->rx_valid))return true;
    }
    return false;
}
static bool modem_pm_work(uint32_t now){
    return modem_radio_transition()||modem_socket_work(now)||baud_switch_pending||
        baud_unconfirmed||rgb_test_active||prb_cpu_tail(&cpu_tail,now);
}

/* Native ESP-IDF RMT: one RGB/GRB pixel, no managed component or download. */
static esp_err_t rgb_write(uint8_t preset,bool bright){
    if(!rgb_ready||preset>PRB_LED_ORANGE)return ESP_ERR_INVALID_STATE;
    uint8_t wire[3];
    radio_led_wire(preset,bright,PRB_LED_GRB_ORDER,wire);
    for(unsigned bit=0;bit<24;bit++){
        uint8_t component=wire[bit/8];
        bool one=(component>>(7-(bit%8)))&1u;
        rgb_words[bit]=(rmt_symbol_word_t){.level0=1,.duration0=one?8:4,.level1=0,.duration1=one?4:8};
    }
    rgb_words[24]=(rmt_symbol_word_t){.level0=0,.duration0=3000,.level1=0,.duration1=1};
    esp_err_t e=rmt_enable(rgb_tx);if(e!=ESP_OK)return e;
    rmt_transmit_config_t tx={.loop_count=0,.flags.eot_level=0};
    e=rmt_transmit(rgb_tx,rgb_encoder,rgb_words,sizeof rgb_words,&tx);
    if(e==ESP_OK)e=rmt_tx_wait_all_done(rgb_tx,100);
    esp_err_t off=rmt_disable(rgb_tx);
    if(e==ESP_OK)e=off;
    if(e==ESP_OK)st.rgb=preset;
    return e;
}
static esp_err_t rgb_set(uint8_t preset){return rgb_write(preset,false);}
static esp_err_t rgb_init(void){
    rmt_tx_channel_config_t cfg={.gpio_num=RGB_PIN,.clk_src=RMT_CLK_SRC_DEFAULT,
        .resolution_hz=10000000,.mem_block_symbols=64,.trans_queue_depth=1};
    esp_err_t e=rmt_new_tx_channel(&cfg,&rgb_tx);if(e!=ESP_OK)return e;
    rmt_copy_encoder_config_t enc={0};
    e=rmt_new_copy_encoder(&enc,&rgb_encoder);
    if(e!=ESP_OK){(void)rmt_del_channel(rgb_tx);rgb_tx=NULL;return e;}
    rgb_ready=true;
    e=rgb_set(0);
    if(e!=ESP_OK)rgb_ready=false;
    return e;
}
/* Bring-up checkpoint only: visible RGB self-test independent of UART.
 * Set to 0 after validating the hardware. No radio is initialized here. */
#define PRB_BOOT_RGB_TEST 0
static void rgb_boot_test(void){
#if PRB_BOOT_RGB_TEST
    const uint8_t sequence[]={PRB_LED_RED,PRB_LED_GREEN,PRB_LED_BLUE};
    for(unsigned i=0;i<sizeof sequence;i++){
        esp_err_t e=rgb_write(sequence[i],true);
        if(e!=ESP_OK){st.error=(uint32_t)e;ESP_LOGE(TAG,"RGB self-test failed: %s",esp_err_to_name(e));st.caps&=(uint8_t)~PRB_CAP_RGB;rgb_ready=false;return;}
        vTaskDelay(pdMS_TO_TICKS(300));
        e=rgb_set(0);
        if(e!=ESP_OK){st.error=(uint32_t)e;ESP_LOGE(TAG,"RGB reset failed: %s",esp_err_to_name(e));st.caps&=(uint8_t)~PRB_CAP_RGB;rgb_ready=false;return;}
        vTaskDelay(pdMS_TO_TICKS(120));
    }
    ESP_LOGI(TAG,"RGB GPIO%d self-test sent (red,green,blue,off)",RGB_PIN);
#endif
}
static void led_update(void){
    if(!rgb_ready)return;
    uint32_t now=now_ms();
    if(rgb_test_active){
        if(!radio_due(now,rgb_test_until))return;
        rgb_test_active=false;
    }
    uint8_t color=radio_led_tick(&led,now,st.wifi==PRB_CONNECTING,st.ble==PRB_CONNECTING);
    if(color!=st.rgb){esp_err_t e=rgb_set(color);if(e!=ESP_OK){
        st.error=(uint32_t)e;ESP_LOGE(TAG,"RGB output failed: %s (0x%x)",esp_err_to_name(e),(unsigned)e);
    }}
}
#include "wifi_runtime.h"
static uint8_t wifi_send(const uint8_t *p,uint8_t len){
    if(len<7||!prb_u16(p+4))return PRB_BAD_LENGTH;
    if(st.wifi!=PRB_CONNECTED)return PRB_BAD_VALUE;
    int fd=socket(AF_INET,SOCK_DGRAM,IPPROTO_UDP);
    if(fd<0){radio_led_event(&led,0,PRB_LED_RED,3);return fail(errno);}
    struct sockaddr_in addr={.sin_family=AF_INET,.sin_port=htons(prb_u16(p+4))};
    memcpy(&addr.sin_addr.s_addr,p,4);
    int n=sendto(fd,p+6,len-6,MSG_DONTWAIT,(struct sockaddr *)&addr,sizeof addr);
    int err=errno;close(fd);
    if(n!=len-6){radio_led_event(&led,0,PRB_LED_RED,3);return fail(err?err:ESP_FAIL);}
    wifi_used=now_ms();return PRB_OK;
}

static int ble_event(struct ble_gap_event *ev,void *arg){
    (void)arg;
    if(ev->type==BLE_GAP_EVENT_DISC){
        prx_ble_scan_ev(ev);
        struct ble_hs_adv_fields fields={0};
        bool parsed=ble_hs_adv_parse_fields(&fields,ev->disc.data,ev->disc.length_data)==0;
        if(ev->disc.addr.type<=1){
            portENTER_CRITICAL(&peer_mux);
            unsigned i=0;while(i<peer_count&&(peer_cache[i].type!=ev->disc.addr.type||memcmp(peer_cache[i].addr,ev->disc.addr.val,6)))i++;
            bool new_peer=i==peer_count;
            if(new_peer&&i==PRB_PEER_LIMIT&&(ev->disc.event_type==0||ev->disc.event_type==1)){
                for(unsigned k=0;k<peer_count;k++)if(!peer_cache[k].connectable){i=k;break;}
            }
            if(i<PRB_PEER_LIMIT){
                prb_peer_t *p=&peer_cache[i];
                if(new_peer){memset(p,0,sizeof *p);p->type=ev->disc.addr.type;memcpy(p->addr,ev->disc.addr.val,6);if(i==peer_count)peer_count++;}
                p->rssi=ev->disc.rssi;if(ev->disc.event_type==0||ev->disc.event_type==1)p->connectable=1;
                if(parsed&&fields.name&&fields.name_len){p->name_len=fields.name_len>32?32:fields.name_len;memcpy(p->name,fields.name,p->name_len);p->name[p->name_len]=0;}
            }
            portEXIT_CRITICAL(&peer_mux);
        }
        unsigned count=atomic_load(&ble_reports);
        if(count<65535u)atomic_fetch_add(&ble_reports,1);
    }else if(ev->type==BLE_GAP_EVENT_DISC_COMPLETE){
        if(atomic_load(&ble_mode)==PRB_SCANNING)atomic_store(&ble_mode,PRB_DONE);
    }else if(ev->type==BLE_GAP_EVENT_ADV_COMPLETE){
        if(atomic_load(&ble_mode)==PRB_ADVERTISING&&atomic_load(&ble_handle)==UINT16_MAX)atomic_store(&ble_mode,PRB_DONE);
    }else if(ev->type==BLE_GAP_EVENT_CONNECT){
        if(!ev->connect.status){
            atomic_store(&ble_handle,ev->connect.conn_handle);
            uint16_t h=ev->connect.conn_handle;struct ble_gap_conn_desc desc;
            bool hid=atomic_load(&ble_session)==BLE_SESSION_HID;
            bool pair=atomic_load(&pairing);
            bool secure=pair||hid||atomic_load(&ble_secure_target);
            int rc=ble_gap_conn_find(h,&desc);
            if(rc){ble_security_error(rc);return 0;}
            /* A non-pairing HID advertisement admits only a saved identity;
             * an automatic reconnect also matches the previous HID host. */
            if(hid&&!pair&&(!ble_known_bond(&desc.peer_id_addr)||
                !ble_target_accept(&desc.peer_id_addr))){
                ble_security_error(BLE_HS_EINVAL);(void)ble_gap_terminate(h,BLE_ERR_REM_USER_CONN_TERM);return 0;
            }
            if(secure&&!desc.sec_state.encrypted){
                atomic_store(&auth_window,true);atomic_store(&ble_mode,PRB_CONNECTING);
                rc=ble_gap_security_initiate(h);
                if(rc&&rc!=BLE_HS_EALREADY)ble_security_error(rc);
            }else{
                if(!ble_restored_identity(&desc)){ble_security_error(BLE_HS_EINVAL);return 0;}
                atomic_store(&security_flags,(desc.sec_state.encrypted?1u:0u)|(desc.sec_state.authenticated?2u:0u)|(desc.sec_state.bonded?4u:0u));
                atomic_store(&ble_mode,PRB_CONNECTED);
            }
        }
        else{atomic_store(&ble_retryable,!atomic_load(&pairing)&&atomic_load(&ble_session)!=BLE_SESSION_NONE);atomic_store(&ble_event_error,ev->connect.status);atomic_store(&ble_mode,PRB_ERROR);}
    }else if(ev->type==BLE_GAP_EVENT_ENC_CHANGE){
        if(ev->enc_change.conn_handle!=atomic_load(&ble_handle))return 0;
        struct ble_gap_conn_desc desc;
        atomic_store(&auth_action,0);
        if(!ev->enc_change.status&&!ble_gap_conn_find(ev->enc_change.conn_handle,&desc)&&desc.sec_state.encrypted){
            if(!ble_restored_identity(&desc)){ble_security_error(BLE_HS_EINVAL);return 0;}
            atomic_store(&security_flags,1u|(desc.sec_state.authenticated?2u:0u)|(desc.sec_state.bonded?4u:0u));
            atomic_store(&ble_mode,PRB_CONNECTED);
        }else ble_security_error(ev->enc_change.status?ev->enc_change.status:ESP_FAIL);
    }else if(ev->type==BLE_GAP_EVENT_PASSKEY_ACTION){
        if(ev->passkey.conn_handle!=atomic_load(&ble_handle))return 0;
        /* A reconnect may encrypt with existing keys, but must never
         * silently start a new authenticated pairing. */
        if(!atomic_load(&pairing)){ble_security_error(BLE_HS_EINVAL);return 0;}
        atomic_store(&auth_window,true);
        uint8_t action=ev->passkey.params.action;
        if(action==BLE_SM_IOACT_NUMCMP){atomic_store(&auth_code,ev->passkey.params.numcmp);atomic_store(&auth_action,1);}
        else if(action==BLE_SM_IOACT_INPUT){atomic_store(&auth_code,0);atomic_store(&auth_action,3);}
        else if(action==BLE_SM_IOACT_DISP){
            uint32_t pin=esp_random()%1000000u;
            struct ble_sm_io io={.action=BLE_SM_IOACT_DISP,.passkey=pin};
            atomic_store(&auth_code,pin);atomic_store(&auth_action,2);
            int rc=ble_sm_inject_io(ev->passkey.conn_handle,&io);if(rc)ble_security_error(rc);
        }else ble_security_error(ESP_ERR_NOT_SUPPORTED);
    }else if(ev->type==BLE_GAP_EVENT_REPEAT_PAIRING){
        /* A stale key requires explicit Forget on both peers. Do not
         * auto-delete the saved bond or enter an authentication loop. */
        ble_security_error(BLE_HS_EINVAL);return BLE_GAP_REPEAT_PAIRING_IGNORE;
    }else if(ev->type==BLE_GAP_EVENT_NOTIFY_RX){
        prx_ble_notify_rx(ev);
    }else if(ev->type==BLE_GAP_EVENT_SUBSCRIBE){
        prx_ble_subscribe(ev);
    }else if(ev->type==BLE_GAP_EVENT_DISCONNECT){
        if(ev->disconnect.conn.conn_handle!=atomic_load(&ble_handle))return 0;
        bool was_connected=atomic_load(&ble_mode)==PRB_CONNECTED;
        bool failed=atomic_load(&ble_mode)==PRB_ERROR;
        prx_ble_session_end();atomic_store(&auth_action,0);atomic_store(&auth_window,false);
        atomic_store(&ble_handle,UINT16_MAX);
        if(was_connected)atomic_store(&ble_mode,PRB_DONE);
        else if(!failed)ble_security_error(ev->disconnect.reason);
    }
    return 0;
}
static void ble_reset(int reason){
    atomic_store(&ble_synced,false);atomic_store(&ble_retryable,false);
    atomic_store(&ble_event_error,reason);
    atomic_store(&ble_mode,PRB_ERROR);
}
static void ble_sync(void){
    int e=ble_hs_util_ensure_addr(0);
    if(!e)e=ble_hs_id_infer_auto(0,&ble_addr_type);
    if(e){atomic_store(&ble_event_error,e);atomic_store(&ble_mode,PRB_ERROR);}
    else atomic_store(&ble_synced,true);
}
static void ble_host(void *arg){
    (void)arg;nimble_port_run();nimble_port_freertos_deinit();
}
static uint8_t ble_pending;
static esp_err_t ble_start(void){
    if(ble_initialized)return ble_host_stopped?ESP_ERR_INVALID_STATE:ESP_OK;
    atomic_store(&ble_synced,false);atomic_store(&ble_event_error,0);atomic_store(&ble_handle,UINT16_MAX);
    atomic_store(&ble_mode,PRB_STARTING);atomic_store(&ble_reports,0);
    esp_err_t e=nimble_port_init();if(e!=ESP_OK)return e;
    ble_initialized=true;ble_host_stopped=false;
    ble_hs_cfg.reset_cb=ble_reset;ble_hs_cfg.sync_cb=ble_sync;
    ble_hs_cfg.sm_io_cap=BLE_HS_IO_KEYBOARD_DISPLAY;ble_hs_cfg.sm_bonding=prx_ble_bond;ble_hs_cfg.sm_mitm=prx_ble_mitm;ble_hs_cfg.sm_sc=1;
    ble_hs_cfg.sm_our_key_dist=BLE_SM_PAIR_KEY_DIST_ENC|BLE_SM_PAIR_KEY_DIST_ID;
    ble_hs_cfg.sm_their_key_dist=BLE_SM_PAIR_KEY_DIST_ENC|BLE_SM_PAIR_KEY_DIST_ID;
    ble_svc_gap_init();ble_svc_gatt_init();ble_svc_gap_device_name_set("PicoRem");ble_store_config_init();
    int rc=prx_ble_register();
    if(rc){ble_host_stopped=true;esp_err_t de=nimble_port_deinit();if(!de)ble_initialized=false;return de?de:rc;}
    nimble_port_freertos_init(ble_host);
    return ESP_OK;
}
static esp_err_t ble_off(void){
    atomic_store(&hid_job_cancel,true);
    ble_pending=0;ble_cancel_retry();atomic_store(&ble_retryable,false);
    atomic_store(&auth_action,0);atomic_store(&auth_window,false);atomic_store(&pairing,false);
    if(ble_initialized){
        if(!ble_host_stopped){
            if(atomic_load(&ble_synced)){
                if(ble_gap_disc_active())(void)ble_gap_disc_cancel();
                if(ble_gap_adv_active())(void)ble_gap_adv_stop();
                if(st.ble==PRB_CONNECTING)(void)ble_gap_conn_cancel();
                unsigned h=atomic_load(&ble_handle);
                if(h!=UINT16_MAX){if(ble_hid_peer((uint16_t)h))prx_hid_release_all((uint16_t)h,now_ms());(void)ble_gap_terminate((uint16_t)h,BLE_ERR_REM_USER_CONN_TERM);}
            }
            int e=nimble_port_stop();if(e){st.ble=PRB_ERROR;return e;}
            ble_host_stopped=true;
        }
        esp_err_t e=nimble_port_deinit();if(e!=ESP_OK){st.ble=PRB_ERROR;return e;}
        ble_initialized=false;ble_host_stopped=false;
    }
    atomic_store(&hid_job_state,HJ_IDLE);hid_conn_policy=0;
    prx_ble_session_end();atomic_store(&ble_synced,false);
    atomic_store(&ble_mode,PRB_OFF);atomic_store(&ble_event_error,0);atomic_store(&ble_handle,UINT16_MAX);
    atomic_store(&ble_session,BLE_SESSION_NONE);atomic_store(&ble_secure_target,false);ble_target_clear();ble_hid_directed=false;st.ble=PRB_OFF;
    return ESP_OK;
}
static uint8_t ble_failed(int err){
    ESP_LOGE(TAG,"BLE failed: 0x%x",(unsigned)err);
    esp_err_t e=ble_off();st.ble=PRB_ERROR;radio_led_event(&led,1,PRB_LED_ORANGE,3);
    return fail(e?e:err);
}
static uint8_t ble_request(uint8_t op){
    if(ble_initialized&&(!atomic_load(&ble_synced)||st.ble!=PRB_ON||ble_pending))return PRB_BUSY;
    /* The existing Pair PicoRem action advertises a useful HID accessory
     * by default. Explicit PRX_HID_ENABLE=0 still selects generic GATT. */
    if(op==PRB_BLE_PAIR_ADV&&!prx_hid_configured&&!prx_hid_enabled){
        if(ble_initialized){ /* idle stack: restart to register HID service */
            esp_err_t e=ble_off();if(e)return ble_failed(e);
        }
        prx_hid_enabled=true;
    }
    esp_err_t e=ble_start();if(e!=ESP_OK)return ble_failed(e);
    bool pair=op==PRB_BLE_PAIR||op==PRB_BLE_PAIR_ADV||(op==PRX_BLE_ADV_OP&&prx_adv_mode==2);
    bool central=op==PRB_BLE_CONNECT||op==PRB_BLE_PAIR;
    bool hid=prx_hid_enabled&&(op==PRB_BLE_PAIR_ADV||(op==PRX_BLE_ADV_OP&&prx_adv_mode!=0));
    atomic_store(&ble_session,central?BLE_SESSION_CENTRAL:hid?BLE_SESSION_HID:BLE_SESSION_NONE);
    ble_target_clear();ble_hid_directed=false;ble_require_bond=false;atomic_store(&ble_retryable,false);atomic_store(&ble_secure_target,false);
    pr_ble_retry_reset(&ble_retry,central&&!pair?PR_BLE_RETRY_CENTRAL:PR_BLE_RETRY_NONE);ble_retry_adv=false;
    atomic_store(&pairing,pair);atomic_store(&security_flags,0);atomic_store(&auth_action,0);
    ble_pending=op;st.ble=PRB_STARTING;ble_deadline=now_ms()+5000u;return PRB_OK;
}
static uint8_t ble_connect(const uint8_t *p,uint8_t len,uint8_t op){
    if(len!=7)return PRB_BAD_LENGTH;
    if(p[0]>1)return PRB_BAD_VALUE;
    if(ble_initialized&&(!atomic_load(&ble_synced)||st.ble!=PRB_ON||ble_pending))return PRB_BUSY;
    ble_target.type=p[0];memcpy(ble_target.val,p+1,6);
    return ble_request(op);
}
static uint8_t ble_write(const uint8_t *p,uint8_t len){
    if(len<3||len>22||!prb_u16(p))return PRB_BAD_LENGTH;
    if(st.ble!=PRB_CONNECTED)return PRB_BAD_VALUE;
    int rc=ble_gattc_write_no_rsp_flat((uint16_t)atomic_load(&ble_handle),prb_u16(p),p+2,len-2);
    if(rc){radio_led_event(&led,1,PRB_LED_ORANGE,3);return fail(rc);}
    ble_used=now_ms();return PRB_OK;
}
static bool ble_schedule_retry(uint32_t now){
    if(pr_hid_tx_pending(&hid_tx)||st.power!=PRB_ACTIVE||!atomic_load(&ble_synced)||!pr_ble_retry_schedule(&ble_retry,now))return false;
    ble_pending=0;atomic_store(&pairing,false);atomic_store(&auth_action,0);atomic_store(&security_flags,0);
    atomic_store(&ble_mode,PRB_CONNECTING);st.ble=PRB_CONNECTING;
    ble_deadline=ble_retry.due+15000u;
    ESP_LOGI(TAG,"BLE reconnect %u/%u in %lu ms",ble_retry.attempts,PR_BLE_RETRY_MAX,(unsigned long)(ble_retry.due-now));return true;
}
static void ble_update(void){
    if(!ble_initialized)return;
    if(ble_host_stopped||st.ble==PRB_ERROR){
        uint32_t error=st.error;(void)ble_off();st.ble=PRB_ERROR;st.error=error;return;
    }
    uint32_t now=now_ms();
    int err=atomic_exchange(&ble_event_error,0);
    if(err){
        if(atomic_exchange(&ble_retryable,false)&&ble_schedule_retry(now))return;
        (void)ble_failed(err);return;
    }
    if(ble_retry.pending){
        if(!pr_ble_retry_take(&ble_retry,now))return;
        ble_retry_adv=ble_retry.kind==PR_BLE_RETRY_HID;
        ble_pending=ble_retry_adv?PRX_BLE_ADV_OP:PRB_BLE_CONNECT;
    }
    if(ble_pending&&atomic_load(&ble_synced)){
        int rc;
        if(ble_pending==PRX_BLE_IDLE_OP){rc=0;atomic_store(&ble_mode,PRB_ON);ble_used=now;}
        else if(ble_pending==PRB_BLE_SCAN){
            struct ble_gap_disc_params params={.passive=0,.filter_duplicates=0};
            portENTER_CRITICAL(&peer_mux);peer_count=0;memset(peer_cache,0,sizeof peer_cache);portEXIT_CRITICAL(&peer_mux);
            atomic_store(&ble_reports,0);
            atomic_store(&ble_mode,PRB_SCANNING);
            ble_deadline=now+12000u;
            rc=ble_gap_disc(ble_addr_type,8000,&params,ble_event,NULL);
        }else if(ble_pending==PRB_BLE_CONNECT||ble_pending==PRB_BLE_PAIR){
            rc=ble_cache_bonds();if(rc){(void)ble_failed(rc);return;}
            bool known=ble_known_bond(&ble_target);
            if(ble_require_bond&&!known){(void)ble_failed(BLE_HS_EINVAL);return;}
            atomic_store(&ble_secure_target,known);
            atomic_store(&ble_mode,PRB_CONNECTING);
            bool pair=atomic_load(&pairing);
            /* Four bounded 8s connect attempts + backoff fit the existing
             * 45s RP2040 route window absent a separate security exchange. */
            ble_deadline=now+(pair?60000u:11000u);
            rc=ble_gap_connect(ble_addr_type,&ble_target,pair?12000:8000,NULL,ble_event,NULL);
        }else{
            bool retry=ble_retry_adv;ble_retry_adv=false;
            bool custom=ble_pending==PRX_BLE_ADV_OP&&!retry;
            bool connectable=retry||(custom?prx_adv_mode!=0:atomic_load(&pairing));
            ble_addr_t direct_peer={0};
            bool targeted=atomic_load(&ble_session)==BLE_SESSION_HID&&ble_target_get(&direct_peer)&&!atomic_load(&pairing);
            bool directed=targeted&&(retry?ble_retry.attempts==1u:ble_hid_directed);
            uint16_t duration=retry?(directed?3u:4u):custom?prx_adv_seconds:(atomic_load(&pairing)?60u:10u);
            if(atomic_load(&ble_session)==BLE_SESSION_HID){
                rc=ble_cache_bonds();if(rc){(void)ble_failed(rc);return;}
                if(targeted&&!ble_known_bond(&direct_peer)){
                    if(pr_hid_tx_pending(&hid_tx))pr_hid_tx_finish(&hid_tx,PRX_HID_FAILED,PRX_HID_ERR_BOND);
                    (void)ble_failed(BLE_HS_EINVAL);return;
                }
            }
            const char *name="PicoRem";
            ble_uuid16_t hid=BLE_UUID16_INIT(0x1812);
            struct ble_hs_adv_fields fields={.flags=BLE_HS_ADV_F_DISC_GEN|BLE_HS_ADV_F_BREDR_UNSUP,.name=(const uint8_t *)name,.name_len=7,.name_is_complete=1};
            if(prx_hid_enabled){fields.uuids16=&hid;fields.num_uuids16=1;fields.uuids16_is_complete=1;fields.appearance=0x03c1;fields.appearance_is_present=1;}
            struct ble_gap_adv_params params={.conn_mode=connectable?BLE_GAP_CONN_MODE_UND:BLE_GAP_CONN_MODE_NON,.disc_mode=BLE_GAP_DISC_MODE_GEN};
            direct_peer.type&=1u;
            if(directed){
                /* Low-duty directed advertising allows a bounded multi-second
                 * attempt; identity is still reverified after encryption. */
                params.conn_mode=BLE_GAP_CONN_MODE_DIR;params.disc_mode=BLE_GAP_DISC_MODE_NON;
                params.itvl_min=32;params.itvl_max=64;rc=0;
            }else if(prx_adv_custom&&!retry&&!targeted){rc=ble_gap_adv_set_data(prx_adv,prx_adv_n);if(!rc)rc=ble_gap_adv_rsp_set_data(prx_scan_rsp,prx_rsp_n);}
            else{rc=ble_gap_adv_set_fields(&fields);if(!rc)rc=ble_gap_adv_rsp_set_data(prx_scan_rsp,0);}
            if(!rc){
                atomic_store(&ble_mode,PRB_ADVERTISING);
                ble_deadline=now+(uint32_t)duration*1000u+5000u;
                rc=ble_gap_adv_start(ble_addr_type,directed?&direct_peer:NULL,(int32_t)duration*1000,&params,ble_event,NULL);
            }
        }
        ble_pending=0;
        if(rc){(void)ble_failed(rc);return;}
    }
    if(atomic_exchange(&auth_window,false))ble_deadline=now+60000u;
    uint8_t old=st.ble;
    uint8_t mode=(uint8_t)atomic_load(&ble_mode);
    /* A callback may publish an error after this tick's exchange above.
     * Preserve the native error and retry intent for the next tick. */
    if(mode==PRB_ERROR)return;
    st.ble=mode;
    st.peers=(uint16_t)atomic_load(&ble_reports);
    if(st.ble==PRB_DONE){
        /* A lost connected link can be re-established while the host
         * remains active. A scan or expired advertisement never retries. */
        if((ble_retry.connected||(ble_retry.kind==PR_BLE_RETRY_HID&&ble_retry.attempts))&&ble_schedule_retry(now))return;
        esp_err_t e=ble_off();if(e){(void)ble_failed(e);return;}st.ble=PRB_DONE;ESP_LOGI(TAG,"BLE session complete: %u reports, radio off",(unsigned)st.peers);
    }else if(st.ble==PRB_CONNECTED){
        unsigned h=atomic_load(&ble_handle);
        if(old!=PRB_CONNECTED){
            ble_used=now;hid_conn_policy=0;st.error=0;radio_led_event(&led,1,PRB_LED_BLUE,2);
            unsigned session=atomic_load(&ble_session);
            if(session==BLE_SESSION_CENTRAL)ble_retry.kind=PR_BLE_RETRY_CENTRAL;
            else if(session==BLE_SESSION_HID&&h!=UINT16_MAX){
                struct ble_gap_conn_desc desc;
                if(!ble_gap_conn_find((uint16_t)h,&desc)&&desc.sec_state.encrypted&&desc.sec_state.bonded){
                    ble_target_set(&desc.peer_id_addr);ble_retry.kind=PR_BLE_RETRY_HID;
                }
            }
            pr_ble_retry_connected(&ble_retry,now);atomic_store(&pairing,false);
        }
        /* Ask once per policy transition; the central may reject. Preserve
         * negotiated parameters in that case, never restart the link. Only
         * the new autonomous path opts in, not legacy GATT or HID sessions. */
        ble_addr_t current_peer;
        if(h!=UINT16_MAX&&ble_hid_peer((uint16_t)h)&&hid_tx.token&&ble_target_get(&current_peer)&&
           pr_ble_identity_equal(hid_tx.route[0],hid_tx.route+1,current_peer.type,current_peer.val)){
            uint8_t want=pr_hid_tx_pending(&hid_tx)||(uint32_t)(now-ble_used)<3000u?1u:2u;
            if(want!=hid_conn_policy){
                hid_conn_policy=want;
                struct ble_gap_upd_params params={.itvl_min=want==1?12:36,.itvl_max=want==1?24:60,
                   .latency=want==1?0:3,.supervision_timeout=400,.min_ce_len=0,.max_ce_len=0};
                (void)ble_gap_update_params((uint16_t)h,&params);
            }
        }
        if(h!=UINT16_MAX&&ble_hid_peer((uint16_t)h)&&!prx_hid_tick((uint16_t)h,now)){
            ESP_LOGW(TAG,"HID release failed; disconnecting rather than retaining a held key");
            (void)ble_failed(BLE_HS_EINVAL);return;
        }
        if(radio_idle(now,ble_used)){esp_err_t e=ble_off();if(e)(void)ble_failed(e);}
    }else if(st.ble==PRB_ON){if(radio_idle(now,ble_used)){esp_err_t e=ble_off();if(e)(void)ble_failed(e);}}
    else if(radio_due(now,ble_deadline))(void)ble_failed(ESP_ERR_TIMEOUT);
}

#include "hid_transaction_runtime.h"
#include "ble_commands_v1.h"

static uint8_t standby(void){
    hid_tx_shutdown();
    pr_mqtt_power_down(true);
    if(pr_mqtt_active())return PRB_BUSY; /* wait for SDK worker cleanup before sleep */
    /* Never claim standby until every peripheral has actually stopped. */
    radio_led_reset(&led,now_ms());rgb_test_active=false;
    esp_err_t a=wifi_off(),b=ble_off(),c=rgb_ready?rgb_set(0):ESP_OK;
    if(a||b||c)return fail(a?a:b?b:c);
    if(atomic_load(&mqtt_cleanup_unsafe))return fail(ESP_ERR_INVALID_STATE);
    st.power=PRB_STANDBY;modem_attached=false;modem_event_valid=false;
    return PRB_OK;
}
/* Arm only after shutting down all radio activity. The acknowledgement goes
 * out first; CPU suspension is deliberately delayed to leave the wire idle.
 * Recovery remains available, but is less frequent once UART wake has
 * actually been followed by a valid HELLO. */
static uint8_t prepare_sleep(void){
    hid_tx_shutdown();
    if(!(st.caps&PRB_CAP_LIGHT_SLEEP))return PRB_UNSUPPORTED;
    uint8_t r=standby();if(r!=PRB_OK){st.last_wake=PRB_WAKE_REJECTED;prb_suspend_fail(&suspend_retry,now_ms());return r;}
    esp_err_t e=uart_set_wakeup_threshold(BR_UART,3);
    if(e==ESP_OK)e=esp_sleep_enable_uart_wakeup(BR_UART);
    if(e==ESP_OK)e=esp_sleep_enable_timer_wakeup(prb_recovery_us(&sleep_policy));
    if(e!=ESP_OK){
        (void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_UART);
        (void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_TIMER);
        st.last_wake=PRB_WAKE_REJECTED;prb_suspend_fail(&suspend_retry,now_ms());return fail(e);
    }
    suspend_retry.pending=false; /* keep backoff until actual sleep succeeds */
    sleep_armed=true;sleep_due=now_ms()+PRB_SLEEP_GUARD_MS;
    st.power=PRB_LIGHT_SLEEP;return PRB_OK;
}
static void cancel_sleep(void){
    prb_suspend_clear(&suspend_retry); /* a fresh valid host frame wins */
    if(!sleep_armed)return;
    sleep_armed=false;st.power=PRB_STANDBY;
    (void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_UART);
    (void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_TIMER);
}
static void sleep_update(void){
    if(!sleep_armed||(int32_t)(now_ms()-sleep_due)<0)return;
    /* Never discard an arriving wake preamble or valid partial frame.
     * Recheck after draining TX: a request received here wins over sleep. */
    size_t pending=0;
    if(uart_get_buffered_data_len(BR_UART,&pending)!=ESP_OK||pending||
       !prb_sleep_rx_quiet(&sleep_policy,now_ms())){
        sleep_due=now_ms()+50u;return;
    }
    esp_err_t e=uart_wait_tx_done(BR_UART,pdMS_TO_TICKS(100));
    if(e==ESP_OK){
        if(uart_get_buffered_data_len(BR_UART,&pending)!=ESP_OK||pending){
            sleep_due=now_ms()+50u;return;
        }
        memset(&parser,0,sizeof parser); /* only expired fragment, RX queue untouched */
        sleep_armed=false;
        modem_pm_request(false);
        e=esp_light_sleep_start();
    }
    sleep_armed=false;
    st.power=PRB_STANDBY;
    lease=now_ms();
    (void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_UART);
    (void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_TIMER);
    if(e!=ESP_OK){
        st.last_wake=PRB_WAKE_REJECTED;st.result=fail(e);
        prb_suspend_fail(&suspend_retry,now_ms());
        ESP_LOGW(TAG,"Light sleep rejected: %s",esp_err_to_name(e));return;
    }
    prb_suspend_clear(&suspend_retry);
    esp_sleep_wakeup_cause_t cause=esp_sleep_get_wakeup_cause();
    st.result=PRB_OK;st.error=0;
    if(cause==ESP_SLEEP_WAKEUP_UART){
        st.last_wake=PRB_WAKE_UART;
        if(st.uart_wakes!=UINT16_MAX)st.uart_wakes++;
        prb_sleep_woke(&sleep_policy,true,now_ms());
        /* Do not flush after wake; the second preamble clears the hardware
         * wake indication and the parser accepts the subsequent fresh HELLO. */
    }else if(cause==ESP_SLEEP_WAKEUP_TIMER){
        st.last_wake=PRB_WAKE_TIMER;
        if(st.timer_wakes!=UINT16_MAX)st.timer_wakes++;
        /* A bounded recovery listen stays available to a valid request. */
        st.result=prepare_sleep();
        if(st.result==PRB_OK){
            st.power=PRB_STANDBY;sleep_due=now_ms()+prb_recovery_listen_ms(&sleep_policy);
        }
    }else{st.last_wake=PRB_WAKE_OTHER;prb_sleep_woke(&sleep_policy,false,now_ms());}
    ESP_LOGI(TAG,"Wake: cause=%d uart=%u timer=%u",cause,(unsigned)st.uart_wakes,(unsigned)st.timer_wakes);
}
static uint8_t command(const prb_frame_t *f){
    const bool variable=(f->op>=PRB_WIFI_CONNECT&&f->op<=PRB_BLE_WRITE)||f->op==PRB_BLE_PAIR||f->op==PRB_BLE_AUTH||f->op==PRB_TCP_IO||f->op==PRB_TCP_LISTEN;
    const uint8_t need=(f->op==PRB_POWER||f->op==PRB_RGB||f->op==PRB_KEEPALIVE||f->op==PRB_WIFI_AP||f->op==PRB_BLE_PEER)?1:0;
    if(!variable&&f->len!=need)return PRB_BAD_LENGTH;
    if(f->op==PRB_WIFI_AP)return f->data[0]<st.aps?PRB_OK:PRB_BAD_VALUE;
    if(f->op==PRB_BLE_PEER){portENTER_CRITICAL(&peer_mux);bool ok=f->data[0]<peer_count;portEXIT_CRITICAL(&peer_mux);return ok?PRB_OK:PRB_BAD_VALUE;}
    if(f->op==PRB_HELLO||f->op==PRB_STATUS||f->op==PRB_INFO||f->op==PRB_DETAIL)return PRB_OK;
    if(f->op==PRB_POWER){
        if(f->data[0]==PRB_STANDBY)return standby();
        if(f->data[0]==PRB_LIGHT_SLEEP)return prepare_sleep();
        if(f->data[0]!=PRB_ACTIVE)return PRB_BAD_VALUE;
        st.power=PRB_ACTIVE;return PRB_OK;
    }
    if(f->op==PRB_WIFI_OFF){pr_mqtt_power_down(false);esp_err_t e=wifi_off();return e?fail(e):PRB_OK;}
    if(f->op==PRB_BLE_OFF){hid_tx_shutdown();esp_err_t e=ble_off();return e?fail(e):PRB_OK;}
    if(st.power!=PRB_ACTIVE)return PRB_ASLEEP;
    if(pr_hid_tx_pending(&hid_tx)&&(f->op==PRB_BLE_SCAN||f->op==PRB_BLE_ADV||f->op==PRB_BLE_PAIR_ADV||
       f->op==PRB_BLE_CONNECT||f->op==PRB_BLE_PAIR||f->op==PRB_BLE_WRITE||f->op==PRB_BLE_AUTH)){
        if(!pr_hid_tx_prepare(&hid_tx))return PRB_BUSY;
        bool started=hid_tx.phase!=HT_SELECT;hid_tx_shutdown();
        if(started){esp_err_t e=ble_off();if(e)return fail(e);}
    }
    switch(f->op){
    case PRB_WIFI_SCAN:if(atomic_load(&mqtt_cleanup_unsafe))return fail(ESP_ERR_INVALID_STATE);return wifi_scan();
    case PRB_BLE_SCAN:case PRB_BLE_ADV:case PRB_BLE_PAIR_ADV:return ble_request(f->op);
    case PRB_WIFI_CONNECT:if(atomic_load(&mqtt_cleanup_unsafe))return fail(ESP_ERR_INVALID_STATE);return wifi_connect(f->data,f->len);
    case PRB_BLE_CONNECT:case PRB_BLE_PAIR:return ble_connect(f->data,f->len,f->op);
    case PRB_TCP_LISTEN:{
        if(f->len!=4)return PRB_BAD_LENGTH;
        uint16_t port=prb_u16(f->data),seconds=prb_u16(f->data+2);
        if(!seconds){modem_port=0;prb_tcp_stop(&tcp);wifi_used=now_ms();return PRB_OK;}
        bool persistent=modem_attached&&seconds==PRX_MODEM_PERSIST;
        if(!port||(!persistent&&seconds>300)||st.wifi!=PRB_CONNECTED)return PRB_BAD_VALUE;
        int e=prb_tcp_listen(&tcp,port,seconds,now_ms());
        if(!e)modem_port=persistent?port:0;
        return e?fail(e):PRB_OK;
    }
    case PRB_TCP_IO:
        if(st.wifi!=PRB_CONNECTED||tcp.listener<0)return PRB_BAD_VALUE;
        return prb_tcp_queue(&tcp,f->data,f->len,now_ms());
    case PRB_BLE_AUTH:{
        if(f->len!=5)return PRB_BAD_LENGTH;
        uint32_t v=prb_u32(f->data+1);unsigned a=atomic_load(&auth_action),h=atomic_load(&ble_handle);
        if(h==UINT16_MAX||f->data[0]!=a||!(a==1||a==3)||(a==1?v>1:v>999999u))return PRB_BAD_VALUE;
        struct ble_sm_io io={0};io.action=a==1?BLE_SM_IOACT_NUMCMP:BLE_SM_IOACT_INPUT;
        if(a==1)io.numcmp_accept=v;else io.passkey=v;
        int rc=ble_sm_inject_io((uint16_t)h,&io);if(rc)return fail(rc);
        atomic_store(&auth_action,0);return PRB_OK;
    }
    case PRB_WIFI_SEND:return wifi_send(f->data,f->len);
    case PRB_BLE_WRITE:return ble_write(f->data,f->len);
    case PRB_KEEPALIVE:{
        uint8_t mask=f->data[0];
        if(!mask||(mask&~3u))return PRB_BAD_VALUE;
        if(((mask&PRB_WIFI_MASK)&&st.wifi!=PRB_CONNECTED)||((mask&PRB_BLE_MASK)&&st.ble!=PRB_CONNECTED))return PRB_BAD_VALUE;
        if(mask&PRB_WIFI_MASK)wifi_used=now_ms();
        if(mask&PRB_BLE_MASK)ble_used=now_ms();
        return PRB_OK;
    }
    case PRB_RGB:{
        if(f->data[0]>PRB_LED_ORANGE)return PRB_BAD_VALUE;
        if(!rgb_ready)return PRB_UNSUPPORTED;
        if(!f->data[0]){rgb_test_active=false;radio_led_reset(&led,now_ms());esp_err_t e=rgb_set(0);return e?fail(e):PRB_OK;}
        /* Acknowledge only after RMT completes; do not merely queue the test.
           A single 450 ms flash at higher brightness is easy to observe. */
        esp_err_t e=rgb_write(f->data[0],true);
        if(e!=ESP_OK){ESP_LOGE(TAG,"RGB test failed: %s",esp_err_to_name(e));return fail(e);}
        rgb_test_active=true;rgb_test_until=now_ms()+450u;return PRB_OK;
    }
    default:return PRB_UNSUPPORTED;
    }
}
static void prx_baud_tick(uint32_t now){
    if(baud_switch_pending&&radio_due(now,baud_switch_at)){
        baud_switch_pending=false;
        if(uart_set_baudrate(BR_UART,baud_target)==ESP_OK){
            bridge_baud=baud_target;baud_unconfirmed=true;baud_confirm_at=now+3000u;
            memset(&parser,0,sizeof parser);(void)uart_flush_input(BR_UART);
        }
    }
    if(baud_unconfirmed&&radio_due(now,baud_confirm_at)){
        (void)uart_set_baudrate(BR_UART,PRB_BAUD);bridge_baud=PRB_BAUD;baud_unconfirmed=false;
        memset(&parser,0,sizeof parser);(void)uart_flush_input(BR_UART);
    }
}
static uint8_t extension(const prb_frame_t *f,uint8_t *out,uint8_t *n){
    *n=0;if(!f->len)return PRB_BAD_LENGTH;
    uint8_t op=f->data[0],len=f->len-1;const uint8_t *p=f->data+1;
    uint32_t now=now_ms();int32_t native=0;uint8_t result=PRB_OK;
    if(op==PRX_INFO){
        if(len)return PRB_BAD_LENGTH;
        out[0]=PRX_ABI_MAJOR;out[1]=PRX_ABI_MINOR;
        prb_put32(out+2,PRX_F_TCP|PRX_F_UDP|PRX_F_MULTICAST|PRX_F_DNS|PRX_F_TLS|PRX_F_GATT_CLIENT|PRX_F_GATT_SERVER|PRX_F_HID|PRX_F_BONDS|PRX_F_BAUD|PRX_F_RAW_ADV|PRB_BULK_FEATURE|PRX_F_MODEM|PRX_F_HID_TX|PRX_F_MQTT);
        out[6]=PRX_NET_SLOTS;out[7]=1;out[8]=PRX_GATT_SERVICES;out[9]=PRX_GATT_CHARS;
        prb_put16(out+10,PRX_NET_BLOCK);prb_put16(out+12,PRX_CA_MAX);prb_put32(out+14,bridge_baud);*n=18;return PRB_OK;
    }
    if(op==PRX_DIAG){
        if(len)return PRB_BAD_LENGTH;
        prb_put32(out,esp_get_free_heap_size());prb_put32(out+4,esp_get_minimum_free_heap_size());prb_put32(out+8,now);
        prb_put32(out+12,prx_frames_rx);prb_put32(out+16,prx_frames_tx);prb_put32(out+20,prx_errors);
        portENTER_CRITICAL(&prx_ble_mux);prb_put32(out+24,prx_ble_events.lost);out[28]=prx_ble_events.count;portEXIT_CRITICAL(&prx_ble_mux);
        out[29]=(uint8_t)net_v1.count;out[30]=(uint8_t)atomic_load(&dns_state);out[31]=ble_initialized?1u:0u;
        prb_put32(out+32,bridge_baud);*n=36;return PRB_OK;
    }
    if(st.power!=PRB_ACTIVE)return PRB_ASLEEP;
    if(op>=PRX_HID_TX_START&&op<=PRX_HID_BATTERY)return hid_tx_command(op,p,len,out,n,now);
    if(op>=PRX_MQTT_BEGIN&&op<=PRX_MQTT_BROKER_CLEAR)return pr_mqtt_command(op,p,len,out,n,now);
    if(pr_hid_tx_pending(&hid_tx)&&((op>=PRX_BLE_START&&op<=PRX_BLE_RECONNECT)||
       op==PRX_MODEM_BLE_TARGET||op==PRX_MODEM_BLE_WRITE)){
        if(op==PRX_BLE_DISCONNECT){hid_tx_shutdown();esp_err_t e=ble_off();return e?fail(e):PRB_OK;}
        if(op!=PRX_BLE_LINK&&op!=PRX_BLE_EVENT&&op!=PRX_BLE_BONDS){
            if(!pr_hid_tx_prepare(&hid_tx))return PRB_BUSY;
            bool started=hid_tx.phase!=HT_SELECT;hid_tx_shutdown();
            if(started){esp_err_t e=ble_off();if(e)return fail(e);}
        }
    }
    if(op==PRX_MODEM_ATTACH){
        if(len)return PRB_BAD_LENGTH;
        modem_attached=true;modem_event_valid=false;
        return PRB_OK;
    }
    if(op==PRX_MODEM_LAN){
        if(!modem_attached)return PRB_UNSUPPORTED;
        if(len<5||!prb_u16(p)||!p[2]||p[2]>32||p[3]>63||
           len!=4u+p[2]+p[3]||(p[3]&&p[3]<8)||memchr(p+4,0,len-4))return PRB_BAD_VALUE;
        uint16_t port=prb_u16(p);
        if(st.wifi==PRB_CONNECTED){
            int e=prb_tcp_listen(&tcp,port,PRX_MODEM_PERSIST,now);
            if(e)return fail(e);
        }else if(st.wifi!=PRB_CONNECTING){
            uint8_t r=wifi_connect(p+2,(uint8_t)(len-2));
            if(r!=PRB_OK)return r;
        }
        modem_port=port;modem_listen_attempts=0;modem_listen_at=now;return PRB_OK;
    }
    if(op==PRX_MODEM_BLE_TARGET||op==PRX_MODEM_BLE_WRITE){
        if(!modem_attached)return PRB_UNSUPPORTED;
        if((op==PRX_MODEM_BLE_TARGET&&len!=7)||
           (op==PRX_MODEM_BLE_WRITE&&(len<10||len>29||!prb_u16(p+7)))||p[0]>3)return PRB_BAD_LENGTH;
        /* Resolve the actual connected identity locally. A BAD_VALUE from
         * targeted WRITE proves no bytes were submitted, never a retry of
         * an uncertain GATT write. */
        struct ble_gap_conn_desc peer;unsigned h=atomic_load(&ble_handle);
        bool match=st.ble==PRB_CONNECTED&&h!=UINT16_MAX&&
            !ble_gap_conn_find((uint16_t)h,&peer)&&
            (peer.peer_id_addr.type&1u)==(p[0]&1u)&&!memcmp(peer.peer_id_addr.val,p+1,6);
        if(op==PRX_MODEM_BLE_WRITE)return match?ble_write(p+7,(uint8_t)(len-7)):PRB_BAD_VALUE;
        if(match)return PRB_OK;
        if(st.ble==PRB_STARTING||st.ble==PRB_CONNECTING)return PRB_BUSY;
        if(ble_initialized&&st.ble!=PRB_ON){esp_err_t e=ble_off();if(e)return fail(e);}
        uint8_t target[7];memcpy(target,p,7);target[0]&=1u;
        return ble_connect(target,7,PRB_BLE_CONNECT);
    }
    if(op==PRX_CLOCK){
        if(len!=8)return PRB_BAD_LENGTH;
        uint64_t seconds=(uint64_t)prb_u32(p)|((uint64_t)prb_u32(p+4)<<32);
        if(seconds<1577836800ULL||seconds>4102444800ULL)return PRB_BAD_VALUE;
        struct timeval tv={.tv_sec=(time_t)seconds,.tv_usec=0};if(settimeofday(&tv,NULL)){st.error=errno;return PRB_HW_ERROR;}return PRB_OK;
    }
    if(op==PRX_UART){
        if(len!=4)return PRB_BAD_LENGTH;
        uint32_t rate=prb_u32(p);if(rate!=115200&&rate!=230400&&rate!=460800&&rate!=921600)return PRB_BAD_VALUE;
        if(baud_switch_pending||baud_unconfirmed)return PRB_BUSY;
        if(rate!=bridge_baud){baud_target=rate;baud_switch_pending=true;}
        prb_put32(out,rate);prb_put16(out+4,60);prb_put16(out+6,3000);*n=8;return PRB_OK;
    }
    if(op==PRX_WIFI_INFO){
        if(len)return PRB_BAD_LENGTH;
        if(st.wifi!=PRB_CONNECTED)return PRB_BAD_VALUE;
        esp_netif_ip_info_t ip={0};esp_netif_dns_info_t dns={0};wifi_ap_record_t ap={0};
        esp_err_t e=esp_netif_get_ip_info(station,&ip);if(e)return fail(e);
        memset(out,0,25);memcpy(out,&ip.ip.addr,4);memcpy(out+4,&ip.netmask.addr,4);memcpy(out+8,&ip.gw.addr,4);
        if(!esp_netif_get_dns_info(station,ESP_NETIF_DNS_MAIN,&dns)&&dns.ip.type==ESP_IPADDR_TYPE_V4)memcpy(out+12,&dns.ip.u_addr.ip4.addr,4);
        if(!esp_wifi_sta_get_ap_info(&ap)){out[16]=(uint8_t)ap.rssi;out[17]=ap.primary;memcpy(out+18,ap.bssid,6);out[24]=1;}
        *n=25;return PRB_OK;
    }
    if(op>=PRX_DNS_START&&op<=PRX_NET_OPTION){
        if(op==PRX_TLS_CONNECT&&pr_mqtt_tls_active())return PRB_BUSY;
        if(st.wifi!=PRB_CONNECTED&&op!=PRX_DNS_RESULT&&!(op>=PRX_CA_BEGIN&&op<=PRX_CA_CLEAR))return PRB_BAD_VALUE;
        result=prx_net_command(op,p,len,out,n,now,&native);
        if(result==PRB_OK&&(op<PRX_CA_BEGIN||op==PRX_NET_OPTION))wifi_used=now;
    }else if(op>=PRX_BLE_START&&op<=PRX_BLE_RECONNECT)result=prx_ble_command(op,p,len,out,n,now,&native);
    else result=PRB_UNSUPPORTED;
    if(native)st.error=(uint32_t)native;
    return result;
}
static void bridge_detail(uint8_t *body,uint32_t now){
    prb_detail_t d={0};
    if(st.wifi==PRB_CONNECTED){esp_netif_ip_info_t ip;if(!esp_netif_get_ip_info(station,&ip))memcpy(d.ip,&ip.ip.addr,4);}
    d.lan_seconds=pr_tcp_remaining(&tcp,now);
    portENTER_CRITICAL(&peer_mux);d.peer_count=peer_count;portEXIT_CRITICAL(&peer_mux);
    d.auth=(uint8_t)atomic_load(&auth_action);d.code=atomic_load(&auth_code);d.security=(uint8_t)atomic_load(&security_flags);
    prb_detail_encode(body,&st,&d);
}
/* Coalesced state snapshots, not an unbounded event queue. Preserve every
 * request's correlated ACK separately; existing BLE data events keep
 * their queued/acknowledged PRX_BLE_EVENT path. Reassert unread TCP data
 * periodically so a lost hint never stalls the HTTP server. */
static void modem_event_tick(uint32_t now){
    if(!modem_attached||baud_switch_pending||baud_unconfirmed||sleep_armed)return;
    bool tcp_ready=pr_tcp_pending(&tcp);
    uint8_t body[PRX_MODEM_EVENT_SIZE]={0},signature[PRX_MODEM_EVENT_SIZE];
    bridge_detail(body,now);
    body[PRB_DETAIL_SIZE]=(tcp_ready?PRX_MODEM_TCP_READY:0)|(modem_port?PRX_MODEM_LAN_WANTED:0);
    memcpy(signature,body,sizeof signature);
    signature[0]=signature[5]=signature[8]=signature[9]=0; /* ACK result, RGB pulses, scan report count */
    /* Report only fixed listener state (not a changing legacy countdown). */
    if(prb_u16(signature+24))prb_put16(signature+24,PRX_MODEM_PERSIST);
    bool changed=!modem_event_valid||memcmp(signature,modem_last_event,sizeof signature)!=0;
    if((uint32_t)(now-modem_event_at)<50u||
       (!changed&&(!tcp_ready||(uint32_t)(now-modem_event_at)<250u)))return;
    uint8_t frame[PRB_MAX_FRAME];
    size_t n=prb_encode(frame,0,PRX_MODEM_EVENT,body,sizeof body);
    if(n&&uart_write_bytes(BR_UART,frame,n)==(int)n){
        memcpy(modem_last_event,signature,sizeof signature);modem_event_valid=true;modem_event_at=now;++prx_frames_tx;
    }
}
void app_main(void){
    ESP_LOGI(TAG,"PicoRem Wireless Modem 1.7 startup");
    modem_pm_init();
    radio_led_reset(&led,now_ms());
    esp_err_t e=rgb_init();
    if(e!=ESP_OK){st.caps&=(uint8_t)~PRB_CAP_RGB;st.error=(uint32_t)e;ESP_LOGE(TAG,"RGB init: %s",esp_err_to_name(e));}
    else rgb_boot_test();
    e=nvs_flash_init();
    if(e==ESP_ERR_NVS_NO_FREE_PAGES||e==ESP_ERR_NVS_NEW_VERSION_FOUND){
        ESP_ERROR_CHECK(nvs_flash_erase());e=nvs_flash_init();
    }
    ESP_ERROR_CHECK(e);
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    station=esp_netif_create_default_wifi_sta();
    if(!station)ESP_ERROR_CHECK(ESP_ERR_NO_MEM);
    ESP_ERROR_CHECK(esp_event_handler_register(WIFI_EVENT,ESP_EVENT_ANY_ID,wifi_event,NULL));
    ESP_ERROR_CHECK(esp_event_handler_register(IP_EVENT,IP_EVENT_STA_GOT_IP,wifi_event,NULL));
    ESP_ERROR_CHECK(esp_event_handler_register(IP_EVENT,IP_EVENT_STA_LOST_IP,wifi_event,NULL));
    uart_config_t uart={.baud_rate=PRB_BAUD,.data_bits=UART_DATA_8_BITS,
       .parity=UART_PARITY_DISABLE,.stop_bits=UART_STOP_BITS_1,.flow_ctrl=UART_HW_FLOWCTRL_DISABLE,
       .source_clk=UART_SCLK_XTAL};
    ESP_ERROR_CHECK(uart_param_config(BR_UART,&uart));
    ESP_ERROR_CHECK(uart_set_pin(BR_UART,BR_TX,BR_RX,UART_PIN_NO_CHANGE,UART_PIN_NO_CHANGE));
    ESP_ERROR_CHECK(uart_driver_install(BR_UART,8192,4096,0,NULL,0));
    ESP_ERROR_CHECK(uart_set_rx_timeout(BR_UART,2));
    ESP_ERROR_CHECK(gpio_pullup_en(BR_RX));
    ESP_ERROR_CHECK(gpio_sleep_sel_dis(BR_RX));
    e=uart_set_wakeup_threshold(BR_UART,3);
    if(e==ESP_OK)e=esp_sleep_enable_uart_wakeup(BR_UART);
    if(e==ESP_OK)(void)esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_UART);
    else{st.caps&=(uint8_t)~PRB_CAP_LIGHT_SLEEP;st.error=(uint32_t)e;}
    ESP_LOGI(TAG,"PRB1 ready: UART0 TX43 RX44 RGB21 order=%s, sleep=%s",PRB_LED_GRB_ORDER?"GRB":"RGB",(st.caps&PRB_CAP_LIGHT_SLEEP)?"supported":"disabled");
    lease=now_ms();
    for(;;){
        /* Wait for the first byte, not an entire fixed-length block.
           Drain available bytes immediately. One tick is also the idle
           socket-service bound, even when FreeRTOS runs at 100 Hz. */
        /* Idle/standby without a listener does not need a tick-rate
         * polling loop. UART driver wakes immediately on received data.
         * Keep the original one-tick deadline with any radio or sleep arm. */
        bool urgent=wifi_initialized||ble_initialized||sleep_armed||
            baud_switch_pending||baud_unconfirmed||rgb_test_active;
        uint8_t in[256];int n=uart_read_bytes(BR_UART,in,1,urgent?1:2);
        if(n==1){
            size_t available=0;
            if(uart_get_buffered_data_len(BR_UART,&available)==ESP_OK&&available){
                if(available>sizeof in-1)available=sizeof in-1;
                int more=uart_read_bytes(BR_UART,in+1,available,0);
                if(more>0)n+=more;
            }
        }
        if(n>0){prb_sleep_note_rx(&sleep_policy,now_ms());prb_cpu_note(&cpu_tail,now_ms());modem_pm_request(true);}
        for(int i=0;i<n;i++){
            prb_stream_frame_t stream;
            if(!prb_stream_feed(&parser,in[i],now_ms(),&stream)||(stream.op&0x80u))continue;
            if(baud_switch_pending)continue;
            if(baud_unconfirmed){if(stream.bulk||stream.op!=PRB_HELLO||stream.len)continue;baud_unconfirmed=false;}
            if(stream.bulk){
                if(stream.op!=PRB_TCP_IO)continue;
                prx_frames_rx++;lease=now_ms();
                prb_sleep_note_frame(&sleep_policy,false);cancel_sleep();
                wifi_update();ble_update();
                uint8_t result=PRB_BAD_VALUE;uint16_t extra=PRB_BULK_HEAD;
                memset(bulk_body+PRB_STATUS_SIZE,0,PRB_BULK_HEAD);
                if(st.power==PRB_ACTIVE&&st.wifi==PRB_CONNECTED&&tcp.listener>=0)
                    extra=pr_tcp_bulk(&tcp,stream.data,stream.len,bulk_body+PRB_STATUS_SIZE,&result,now_ms());
                st.result=result;if(result&&result!=PRB_BUSY)prx_errors++;
                /* INFO encoder writes 20 bytes; preserve bulk metadata. */
                uint8_t status[PRB_INFO_SIZE];prb_info_encode(status,&st);
                memcpy(bulk_body,status,PRB_STATUS_SIZE);
                size_t bytes=prb_bulk_encode(bulk_wire,stream.seq,PRB_TCP_IO|0x80u,bulk_body,(uint16_t)(PRB_STATUS_SIZE+extra));
                if(bytes){uart_write_bytes(BR_UART,bulk_wire,bytes);prx_frames_tx++;}
                continue;
            }
            prb_frame_t f={.seq=stream.seq,.op=stream.op,.len=(uint8_t)stream.len};
            if(f.len)memcpy(f.data,stream.data,f.len);
            prx_frames_rx++;lease=now_ms();
            prb_sleep_note_frame(&sleep_policy,f.op==PRB_HELLO&&f.len==0);
            cancel_sleep();
            wifi_update();ble_update();
            if(f.op!=PRB_STATUS&&f.op!=PRB_INFO&&f.op!=PRB_DETAIL&&f.op!=PRB_TCP_IO&&f.op!=PRB_HELLO)st.error=0;
            uint8_t extra[PRX_REPLY_MAX]={0},extra_n=0;
            uint8_t result=f.op==PRB_EXT?extension(&f,extra,&extra_n):command(&f);
            if(result)prx_errors++;
            st.result=result;
            if(result==PRB_OK&&st.wifi==PRB_CONNECTING&&
               (f.op==PRB_STATUS||f.op==PRB_INFO||f.op==PRB_DETAIL||f.op==PRB_WIFI_CONNECT))
                st.error=pr_wifi_join_state(&wifi_join);
            uint8_t body[PRB_MAX_PAYLOAD]={0},frame[PRB_MAX_FRAME];
            uint8_t reply_len=f.op==PRB_INFO?PRB_INFO_SIZE:PRB_STATUS_SIZE;
            prb_info_encode(body,&st);
            if(f.op==PRB_WIFI_AP&&result==PRB_OK){
                const wifi_ap_record_t *ap=&aps[f.data[0]];
                uint8_t *d=body+PRB_STATUS_SIZE;
                d[0]=(uint8_t)ap->rssi;d[1]=(uint8_t)ap->authmode;d[2]=ap->primary;
                memcpy(d+3,ap->bssid,6);d[9]=(uint8_t)strnlen((const char *)ap->ssid,32);
                memcpy(d+10,ap->ssid,d[9]);reply_len=PRB_STATUS_SIZE+42;
            }
            if(f.op==PRB_EXT){body[PRB_STATUS_SIZE]=f.len?f.data[0]:0;memcpy(body+PRB_STATUS_SIZE+1,extra,extra_n);reply_len=PRB_STATUS_SIZE+1+extra_n;}
            else if(f.op==PRB_DETAIL){
                bridge_detail(body,now_ms());reply_len=PRB_DETAIL_SIZE;
            }else if(f.op==PRB_TCP_IO&&result==PRB_OK){
                reply_len=PRB_STATUS_SIZE+prb_tcp_receive(&tcp,body+PRB_STATUS_SIZE,now_ms());
            }else if(f.op==PRB_BLE_PEER&&result==PRB_OK){
                portENTER_CRITICAL(&peer_mux);prb_peer_encode(body+14,&peer_cache[f.data[0]]);portEXIT_CRITICAL(&peer_mux);reply_len=56;
            }
            size_t len=prb_encode(frame,f.seq,(uint8_t)(f.op|0x80u),body,reply_len);
            uart_write_bytes(BR_UART,frame,len);prx_frames_tx++;
            if(baud_switch_pending){
                if(uart_wait_tx_done(BR_UART,pdMS_TO_TICKS(100))==ESP_OK)baud_switch_at=now_ms()+60u;
                else baud_switch_pending=false;
            }
            if(f.op!=PRB_STATUS&&f.op!=PRB_INFO&&f.op!=PRB_DETAIL&&f.op!=PRB_BLE_PEER&&f.op!=PRB_TCP_IO&&f.op!=PRB_EXT)ESP_LOGI(TAG,"op=%u seq=%u result=%u error=0x%08lx power=%u wifi=%u ble=%u rgb=%u",f.op,f.seq,result,(unsigned long)st.error,st.power,st.wifi,st.ble,st.rgb);
            if(f.op==PRB_WIFI_CONNECT||f.op==PRB_EXT){memset(&f,0,sizeof f);memset(parser.raw,0,sizeof parser.raw);}
        }
        pr_mqtt_tick(now_ms());
        if(atomic_load(&mqtt_cleanup_unsafe)&&wifi_initialized&&radio_due(now_ms(),mqtt_safety_retry_at)){
            mqtt_safety_retry_at=now_ms()+1000u;(void)wifi_off();
        }
        wifi_update();ble_update();hid_tx_tick(now_ms());modem_listener_tick(now_ms());prb_tcp_tick(&tcp,now_ms());prx_net_tick(now_ms());prx_baud_tick(now_ms());led_update();modem_event_tick(now_ms());
        modem_pm_request(!sleep_armed&&modem_pm_work(now_ms()));
        if(!sleep_armed&&prb_suspend_due(&suspend_retry,now_ms())){
            /* A sleep rejection or failed shutdown is not a new 30/120s
             * lease. Retry without reopening radios or touching credentials. */
            uint8_t r=(st.caps&PRB_CAP_LIGHT_SLEEP)?prepare_sleep():standby();
            st.result=r;lease=now_ms();
            if(!(st.caps&PRB_CAP_LIGHT_SLEEP)){
                if(r==PRB_OK)prb_suspend_clear(&suspend_retry);
                else prb_suspend_fail(&suspend_retry,lease);
            }
        }
        if(!sleep_armed&&!suspend_retry.pending&&prb_sleep_grace_expired(&sleep_policy,now_ms())){
            /* A noise-only wake is not a 30-second active radio session. */
            st.result=prepare_sleep();lease=now_ms();
        }
        if(!sleep_armed&&!suspend_retry.pending&&(uint32_t)(now_ms()-lease)>=(modem_attached&&bridge_baud==PRB_BAUD?PRX_MODEM_HOST_LOST_MS:PRB_LEASE_MS)){
            if(bridge_baud!=PRB_BAUD){(void)uart_set_baudrate(BR_UART,PRB_BAUD);bridge_baud=PRB_BAUD;}baud_switch_pending=baud_unconfirmed=false;
            st.result=(st.caps&PRB_CAP_LIGHT_SLEEP)?prepare_sleep():standby();
            ESP_LOGI(TAG,"Bridge lease expired, power result=%u",st.result);
            lease=now_ms();
            if(st.result!=PRB_OK&&!(st.caps&PRB_CAP_LIGHT_SLEEP))
                prb_suspend_fail(&suspend_retry,lease);
        }
        sleep_update();
    }
}
