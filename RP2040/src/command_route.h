#ifndef PR_COMMAND_ROUTE_H
#define PR_COMMAND_ROUTE_H
#include "profile_logic.h"
#include "bridge_link.h"
#include "mqtt_route.h"

/* A single logical radio command owns the bridge until acknowledged or failed.
 * No retries of a UDP datagram or GATT write after an uncertain outcome.
 * The existing IR queue remains the ordered owner of key/touch dispatch. */
#define PR_ROUTE_TIMEOUT_MS 45000u
#define PR_ROUTE_LEASE_MS 5000u
typedef struct {
    bool active,waiting,wifi_tried,ble_tried,ble_off_tried,verified,modem_target;
    uint8_t type,seq,op,sub,len,data[128];
    uint32_t started,hid_due,hid_token;
    bool hid_started;
    uint8_t hid_stage,hid_checks;
    pr_mqtt_job_t mqtt;
} pr_route_t;
#include "wifi_session.h"
static inline void pr_route_cancel(pr_route_t *r){if(r->mqtt.active)pr_mqtt_job_reset(&r->mqtt);memset(r,0,offsetof(pr_route_t,mqtt));}
static inline bool pr_route_request(pr_route_t *r,prb_link_t *l,uint8_t op,const uint8_t *p,uint8_t n,uint32_t now){
    if(l->queued_op||l->closing||l->close_requested||!prb_request(l,op,p,n,now))return false;
    r->waiting=true;r->seq=l->seq;r->op=op;r->sub=(op==PRB_EXT&&n)?p[0]:0;return true;
}
static inline ir_status_t pr_route_finish(pr_route_t *r,ir_status_t status){pr_route_cancel(r);return status;}
#include "hid_route.h"
static inline ir_status_t pr_route_step(pr_route_t *r,prb_link_t *l,const pr_wifi_session_t *wifi,
        unsigned type,const uint8_t *p,size_t n,uint32_t now){
    if(type==PDP_ROUTE_MQTT){
        if(!r->active){
            if(!pdp_route_valid(type,p,n)||!pr_mqtt_start(&r->mqtt,PR_MQ_PUBLISH,p[1],p,n,now))return IR_TX_ERROR;
            r->active=true;r->type=PDP_ROUTE_MQTT;
        }
        if(r->type!=type||r->mqtt.req.len!=n||memcmp(r->mqtt.req.body,p,n)){
            if(r->mqtt.begin_sent&&!r->mqtt.terminal)l->mqtt_cancel_token=r->mqtt.token;
            return pr_route_finish(r,IR_TX_ERROR);
        }
        ir_status_t result=pr_mqtt_job_step(&r->mqtt,l,wifi,now);
        return result==IR_TX_COOLDOWN?result:pr_route_finish(r,result);
    }
    if(type==PDP_ROUTE_HID)return pr_hid_route_step(r,l,p,n,now);
    if(type!=PDP_ROUTE_UDP&&type!=PDP_ROUTE_BLE)return IR_TX_ERROR;
    if(!pdp_route_valid(type,p,n))return IR_TX_ERROR;
    if(!r->active){pr_route_cancel(r);r->active=true;r->type=(uint8_t)type;r->len=(uint8_t)n;r->started=now;memcpy(r->data,p,n);}
    if(r->type!=type||r->len!=n||memcmp(r->data,p,n)||(uint32_t)(now-r->started)>=PR_ROUTE_TIMEOUT_MS)
        return pr_route_finish(r,IR_TX_ERROR);
    if(r->waiting){
        if(l->pending&&l->seq==r->seq&&l->op==r->op)return IR_TX_COOLDOWN;
        if(l->timed_out||!l->online||l->reply_seq!=r->seq||l->reply_op!=r->op||l->reply_len<PRB_STATUS_SIZE)
            return pr_route_finish(r,IR_TX_ERROR);
        r->waiting=false;
        if(r->op==PRB_EXT&&r->sub==PRX_MODEM_BLE_WRITE){
            if(l->reply_len!=15u||l->reply_data[14]!=PRX_MODEM_BLE_WRITE)return pr_route_finish(r,IR_TX_ERROR);
            if(l->reply_data[0]==PRB_OK)return pr_route_finish(r,IR_REPLAY_SENT);
            /* BAD_VALUE is guaranteed by the modem to mean that the
               peer didn't match and absolutely no write was attempted.
               All transport/driver errors are terminal, never retried. */
            if(l->reply_data[0]!=PRB_BAD_VALUE||r->ble_tried)return pr_route_finish(r,IR_TX_ERROR);
            r->modem_target=true;
        }else if(r->op==PRB_EXT&&r->sub==PRX_MODEM_BLE_TARGET){
            if(l->reply_len!=15u||l->reply_data[14]!=PRX_MODEM_BLE_TARGET||l->reply_data[0]!=PRB_OK)
                return pr_route_finish(r,IR_TX_ERROR);
            r->modem_target=false;
        }else if(l->reply_data[0]!=PRB_OK)return pr_route_finish(r,IR_TX_ERROR);
        if(r->op==PRB_WIFI_SEND||r->op==PRB_BLE_WRITE)return pr_route_finish(r,IR_REPLAY_SENT);
        if(r->op==PRB_EXT&&r->sub==PRX_BLE_LINK){
            const uint8_t *d=l->reply_data;
            /* Confirm the actual peer identity; never assume a selected or
               previously paired peripheral is still the connected one. */
            if(l->reply_len!=29||d[14]!=PRX_BLE_LINK||d[15]!=PRB_CONNECTED||d[28]!=1)
                return pr_route_finish(r,IR_TX_ERROR);
            r->verified=(d[18]&1u)==(p[0]&1u)&&!memcmp(d+19,p+1,6);
            if(!r->verified){
                if(r->ble_off_tried)return pr_route_finish(r,IR_TX_ERROR);
                if(pr_route_request(r,l,PRB_BLE_OFF,NULL,0,now)){r->ble_off_tried=true;r->ble_tried=false;}
                return IR_TX_COOLDOWN;
            }
        }
    }
    if(!l->enabled||l->closing||l->close_requested||!l->online||l->sleeping||l->pending||l->queued_op)return IR_TX_COOLDOWN;
    if(!(l->remote.caps&PRB_CAP_CONNECTIONS))return pr_route_finish(r,IR_TX_ERROR);
    if(l->remote.power!=PRB_ACTIVE){uint8_t mode=PRB_ACTIVE;(void)pr_route_request(r,l,PRB_POWER,&mode,1,now);return IR_TX_COOLDOWN;}
    if(type==PDP_ROUTE_UDP){
        if(!(l->remote.caps&PRB_CAP_WIFI))return pr_route_finish(r,IR_TX_ERROR);
        if(l->remote.wifi==PRB_CONNECTED){(void)pr_route_request(r,l,PRB_WIFI_SEND,p,(uint8_t)n,now);return IR_TX_COOLDOWN;}
        if(l->remote.wifi==PRB_CONNECTING||l->remote.wifi==PRB_STARTING)return IR_TX_COOLDOWN;
        if(r->wifi_tried||!pr_wifi_session_valid(wifi->data,wifi->len))return pr_route_finish(r,IR_TX_ERROR);
        if(pr_route_request(r,l,PRB_WIFI_CONNECT,wifi->data,wifi->len,now))r->wifi_tried=true;
        return IR_TX_COOLDOWN;
    }
    if(!(l->remote.caps&PRB_CAP_BLE))return pr_route_finish(r,IR_TX_ERROR);
    if(l->modem){
        /* One targeted write for a matched connection. A disconnected
         * or different peer is selected locally by ESP, then the RP waits
         * for completion before issuing the single actual write. */
        if(r->modem_target){
            if(l->remote.ble==PRB_STARTING||l->remote.ble==PRB_CONNECTING)return IR_TX_COOLDOWN;
            uint8_t d[8]={PRX_MODEM_BLE_TARGET};memcpy(d+1,p,7);
            if(pr_route_request(r,l,PRB_EXT,d,sizeof d,now))r->ble_tried=true;
            return IR_TX_COOLDOWN;
        }
        if(r->ble_tried&&l->remote.ble!=PRB_CONNECTED){
            if(l->remote.ble==PRB_STARTING||l->remote.ble==PRB_CONNECTING)return IR_TX_COOLDOWN;
            return pr_route_finish(r,IR_TX_ERROR);
        }
        uint8_t d[30]={PRX_MODEM_BLE_WRITE};memcpy(d+1,p,n);
        (void)pr_route_request(r,l,PRB_EXT,d,(uint8_t)(n+1),now);
        return IR_TX_COOLDOWN;
    }
    if(l->remote.ble==PRB_CONNECTED){
        if(!r->verified){uint8_t cmd=PRX_BLE_LINK;(void)pr_route_request(r,l,PRB_EXT,&cmd,1,now);return IR_TX_COOLDOWN;}
        (void)pr_route_request(r,l,PRB_BLE_WRITE,p+7,(uint8_t)(n-7),now);return IR_TX_COOLDOWN;
    }
    r->verified=false;
    if(l->remote.ble==PRB_CONNECTING||l->remote.ble==PRB_STARTING)return IR_TX_COOLDOWN;
    if(r->ble_tried)return pr_route_finish(r,IR_TX_ERROR);
    if(l->remote.ble!=PRB_OFF&&l->remote.ble!=PRB_ON&&l->remote.ble!=PRB_DONE&&l->remote.ble!=PRB_ERROR){
        if(r->ble_off_tried)return pr_route_finish(r,IR_TX_ERROR);
        if(pr_route_request(r,l,PRB_BLE_OFF,NULL,0,now))r->ble_off_tried=true;
        return IR_TX_COOLDOWN;
    }
    uint8_t addr[7];memcpy(addr,p,7);addr[0]&=1u;
    if(pr_route_request(r,l,PRB_BLE_CONNECT,addr,7,now))r->ble_tried=true;
    return IR_TX_COOLDOWN;
}
#endif
