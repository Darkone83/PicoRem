#ifndef PR_MQTT_TRANSACTION_RUNTIME_H
#define PR_MQTT_TRANSACTION_RUNTIME_H
/* Included after UART state, native socket layer and now_ms() in main.c.
 * ESP-MQTT owns the protocol task. Potentially blocking SDK calls run on
 * an on-demand worker, never the UART/radio scheduling loop. */
#include "mqtt_transaction_policy.h"
#include "mqtt_client.h"
#include "nvs.h"
#include <time.h>

#define PRMQ_NETWORK_TIMEOUT_MS 2000u
#define PRMQ_RETRANSMIT_MS 60000u /* longer than the entire transaction */
static prmq_stage_t mqtt_stage;
static bool mqtt_worker_tls; /* UART task only */
static struct {
    prmq_broker_t broker;
    prmq_publish_t message;
    uint32_t deadline;
    uint16_t ca_len;
    uint8_t ca[PRX_CA_MAX+1];
} mqtt_work;
static atomic_bool mqtt_worker_active,mqtt_connected,mqtt_cleanup_fault,mqtt_cleanup_unsafe;
static atomic_uint mqtt_cancel_reason,mqtt_event_error,mqtt_worker_result;
static atomic_int mqtt_ack_id;

static void pr_mqtt_key(uint8_t slot,char key[3]){
    key[0]='b';key[1]=(char)('0'+slot);key[2]=0;
}
static esp_err_t pr_mqtt_read_broker(uint8_t slot,prmq_broker_t *b){
    if(slot>=PRMQ_SLOTS)return ESP_ERR_INVALID_ARG;
    nvs_handle_t h;char key[3];pr_mqtt_key(slot,key);
    esp_err_t e=nvs_open("pr_mqtt",NVS_READONLY,&h);
    if(e!=ESP_OK)return e;
    uint8_t raw[PRMQ_BROKER_MAX];size_t n=sizeof raw;
    e=nvs_get_blob(h,key,raw,&n);nvs_close(h);
    if(e==ESP_OK&&(!prmq_broker_decode(raw,n,b)||b->slot!=slot))e=ESP_ERR_INVALID_ARG;
    prmq_wipe(raw,sizeof raw);return e;
}
static esp_err_t pr_mqtt_store_broker(uint8_t slot,const uint8_t *raw,size_t n){
    nvs_handle_t h;char key[3];pr_mqtt_key(slot,key);
    esp_err_t e=nvs_open("pr_mqtt",NVS_READWRITE,&h);
    if(e!=ESP_OK)return e;
    e=nvs_set_blob(h,key,raw,n);if(e==ESP_OK)e=nvs_commit(h);
    nvs_close(h);return e;
}
static esp_err_t pr_mqtt_clear_broker(uint8_t slot){
    nvs_handle_t h;char key[3];pr_mqtt_key(slot,key);
    esp_err_t e=nvs_open("pr_mqtt",NVS_READWRITE,&h);
    if(e!=ESP_OK)return e;
    e=nvs_erase_key(h,key);
    if(e==ESP_ERR_NVS_NOT_FOUND)e=ESP_OK;
    else if(e==ESP_OK)e=nvs_commit(h);
    nvs_close(h);return e;
}
static bool pr_mqtt_active(void){return atomic_load(&mqtt_worker_active);}
static bool pr_mqtt_tls_active(void){
    /* Only the UART task reads the immutable TLS selection. In particular,
     * don't read mqtt_work while the worker is wiping it at completion. */
    return pr_mqtt_active()&&mqtt_worker_tls;
}
static void pr_mqtt_signal(uint8_t reason){
    if(pr_mqtt_active()){
        unsigned expected=PRMQ_ERR_NONE;
        (void)atomic_compare_exchange_strong(&mqtt_cancel_reason,&expected,reason);
    }
}
static void pr_mqtt_reap(void){
    if(mqtt_stage.current.state==PRMQ_RUNNING&&!pr_mqtt_active()){
        unsigned r=atomic_load(&mqtt_worker_result);
        prmq_finish(&mqtt_stage,r?(uint8_t)r:PRMQ_FAILED,r?(uint8_t)(r>>8):PRMQ_ERR_RESOURCE);
        mqtt_worker_tls=false;
    }
}
static void pr_mqtt_tick(uint32_t now){
    pr_mqtt_reap();prmq_expire(&mqtt_stage,now);
    if(pr_mqtt_active()){
        /* A real bounded transaction may use the radio; mere staging or
         * status polling must not renew the Wi-Fi idle lease. */
        wifi_used=now;
        if(st.wifi!=PRB_CONNECTED)pr_mqtt_signal(PRMQ_ERR_WIFI);
        if(prmq_due(now,mqtt_stage.deadline))pr_mqtt_signal(PRMQ_ERR_TIMEOUT);
    }
}
static void pr_mqtt_link_lost(void){pr_mqtt_signal(PRMQ_ERR_WIFI);}
static void pr_mqtt_power_down(bool all){
    pr_mqtt_reap();pr_mqtt_signal(PRMQ_ERR_SHUTDOWN);
    if(mqtt_stage.current.state==PRMQ_STAGING&&(all||mqtt_stage.current.kind==PRMQ_PUBLISH))
        prmq_finish(&mqtt_stage,PRMQ_CANCELED,PRMQ_ERR_SHUTDOWN);
}
static void pr_mqtt_on_event(void *arg,esp_event_base_t base,int32_t id,void *data){
    (void)arg;(void)base;
    esp_mqtt_event_handle_t e=data;
    if(id==MQTT_EVENT_CONNECTED)atomic_store(&mqtt_connected,true);
    else if(id==MQTT_EVENT_DISCONNECTED){
        atomic_store(&mqtt_connected,false);
        unsigned expected=PRMQ_ERR_NONE;
        (void)atomic_compare_exchange_strong(&mqtt_event_error,&expected,PRMQ_ERR_CONNECT);
    }else if(id==MQTT_EVENT_ERROR){
        unsigned reason=PRMQ_ERR_CONNECT;
        if(e&&e->error_handle){
            if(e->error_handle->error_type==MQTT_ERROR_TYPE_CONNECTION_REFUSED){
                int code=e->error_handle->connect_return_code;
                if(code==4||code==5)reason=PRMQ_ERR_AUTH;
            }else if(e->error_handle->error_type==MQTT_ERROR_TYPE_TCP_TRANSPORT&&
                     e->error_handle->esp_tls_cert_verify_flags)reason=PRMQ_ERR_TRUST;
        }
        atomic_store(&mqtt_event_error,reason);
    }else if(id==MQTT_EVENT_PUBLISHED&&e)atomic_store(&mqtt_ack_id,e->msg_id);
}
static unsigned pr_mqtt_worker_reason(void){
    unsigned r=atomic_load(&mqtt_cancel_reason);
    if(r)return r;
    if(prmq_due(now_ms(),mqtt_work.deadline))return PRMQ_ERR_TIMEOUT;
    return atomic_load(&mqtt_event_error);
}
/* Only this worker ever calls start/publish/stop/destroy. No SDK MQTT call
 * in an event callback, no automatic reconnect, and no outbox replay.
 * A QoS1 PUBACK proves broker receipt, NOT appliance state or execution. */
static void pr_mqtt_worker(void *arg){
    (void)arg;
    uint8_t state=PRMQ_FAILED,reason=PRMQ_ERR_RESOURCE;
    bool attempted=false,started=false;
    esp_mqtt_client_handle_t client=NULL;
    esp_mqtt_client_config_t cfg={
        .broker.address.hostname=mqtt_work.broker.host,
        .broker.address.port=mqtt_work.broker.port,
        .broker.address.transport=(mqtt_work.broker.flags&PRMQ_TLS)?MQTT_TRANSPORT_OVER_SSL:MQTT_TRANSPORT_OVER_TCP,
        .credentials.username=mqtt_work.broker.user[0]?mqtt_work.broker.user:NULL,
        .credentials.authentication.password=mqtt_work.broker.pass[0]?mqtt_work.broker.pass:NULL,
        .session.protocol_ver=MQTT_PROTOCOL_V_3_1_1,
        .session.disable_clean_session=false,
        .session.keepalive=15,
        .session.message_retransmit_timeout=PRMQ_RETRANSMIT_MS,
        .network.timeout_ms=PRMQ_NETWORK_TIMEOUT_MS,
        .network.disable_auto_reconnect=true,
        .buffer.size=1024,.buffer.out_size=1024,
        .outbox.limit=2048
    };
    if(mqtt_work.broker.flags&PRMQ_TLS){
        /* Never skip hostname or certificate checks; never accept an unset
         * clock or silently fall back to plaintext on TLS failure. */
#if !defined(MBEDTLS_HAVE_TIME_DATE)
        reason=PRMQ_ERR_CLOCK;goto done;
#endif
        if(time(NULL)<1577836800LL){reason=PRMQ_ERR_CLOCK;goto done;}
        if(mqtt_work.broker.flags&PRMQ_CUSTOM_CA){
            if(!mqtt_work.ca_len){reason=PRMQ_ERR_TRUST;goto done;}
            cfg.broker.verification.certificate=(const char *)mqtt_work.ca;
            cfg.broker.verification.certificate_len=mqtt_work.ca_len;
        }else{
#if defined(CONFIG_MBEDTLS_CERTIFICATE_BUNDLE) && CONFIG_MBEDTLS_CERTIFICATE_BUNDLE
            cfg.broker.verification.crt_bundle_attach=esp_crt_bundle_attach;
#else
            reason=PRMQ_ERR_TRUST;goto done;
#endif
        }
        cfg.broker.verification.skip_cert_common_name_check=false;
    }
    {
        unsigned r=pr_mqtt_worker_reason();
        if(r){reason=(uint8_t)r;goto done;}
    }
    client=esp_mqtt_client_init(&cfg);
    if(!client)goto done;
    if(esp_mqtt_client_register_event(client,ESP_EVENT_ANY_ID,pr_mqtt_on_event,NULL)!=ESP_OK)goto done;
    if(esp_mqtt_client_start(client)!=ESP_OK){reason=PRMQ_ERR_CONNECT;goto done;}
    started=true;
    for(;;){
        unsigned r=pr_mqtt_worker_reason();
        if(r){reason=(uint8_t)r;goto done;}
        if(atomic_load(&mqtt_connected))break;
        vTaskDelay(1);
    }
    /* Require sufficient time for one bounded write. Never start stale
     * input after a lengthy DNS or authentication wait. */
    {
        unsigned r=pr_mqtt_worker_reason();
        if(r){reason=(uint8_t)r;goto done;}
        if((int32_t)(mqtt_work.deadline-now_ms())<(int32_t)PRMQ_NETWORK_TIMEOUT_MS){
            reason=PRMQ_ERR_TIMEOUT;goto done;
        }
        if(!atomic_load(&mqtt_connected)){reason=PRMQ_ERR_CONNECT;goto done;}
    }
    attempted=true; /* from here, any failure may be an ambiguous write */
    {
        int id=esp_mqtt_client_publish(client,mqtt_work.message.topic,
            (const char *)mqtt_work.message.payload,mqtt_work.message.length,
            mqtt_work.message.qos,!!(mqtt_work.message.flags&PRMQ_RETAIN));
        if(id<0){reason=PRMQ_ERR_PUBLISH;goto done;}
        if(mqtt_work.message.qos==0){state=PRMQ_SENT;reason=PRMQ_ERR_NONE;goto done;}
        /* ACK may already have arrived before publish() returns. There is
         * exactly one PUBLISH and one SDK client, so match its message ID. */
        if(!id){reason=PRMQ_ERR_PUBLISH;goto done;}
        for(;;){
            if(atomic_load(&mqtt_ack_id)==id){state=PRMQ_ACK;reason=PRMQ_ERR_NONE;break;}
            unsigned r=pr_mqtt_worker_reason();
            if(r){reason=(uint8_t)r;break;}
            vTaskDelay(1);
        }
    }
done:
    if(state!=PRMQ_ACK&&state!=PRMQ_SENT)state=prmq_failure_state(attempted,reason);
    if(client){
        /* Destroy may stop an already stopped client. No callbacks are
         * allowed to outlive mqtt_work. A failed destruction latches MQTT
         * off until reboot; do not allocate or reuse another client. */
        bool stopped=!started||esp_mqtt_client_stop(client)==ESP_OK;
        if(esp_mqtt_client_destroy(client)!=ESP_OK){
            atomic_store(&mqtt_cleanup_unsafe,!stopped);
            atomic_store(&mqtt_cleanup_fault,true);
            reason=PRMQ_ERR_CLEANUP;
            if(state!=PRMQ_ACK&&state!=PRMQ_SENT)state=prmq_failure_state(attempted,reason);
        }
    }
    if(!atomic_load(&mqtt_cleanup_unsafe))prmq_wipe(&mqtt_work,sizeof mqtt_work);
    atomic_store(&mqtt_worker_result,(unsigned)state|((unsigned)reason<<8));
    atomic_store(&mqtt_worker_active,false);
    vTaskDelete(NULL);
}
static bool pr_mqtt_legacy_tls_busy(void){
    for(unsigned i=0;i<PRX_NET_SLOTS;++i)
        if(net_v1.s[i].id&&net_v1.s[i].kind==PRX_TLS)return true;
    return false;
}
static void pr_mqtt_reject(uint8_t why){prmq_finish(&mqtt_stage,PRMQ_REJECTED,why);}
/* COMMIT is the sole execution boundary. It either writes one broker
 * configuration or creates one worker for one immutable PUBLISH. */
static uint8_t pr_mqtt_commit(uint32_t now){
    if(!prmq_complete(&mqtt_stage))return PRB_BAD_LENGTH;
    if(mqtt_stage.current.kind==PRMQ_BROKER){
        prmq_broker_t b={0};
        if(!prmq_broker_decode(mqtt_stage.data,mqtt_stage.current.total,&b)){
            prmq_wipe(&b,sizeof b);pr_mqtt_reject(PRMQ_ERR_DATA);return PRB_OK;
        }
        esp_err_t e=pr_mqtt_store_broker(b.slot,mqtt_stage.data,mqtt_stage.current.total);
        prmq_wipe(&b,sizeof b);
        prmq_finish(&mqtt_stage,e==ESP_OK?PRMQ_CONFIGURED:PRMQ_FAILED,e==ESP_OK?PRMQ_ERR_NONE:PRMQ_ERR_STORAGE);
        return PRB_OK;
    }
    if(atomic_load(&mqtt_cleanup_fault)){pr_mqtt_reject(PRMQ_ERR_CLEANUP);return PRB_OK;}
    if(st.wifi!=PRB_CONNECTED)return PRB_BUSY; /* host first establishes saved Wi-Fi */
    if(pr_mqtt_active())return PRB_BUSY;
    if(!prmq_publish_decode(mqtt_stage.data,mqtt_stage.current.total,&mqtt_work.message)){
        prmq_wipe(&mqtt_work,sizeof mqtt_work);pr_mqtt_reject(PRMQ_ERR_DATA);return PRB_OK;
    }
    esp_err_t e=pr_mqtt_read_broker(mqtt_work.message.slot,&mqtt_work.broker);
    if(e!=ESP_OK){
        prmq_wipe(&mqtt_work,sizeof mqtt_work);
        pr_mqtt_reject(e==ESP_ERR_NVS_NOT_FOUND?PRMQ_ERR_BROKER:PRMQ_ERR_STORAGE);return PRB_OK;
    }
    if(mqtt_work.broker.flags&PRMQ_TLS){
        if(pr_mqtt_legacy_tls_busy()){prmq_wipe(&mqtt_work,sizeof mqtt_work);return PRB_BUSY;}
        if(mqtt_work.broker.flags&PRMQ_CUSTOM_CA){
            if(!ca_len){prmq_wipe(&mqtt_work,sizeof mqtt_work);pr_mqtt_reject(PRMQ_ERR_TRUST);return PRB_OK;}
            mqtt_work.ca_len=ca_len;memcpy(mqtt_work.ca,ca_active,ca_len);
        }
    }
    mqtt_worker_tls=!!(mqtt_work.broker.flags&PRMQ_TLS);
    mqtt_stage.current.state=PRMQ_RUNNING;
    mqtt_stage.deadline=mqtt_work.deadline=now+PRMQ_TX_MS;
    prmq_wipe(mqtt_stage.data,sizeof mqtt_stage.data);
    atomic_store(&mqtt_connected,false);atomic_store(&mqtt_ack_id,-1);
    atomic_store(&mqtt_event_error,PRMQ_ERR_NONE);atomic_store(&mqtt_cancel_reason,PRMQ_ERR_NONE);
    atomic_store(&mqtt_worker_result,0);atomic_store(&mqtt_worker_active,true);
    if(xTaskCreate(pr_mqtt_worker,"pr_mqtt",6144,NULL,3,NULL)!=pdPASS){
        atomic_store(&mqtt_worker_active,false);mqtt_worker_tls=false;prmq_wipe(&mqtt_work,sizeof mqtt_work);
        prmq_finish(&mqtt_stage,PRMQ_FAILED,PRMQ_ERR_RESOURCE);
    }else wifi_used=now;
    return PRB_OK;
}
static uint8_t pr_mqtt_command(uint8_t op,const uint8_t *p,uint8_t n,uint8_t *out,uint8_t *out_n,uint32_t now){
    *out_n=0;pr_mqtt_reap();prmq_expire(&mqtt_stage,now);
    if(op==PRX_MQTT_BROKER_INFO||op==PRX_MQTT_BROKER_CLEAR){
        if(n!=1)return PRB_BAD_LENGTH;
        if(p[0]>=PRMQ_SLOTS)return PRB_BAD_VALUE;
        if(op==PRX_MQTT_BROKER_CLEAR){
            if(mqtt_stage.current.token)return PRB_BUSY;
            return pr_mqtt_clear_broker(p[0])==ESP_OK?PRB_OK:PRB_HW_ERROR;
        }
        prmq_broker_t b={0};
        esp_err_t e=pr_mqtt_read_broker(p[0],&b);
        memset(out,0,7);out[0]=p[0];
        if(e==ESP_ERR_NVS_NOT_FOUND){*out_n=7;return PRB_OK;}
        if(e!=ESP_OK){prmq_wipe(&b,sizeof b);return PRB_HW_ERROR;}
        size_t len=strlen(b.host);out[1]=1;out[2]=b.flags;
        out[3]=b.user[0]!=0;prb_put16(out+4,b.port);out[6]=(uint8_t)len;
        memcpy(out+7,b.host,len);*out_n=(uint8_t)(7u+len);
        prmq_wipe(&b,sizeof b);return PRB_OK;
    }
    if(n<4)return PRB_BAD_LENGTH;
    uint32_t token=prb_u32(p);uint8_t result=PRB_OK;
    if(op==PRX_MQTT_BEGIN){
        if(n!=7)return PRB_BAD_LENGTH;
        result=prmq_begin(&mqtt_stage,token,p[4],prb_u16(p+5),now);
    }else if(op==PRX_MQTT_PART){
        if(n<7)return PRB_BAD_LENGTH;
        result=prmq_part(&mqtt_stage,token,prb_u16(p+4),p+6,(uint16_t)(n-6u),now);
    }else{
        if(n!=4)return PRB_BAD_LENGTH;
        const prmq_result_t *r=prmq_lookup(&mqtt_stage,token);
        if(!r)return PRB_BAD_VALUE;
        if(op==PRX_MQTT_COMMIT){
            if(r->state==PRMQ_STAGING)result=pr_mqtt_commit(now);
        }else if(op==PRX_MQTT_CANCEL){
            if(r->state==PRMQ_STAGING)prmq_finish(&mqtt_stage,PRMQ_CANCELED,PRMQ_ERR_CANCEL);
            else if(r->state==PRMQ_RUNNING)pr_mqtt_signal(PRMQ_ERR_CANCEL);
        }else if(op!=PRX_MQTT_STATUS)return PRB_UNSUPPORTED;
    }
    if(result!=PRB_OK)return result;
    const prmq_result_t *r=prmq_lookup(&mqtt_stage,token);
    if(!r)return PRB_BAD_VALUE;
    prmq_reply(r,out);*out_n=PRMQ_REPLY;return PRB_OK;
}
#endif
