#ifndef PR_WIFI_RUNTIME_H
#define PR_WIFI_RUNTIME_H
/* Private implementation included after the modem globals and radio helpers.
 * The host integration test supplies equivalent SDK/transport shims. */
static void wifi_events_reset(bool enable){
    portENTER_CRITICAL(&wifi_mux);pr_wifi_events_reset(&wifi_events,enable);portEXIT_CRITICAL(&wifi_mux);
}
static pr_wifi_events_t wifi_events_take(void){
    portENTER_CRITICAL(&wifi_mux);pr_wifi_events_t e=pr_wifi_events_take(&wifi_events);portEXIT_CRITICAL(&wifi_mux);return e;
}
static void wifi_event(void *arg,esp_event_base_t base,int32_t id,void *data){
    (void)arg;
    if(base==WIFI_EVENT&&id==WIFI_EVENT_SCAN_DONE){
        wifi_event_sta_scan_done_t *ev=data;
        atomic_store(&wifi_event_error,(int)ev->status);
        atomic_store(&wifi_done,true);
        return;
    }
    unsigned event;int reason=0;
    if(base==WIFI_EVENT&&id==WIFI_EVENT_STA_CONNECTED)event=PR_WIFI_EVENT_ASSOC;
    else if(base==WIFI_EVENT&&id==WIFI_EVENT_STA_DISCONNECTED){
        wifi_event_sta_disconnected_t *ev=data;event=PR_WIFI_EVENT_DISCONNECT;reason=ev->reason;
    }else if(base==IP_EVENT&&id==IP_EVENT_STA_GOT_IP){
        ip_event_got_ip_t *ev=data;if(!ev||ev->esp_netif!=station)return;
        event=PR_WIFI_EVENT_IP;
    }else if(base==IP_EVENT&&id==IP_EVENT_STA_LOST_IP)event=PR_WIFI_EVENT_IP_LOST;
    else return;
    portENTER_CRITICAL(&wifi_mux);pr_wifi_events_post(&wifi_events,event,reason);portEXIT_CRITICAL(&wifi_mux);
}
/* Prefer full RX availability during association, DHCP and a short stable
 * interval. Restore the previous low-power policy once an IP is established.
 * Coexistence may reject a PS setting; it must not abort a valid Wi-Fi join. */
static bool wifi_awake_set(bool awake){
    esp_err_t e=esp_wifi_set_ps(awake?WIFI_PS_NONE:WIFI_PS_MIN_MODEM);
    if(e!=ESP_OK)ESP_LOGW(TAG,"Wi-Fi power save %s: %s",awake?"off":"restore",esp_err_to_name(e));
    else wifi_awake=awake;
    return e==ESP_OK;
}
static esp_err_t wifi_start(void){
    esp_err_t e;
    if(!wifi_initialized){
        wifi_init_config_t cfg=WIFI_INIT_CONFIG_DEFAULT();
        e=esp_wifi_init(&cfg);if(e!=ESP_OK)return e;
        wifi_initialized=true;
    }
    if(wifi_started)return ESP_OK;
    if((e=esp_wifi_set_storage(WIFI_STORAGE_RAM))!=ESP_OK)return e;
    if((e=esp_wifi_set_mode(WIFI_MODE_STA))!=ESP_OK)return e;
    if((e=esp_wifi_start())!=ESP_OK)return e;
    wifi_started=true;
    /* Best effort: an optional power policy failure is not a join failure. */
    wifi_awake_set(false);return ESP_OK;
}
static esp_err_t wifi_off(void){
    pr_mqtt_link_lost(); /* cancel MQTT on the old interface; never replay */
    modem_port=0;modem_listen_attempts=0;modem_listen_at=0;
    wifi_events_reset(false);wifi_ip_seen=false;wifi_awake=false;wifi_live_ip=0;wifi_transfer_seen=false;wifi_stabilizing=false;wifi_ps_attempt_at=0;wifi_ps_retry_ms=1000u;
    prb_tcp_stop(&tcp);prx_net_reset();
    if(wifi_started){
        if(st.wifi==PRB_SCANNING)(void)esp_wifi_scan_stop();
        (void)esp_wifi_clear_ap_list();
        esp_err_t e=esp_wifi_stop();if(e!=ESP_OK){st.wifi=PRB_ERROR;return e;}
        wifi_started=false;
    }
    if(wifi_initialized){
        esp_err_t e=esp_wifi_deinit();if(e!=ESP_OK){st.wifi=PRB_ERROR;return e;}
        wifi_initialized=false;
    }
    atomic_store(&wifi_done,false);memset(&wifi_join,0,sizeof wifi_join);
    st.wifi=PRB_OFF;return ESP_OK;
}
static uint8_t wifi_failed(int err){
    ESP_LOGE(TAG,"WiFi failed: 0x%x (%s)",(unsigned)err,esp_err_to_name(err));
    esp_err_t e=wifi_off();
    st.wifi=PRB_ERROR;radio_led_event(&led,0,PRB_LED_RED,3);
    return fail(e?e:err);
}
static uint8_t wifi_scan(void){
    if(wifi_initialized)return PRB_BUSY;
    wifi_events_reset(false);
    esp_err_t e=wifi_start();if(e!=ESP_OK)return wifi_failed(e);
    st.aps=0;atomic_store(&wifi_done,false);
    wifi_scan_config_t scan={.scan_type=WIFI_SCAN_TYPE_ACTIVE,.show_hidden=false};
    e=esp_wifi_scan_start(&scan,false);
    if(e!=ESP_OK)return wifi_failed(e);
    st.wifi=PRB_SCANNING;wifi_deadline=now_ms()+15000u;return PRB_OK;
}
/* Retry only bounded RF/link failures. Explicit authentication/security
 * rejection is terminal; ambiguous WPA handshake loss gets one extra try. */
static bool wifi_retryable(int reason){
    if(reason==WIFI_REASON_HANDSHAKE_TIMEOUT||reason==WIFI_REASON_4WAY_HANDSHAKE_TIMEOUT)
        return pr_wifi_join_handshake(&wifi_join);
    return reason==WIFI_REASON_NO_AP_FOUND||reason==WIFI_REASON_NO_AP_FOUND_IN_RSSI_THRESHOLD||
           reason==WIFI_REASON_BEACON_TIMEOUT||reason==WIFI_REASON_ASSOC_FAIL||
           reason==WIFI_REASON_AUTH_EXPIRE||reason==WIFI_REASON_ASSOC_EXPIRE||
           reason==WIFI_REASON_AUTH_LEAVE||reason==WIFI_REASON_ASSOC_LEAVE||
           reason==ESP_ERR_TIMEOUT||reason==ESP_ERR_WIFI_STATE||
           (uint32_t)reason==PR_WIFI_ASSOC_TIMEOUT||(uint32_t)reason==PR_WIFI_DHCP_TIMEOUT;
}
/* Cancel the old SDK attempt before scheduling a fresh all-channel association.
 * Disable the event mailbox during the backoff to discard the intentional
 * disconnect, stale DHCP and duplicate loss notifications. */
static bool wifi_schedule_retry(uint32_t now,int reason){
    if(wifi_join.retry)return true;
    if(!pr_wifi_join_retry(&wifi_join,now,wifi_retryable(reason),(uint32_t)reason)){
        (void)wifi_failed(reason);return false;
    }
    wifi_events_reset(false);wifi_ip_seen=false;
    esp_err_t e=esp_wifi_disconnect();
    if(e!=ESP_OK&&e!=ESP_ERR_WIFI_NOT_CONNECT&&e!=ESP_ERR_WIFI_STATE){
        (void)wifi_failed(e);return false;
    }
    st.error=PR_WIFI_RETRY_WAIT;
    ESP_LOGW(TAG,"Wi-Fi retry after reason 0x%x (%u/%u attempts used)",(unsigned)reason,(unsigned)wifi_join.attempts,PR_WIFI_MAX_ATTEMPTS);
    return true;
}
static uint8_t wifi_connect(const uint8_t *p,uint8_t len){
    if(len<2||!p[0]||p[0]>32||p[1]>63||len!=2u+p[0]+p[1])return PRB_BAD_LENGTH;
    if((p[1]&&p[1]<8)||memchr(p+2,0,len-2))return PRB_BAD_VALUE;
    if(wifi_initialized)return PRB_BUSY;
    esp_err_t e=wifi_start();if(e!=ESP_OK)return wifi_failed(e);
    wifi_config_t config={0};
    memcpy(config.sta.ssid,p+2,p[0]);memcpy(config.sta.password,p+2+p[0],p[1]);
    /* Saved credentials never pin a channel or BSSID. Let the IDF select
       the strongest compatible AP across all legal channels. */
    config.sta.scan_method=WIFI_ALL_CHANNEL_SCAN;
    config.sta.sort_method=WIFI_CONNECT_AP_BY_SIGNAL;
    config.sta.bssid_set=false;config.sta.channel=0;
    config.sta.threshold.rssi=-127;
    config.sta.threshold.authmode=p[1]?WIFI_AUTH_WPA2_PSK:WIFI_AUTH_OPEN;
    config.sta.pmf_cfg.capable=true;config.sta.failure_retry_cnt=0;
    e=esp_wifi_set_config(WIFI_IF_STA,&config);
    /* Credentials are RAM-only. */
    for(volatile unsigned char *q=(volatile unsigned char *)&config;q<(volatile unsigned char *)&config+sizeof config;q++)*q=0;
    if(e!=ESP_OK)return wifi_failed(e);
    wifi_awake_set(true);
    uint32_t now=now_ms();
    wifi_ip_seen=false;wifi_live_ip=0;wifi_sample_at=now;
    wifi_events_reset(true);
    st.wifi=PRB_CONNECTING;st.error=PR_WIFI_ASSOCIATING;pr_wifi_join_begin(&wifi_join,now);
    e=esp_wifi_connect();
    if(e!=ESP_OK&&!wifi_schedule_retry(now,e))return PRB_HW_ERROR;
    return PRB_OK;
}
/* Inspect live driver state, not a stale event or an old retained netif IP.
 * A new join still requires a GOT_IP event, retained until the query succeeds. */
static bool wifi_current_link(wifi_ap_record_t *ap,uint32_t *ip){
    *ip=0;
    if(esp_wifi_sta_get_ap_info(ap)!=ESP_OK)return false;
    esp_netif_ip_info_t info={0};
    if(esp_netif_is_netif_up(station)&&esp_netif_get_ip_info(station,&info)==ESP_OK)*ip=info.ip.addr;
    return true;
}
static void wifi_ready(uint32_t now,uint32_t ip,const wifi_ap_record_t *ap){
    st.wifi=PRB_CONNECTED;st.error=0;wifi_used=now;wifi_live_ip=ip;
    wifi_stable_at=now+PR_WIFI_STABLE_MS;
    wifi_ps_attempt_at=wifi_stable_at;wifi_transfer_seen=false;wifi_stabilizing=true;wifi_ps_retry_ms=1000u;
    modem_listen_attempts=0;modem_listen_at=now;
    radio_led_event(&led,0,PRB_LED_GREEN,2);
    ESP_LOGI(TAG,"Wi-Fi address ready: attempt=%u channel=%u RSSI=%d dBm",(unsigned)wifi_join.attempts,(unsigned)ap->primary,(int)ap->rssi);
}
static void wifi_link_recovery(uint32_t now){
    pr_mqtt_link_lost(); /* even a rapid DHCP address change invalidates the job */
    /* Existing sockets belong to the previous interface/address. Preserve
       only the requested LAN listener, never an uncertain TCP write. */
    prb_tcp_stop(&tcp);prx_net_reset();wifi_live_ip=0;
    wifi_awake_set(true);pr_wifi_join_recover(&wifi_join,now);
    wifi_ip_seen=false;wifi_sample_at=now;st.wifi=PRB_CONNECTING;
}
static void wifi_update(void){
    uint32_t now=now_ms();
    if(st.wifi==PRB_SCANNING){
        if(atomic_exchange(&wifi_done,false)){
            int e=atomic_load(&wifi_event_error);
            if(!e){
                uint16_t count=0;
                e=esp_wifi_scan_get_ap_num(&count);
                if(!e&&count){
                    if(count>AP_LIMIT)count=AP_LIMIT;
                    e=esp_wifi_scan_get_ap_records(&count,aps);
                }
                st.aps=e?0:count;
            }
            if(e){(void)wifi_failed(e);return;}
            e=wifi_off();if(e){(void)wifi_failed(e);return;}
            ESP_LOGI(TAG,"WiFi scan complete: %u cached APs, radio off",(unsigned)st.aps);
            st.wifi=PRB_DONE; /* Cached scan list remains accessible while radio off. */
        }else if(radio_due(now,wifi_deadline))(void)wifi_failed(ESP_ERR_TIMEOUT);
    }else if(st.wifi==PRB_CONNECTING||st.wifi==PRB_CONNECTED){
        pr_wifi_events_t events=wifi_events_take();
        bool sample=events.associated||events.got_ip||events.disconnected||events.lost_ip||
            (st.wifi==PRB_CONNECTING&&pr_wifi_due(now,wifi_sample_at));
        wifi_ap_record_t ap={0};uint32_t ip=0;bool linked=false;
        if(sample&&!wifi_join.retry){
            wifi_sample_at=now+PR_WIFI_SAMPLE_MS;
            linked=wifi_current_link(&ap,&ip);
        }
        if(st.wifi==PRB_CONNECTED){
            if(sample&&(events.disconnected||events.lost_ip||events.got_ip)){
                if(linked&&ip&&ip==wifi_live_ip&&!events.disconnected){
                    /* Delayed IP_LOST or duplicate renewal with the same live address. */
                }else if(linked&&ip&&(events.got_ip||ip!=wifi_live_ip)){
                    wifi_link_recovery(now);pr_wifi_join_associated(&wifi_join,now);
                    wifi_ready(now,ip,&ap);return;
                }else{
                    int reason=events.disconnected?events.reason:ESP_ERR_TIMEOUT;
                    wifi_link_recovery(now);
                    if(linked){
                        /* DHCP lease loss while the radio is still associated.
                           Wait for IDF's DHCP recovery before re-associating. */
                        wifi_join.attempts=1;pr_wifi_join_associated(&wifi_join,now);
                        wifi_ip_seen=events.got_ip;
                        ESP_LOGW(TAG,"Wi-Fi lease lost; waiting for DHCP");
                    }else if(!wifi_schedule_retry(now,reason))return;
                }
            }
            if(st.wifi==PRB_CONNECTED){
                /* Leave the proven association/DHCP policy untouched.
                 * Once stable, use full RX only for a real data burst and
                 * only while BLE is off. Rate-limit PS changes (driver or
                 * coexistence may refuse); never fail a valid connection. */
                if(modem_socket_work(now)){wifi_last_transfer=now;wifi_transfer_seen=true;}
                if(wifi_stabilizing&&pr_wifi_due(now,wifi_stable_at))wifi_stabilizing=false;
                if(!wifi_stabilizing&&pr_wifi_due(now,wifi_ps_attempt_at)){
                    bool awake=!ble_initialized&&wifi_transfer_seen&&
                        (uint32_t)(now-wifi_last_transfer)<1000u;
                    if(awake==wifi_awake||wifi_awake_set(awake))wifi_ps_retry_ms=1000u;
                    else if(wifi_ps_retry_ms<8000u)wifi_ps_retry_ms*=2u;
                    wifi_ps_attempt_at=now+wifi_ps_retry_ms;
                }
                if(tcp.listener>=0&&!tcp.persistent&&radio_due(now,tcp.deadline)){prb_tcp_stop(&tcp);wifi_used=now-PRB_RADIO_IDLE_MS;}
                if(tcp.listener<0&&!modem_port&&!net_v1.count&&atomic_load(&dns_state)!=1u&&radio_idle(now,wifi_used)){
                    esp_err_t e=wifi_off();if(e)(void)wifi_failed(e);
                }
                return;
            }
        }
        if(st.wifi==PRB_CONNECTING){
            if(!wifi_join.retry){
                if(events.disconnected&&!linked){
                    if(!wifi_schedule_retry(now,events.reason))return;
                }else{
                    if(linked&&!wifi_join.associated){
                        pr_wifi_join_associated(&wifi_join,now);
                        ESP_LOGI(TAG,"Wi-Fi associated: attempt=%u channel=%u RSSI=%d dBm; waiting for DHCP",
                            (unsigned)wifi_join.attempts,(unsigned)ap.primary,(int)ap.rssi);
                    }
                    if(events.got_ip)wifi_ip_seen=true;
                    if(events.lost_ip&&!ip)wifi_ip_seen=false;
                    if(linked&&ip&&wifi_ip_seen&&!pr_wifi_due(now,wifi_join.overall)){
                        wifi_ready(now,ip,&ap);return;
                    }
                }
            }
            uint32_t expiration=pr_wifi_join_timeout(&wifi_join,now);
            if(expiration){
                if(wifi_join.retry){(void)wifi_failed((int)expiration);return;}
                if(!wifi_schedule_retry(now,(int)expiration))return;
            }
            if(pr_wifi_join_attempt(&wifi_join,now)){
                wifi_events_reset(true);wifi_ip_seen=false;wifi_sample_at=now;
                esp_err_t e=esp_wifi_connect();
                if(e!=ESP_OK&&!wifi_schedule_retry(now,e))return;
            }
            st.error=pr_wifi_join_state(&wifi_join);
        }
    }else if(st.wifi==PRB_ERROR&&wifi_initialized){
        uint32_t error=st.error;
        (void)wifi_off();st.wifi=PRB_ERROR;st.error=error;
    }
}
/* Runs in the existing UART/transport task; HTTP remains opaque bytes. */
static void modem_listener_tick(uint32_t now){
    if(!modem_port||st.wifi!=PRB_CONNECTED||tcp.listener>=0||!pr_wifi_due(now,modem_listen_at))return;
    int e=prb_tcp_listen(&tcp,modem_port,PRX_MODEM_PERSIST,now);
    if(e){
        ESP_LOGW(TAG,"Listener restore attempt %u failed: %d",(unsigned)modem_listen_attempts+1u,e);
        if(++modem_listen_attempts>=3u){(void)wifi_failed(e);return;}
        modem_listen_at=now+250u*modem_listen_attempts;
    }else{modem_listen_attempts=0;st.error=0;}
}
#endif
