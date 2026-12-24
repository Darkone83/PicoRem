#ifndef PR_MQTT_ROUTE_H
#define PR_MQTT_ROUTE_H
#include "mqtt_wire.h"
#include "bridge_link.h"
#include "wifi_session.h"
#include "ir_logic.h"
/* No dynamic memory, no sleeps. Core 0 queues one bridge request per tick;
 * core 1 owns the UART. The modem alone performs DNS/TCP/MQTT/TLS. */
#define PR_MQ_ROUTE_MS 45000u
#define PR_MQ_STAGE_MS 15000u
typedef struct {
    bool active,waiting,wifi_tried,begun,begin_sent,commit_sent,terminal;
    uint8_t seq,op,sub;
    uint16_t have,expected;
    uint32_t token,started,staged_at,due;
    pr_mqtt_request_t req;
    pr_mqtt_view_t result;
} pr_mqtt_job_t;
static inline bool pr_mqtt_available(const prb_link_t *l){
    return l->ext_checked&&l->ext_v1&&(l->ext_features&PRX_F_MQTT);
}
static inline void pr_mqtt_job_reset(pr_mqtt_job_t *j){pr_mqtt_wipe(j,sizeof *j);}
static inline bool pr_mqtt_start(pr_mqtt_job_t *j,uint8_t kind,uint8_t slot,const uint8_t *p,size_t n,uint32_t now){
    if(j->active||slot>=PR_MQ_SLOTS)return false;
    if(kind==PR_MQ_BROKER?(!pr_mqtt_broker_valid(p,n)||p[1]!=slot):
       kind==PR_MQ_PUBLISH?(!pr_mqtt_publish_valid(p,n)||p[1]!=slot):
       (kind!=PR_MQ_INFO&&kind!=PR_MQ_CLEAR)||n!=0)return false;
    pr_mqtt_job_reset(j);
    j->active=true;j->started=now;j->req.kind=kind;j->req.slot=slot;j->req.len=(uint16_t)n;
    if(n)memcpy(j->req.body,p,n);
    j->result.slot=slot;j->result.state=PR_MQ_RUNNING;
    return true;
}
/* Seed once with RP2040's existing boot entropy helper. An odd
 * multiplier is a bijection on the serial counter, so no token is
 * repeated in one boot (up to wrap). Salt avoids predictable reuse on
 * an independent RP reboot with the modem's history still in RAM. */
static uint32_t pr_mqtt_nonce,pr_mqtt_serial;
static inline void pr_mqtt_seed(uint32_t seed){pr_mqtt_nonce=seed;pr_mqtt_serial=0;}
static inline uint32_t pr_mqtt_token(uint32_t now){
    (void)now;
    uint32_t token;
    do{token=pr_mqtt_nonce^(++pr_mqtt_serial*2654435761u);}while(!token);
    return token;
}
static inline bool pr_mqtt_send(pr_mqtt_job_t *j,prb_link_t *l,uint8_t op,const uint8_t *p,uint8_t n,uint32_t now){
    if(l->queued_op||l->closing||l->close_requested||!prb_request(l,op,p,n,now))return false;
    j->waiting=true;j->seq=l->seq;j->op=op;j->sub=op==PRB_EXT?p[0]:0;return true;
}
static inline ir_status_t pr_mqtt_end(pr_mqtt_job_t *j,prb_link_t *l,uint8_t state,uint8_t reason,bool known){
    if(!known&&j->begin_sent&&j->token)l->mqtt_cancel_token=j->token;
    if(!known&&j->commit_sent)state=PR_MQ_UNCERTAIN;
    j->terminal=true;j->result.state=state;j->result.reason=reason;
    pr_mqtt_wipe(j->req.body,sizeof j->req.body);
    return state==PR_MQ_CONFIGURED||state==PR_MQ_SENT||state==PR_MQ_ACK||state==PR_MQ_INFO_OK||state==PR_MQ_CLEARED?IR_REPLAY_SENT:IR_TX_ERROR;
}
static inline void pr_mqtt_cancel_tick(prb_link_t *l,uint32_t now){
    if(!l->mqtt_cancel_token)return;
    if(!l->enabled||l->timed_out||l->closing||l->close_requested||l->sleeping){l->mqtt_cancel_token=0;return;}
    if(!l->online||l->pending||l->queued_op)return;
    if(l->remote.power!=PRB_ACTIVE||!pr_mqtt_available(l)){l->mqtt_cancel_token=0;return;}
    uint8_t d[5]={PRX_MQTT_CANCEL};prb_put32(d+1,l->mqtt_cancel_token);
    if(prb_request(l,PRB_EXT,d,sizeof d,now))l->mqtt_cancel_token=0;
}
static inline bool pr_mqtt_meta(pr_mqtt_view_t *v,const uint8_t *d,size_t n,uint8_t slot){
    if(n<7||d[0]!=slot||d[1]>1||d[3]>1||(d[2]&~7u)||d[6]>PR_MQ_HOST_MAX||n!=7u+d[6])return false;
    if(d[1]?(!pr_mqtt_host(d+7,d[6])||!prb_u16(d+4)):(d[2]||d[3]||prb_u16(d+4)||d[6]))return false;
    v->meta_valid=true;v->present=d[1]!=0;v->auth=d[3]!=0;v->flags=d[2];v->port=prb_u16(d+4);
    memset(v->host,0,sizeof v->host);memcpy(v->host,d+7,d[6]);return true;
}
static inline ir_status_t pr_mqtt_job_step(pr_mqtt_job_t *j,prb_link_t *l,const pr_wifi_session_t *wifi,uint32_t now){
    if(!j->active||j->terminal)return IR_TX_ERROR;
    if((uint32_t)(now-j->started)>=PR_MQ_ROUTE_MS||
       (j->begun&&!j->commit_sent&&(uint32_t)(now-j->staged_at)>=PR_MQ_STAGE_MS))
        return pr_mqtt_end(j,l,PR_MQ_TIMEOUT,PR_MQ_ERR_TIMEOUT,false);
    if(j->waiting){
        if(l->pending&&l->seq==j->seq&&l->op==j->op)return IR_TX_COOLDOWN;
        if(l->timed_out||!l->online||l->reply_seq!=j->seq||l->reply_op!=j->op||l->reply_len<PRB_STATUS_SIZE)
            return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
        j->waiting=false;const uint8_t *d=l->reply_data;
        if(j->op==PRB_EXT&&(l->reply_len<15u||d[14]!=j->sub)){
            if(j->sub==PRX_INFO&&d[0]==PRB_UNSUPPORTED)return pr_mqtt_end(j,l,PR_MQ_UNSUPPORTED,0,true);
            return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
        }
        if(d[0]!=PRB_OK){
            /* BUSY COMMIT is an explicit pre-execution refusal while staging.
             * Never replay a COMMIT whose acknowledgement was lost. */
            if(j->sub==PRX_MQTT_COMMIT&&d[0]==PRB_BUSY&&j->begun){
                j->commit_sent=false;j->due=now+150u;return IR_TX_COOLDOWN;
            }
            if(j->sub==PRX_MQTT_BEGIN){j->begin_sent=false;return pr_mqtt_end(j,l,d[0]==PRB_BUSY?PR_MQ_BUSY:PR_MQ_REJECTED,0,true);}
            if(j->sub==PRX_MQTT_BROKER_CLEAR&&d[0]==PRB_BUSY)return pr_mqtt_end(j,l,PR_MQ_BUSY,0,true);
            return pr_mqtt_end(j,l,d[0]==PRB_BUSY?PR_MQ_BUSY:PR_MQ_REJECTED,j->op==PRB_WIFI_CONNECT?PR_MQ_ERR_WIFI:0,false);
        }
        if(j->sub==PRX_MQTT_BROKER_INFO){
            if(!pr_mqtt_meta(&j->result,d+15,l->reply_len-15u,j->req.slot))return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
            return pr_mqtt_end(j,l,PR_MQ_INFO_OK,0,true);
        }
        if(j->sub==PRX_MQTT_BROKER_CLEAR){
            if(l->reply_len!=15)return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
            j->result.meta_valid=true;
            return pr_mqtt_end(j,l,PR_MQ_CLEARED,0,true);
        }
        if(j->sub>=PRX_MQTT_BEGIN&&j->sub<=PRX_MQTT_STATUS){
            if(l->reply_len!=15u+PR_MQ_REPLY||prb_u32(d+15)!=j->token||d[19]!=j->req.kind||d[22]||
               prb_u16(d+25)!=j->req.len||prb_u16(d+23)>j->req.len)
                return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
            uint8_t state=d[20],reason=d[21];uint16_t have=prb_u16(d+23);
            if(j->sub==PRX_MQTT_BEGIN){
                if(state!=PR_MQ_STAGING||have){j->begin_sent=false;return pr_mqtt_end(j,l,PR_MQ_REJECTED,0,true);}
                j->begun=true;j->staged_at=now;j->have=0;
            }else if(state==PR_MQ_STAGING){
                if(j->sub!=PRX_MQTT_PART||have!=j->expected)return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
                j->have=have;
            }else if(state==PR_MQ_RUNNING){
                if(!j->commit_sent||have!=j->req.len)return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
                j->due=now+100u;
            }else if(state>=PR_MQ_CONFIGURED&&state<=PR_MQ_TIMEOUT){
                if((state==PR_MQ_CONFIGURED||state==PR_MQ_SENT||state==PR_MQ_ACK)&&
                   (!j->commit_sent||have!=j->req.len||
                    (j->req.kind==PR_MQ_BROKER?state!=PR_MQ_CONFIGURED:
                     state!=(j->req.body[2]?PR_MQ_ACK:PR_MQ_SENT))))
                    return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
                return pr_mqtt_end(j,l,state,reason,true);
            }else return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
        }
    }
    if(l->timed_out||(j->begin_sent&&(!l->enabled||!l->online||l->closing||l->close_requested||l->sleeping)))
        return pr_mqtt_end(j,l,PR_MQ_LINK,0,false);
    if(!l->enabled||!l->online||l->pending||l->queued_op||l->closing||l->close_requested||l->sleeping||prb_baud_busy(l))return IR_TX_COOLDOWN;
    if(l->mqtt_cancel_token){pr_mqtt_cancel_tick(l,now);return IR_TX_COOLDOWN;}
    if(j->due&&!prb_due(now,j->due))return IR_TX_COOLDOWN;
    j->due=0;
    if(l->remote.power!=PRB_ACTIVE){uint8_t mode=PRB_ACTIVE;(void)pr_mqtt_send(j,l,PRB_POWER,&mode,1,now);return IR_TX_COOLDOWN;}
    if(!l->ext_checked){uint8_t d=PRX_INFO;(void)pr_mqtt_send(j,l,PRB_EXT,&d,1,now);return IR_TX_COOLDOWN;}
    if(!pr_mqtt_available(l))return pr_mqtt_end(j,l,PR_MQ_UNSUPPORTED,0,true);
    if(j->req.kind==PR_MQ_INFO||j->req.kind==PR_MQ_CLEAR){
        uint8_t d[2]={j->req.kind==PR_MQ_INFO?PRX_MQTT_BROKER_INFO:PRX_MQTT_BROKER_CLEAR,j->req.slot};
        if(pr_mqtt_send(j,l,PRB_EXT,d,sizeof d,now)&&j->req.kind==PR_MQ_CLEAR)j->commit_sent=true;
        return IR_TX_COOLDOWN;
    }
    /* Join before reserving the modem's 15-second staging buffer. Once
     * COMMIT is attempted, only STATUS/CANCEL is permitted, even if Wi-Fi drops. */
    if(j->req.kind==PR_MQ_PUBLISH&&!j->begun){
        if(!(l->remote.caps&PRB_CAP_WIFI))return pr_mqtt_end(j,l,PR_MQ_UNSUPPORTED,0,true);
        if(l->remote.wifi!=PRB_CONNECTED){
            if(l->remote.wifi==PRB_STARTING||l->remote.wifi==PRB_CONNECTING)return IR_TX_COOLDOWN;
            if(j->wifi_tried||!pr_wifi_session_valid(wifi->data,wifi->len))return pr_mqtt_end(j,l,PR_MQ_FAILED,PR_MQ_ERR_WIFI,true);
            if(pr_mqtt_send(j,l,PRB_WIFI_CONNECT,wifi->data,wifi->len,now))j->wifi_tried=true;
            return IR_TX_COOLDOWN;
        }
    }
    uint8_t d[128];uint8_t n;
    if(!j->begun){
        if(!j->token)j->token=pr_mqtt_token(now);
        d[0]=PRX_MQTT_BEGIN;prb_put32(d+1,j->token);d[5]=j->req.kind;prb_put16(d+6,j->req.len);n=8;
        if(pr_mqtt_send(j,l,PRB_EXT,d,n,now))j->begin_sent=true;
    }else if(j->commit_sent){
        d[0]=PRX_MQTT_STATUS;prb_put32(d+1,j->token);(void)pr_mqtt_send(j,l,PRB_EXT,d,5,now);
    }else if(j->have<j->req.len){
        uint16_t count=(uint16_t)(j->req.len-j->have);if(count>PR_MQ_PART_MAX)count=PR_MQ_PART_MAX;
        d[0]=PRX_MQTT_PART;prb_put32(d+1,j->token);prb_put16(d+5,j->have);memcpy(d+7,j->req.body+j->have,count);
        if(pr_mqtt_send(j,l,PRB_EXT,d,(uint8_t)(7u+count),now))j->expected=(uint16_t)(j->have+count);
    }else{
        d[0]=PRX_MQTT_COMMIT;prb_put32(d+1,j->token);
        if(pr_mqtt_send(j,l,PRB_EXT,d,5,now))j->commit_sent=true;
    }
    pr_mqtt_wipe(d,sizeof d);
    return IR_TX_COOLDOWN;
}
#endif
