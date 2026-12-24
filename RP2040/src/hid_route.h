#ifndef PR_HID_ROUTE_H
#define PR_HID_ROUTE_H
/* Included by command_route.h. One logical key = exactly one acknowledged
 * nonzero report followed by a neutral report. No uncertain press replay.
 * A saved host must initiate the peripheral connection; never central-connect
 * to it or automatically enter pairing mode. */
#define PR_HID_ROUTE_TIMEOUT_MS 26000u
#define PR_HID_ADV_SECONDS 18u
#define PR_HID_LEASE_MS 20000u
enum {PR_HID_INIT,PR_HID_OFF,PR_HID_ENABLE,PR_HID_ADV,PR_HID_LINK,PR_HID_PRESS,PR_HID_RELEASE};
/* Autonomous modem path (v1.6+). Never submit a second nonzero
 * transaction after an uncertain outcome; STATUS is read-only / consent
 * heartbeat. A canceled RP route requests CANCEL, or modem expires it. */
static inline uint32_t pr_hid_token(prb_link_t*l,uint32_t now){
    uint32_t serial=++l->hid_serial;
    uint32_t token=(now*2654435761u)^serial;
    if(!token){token=++l->hid_serial;if(!token)token=++l->hid_serial;}
    return token;
}
static inline uint8_t pr_hid_battery(const prb_link_t*l){return l->hid_battery_valid?l->hid_battery:255u;}
static inline uint8_t pr_hid_tx_data(uint8_t*d,uint32_t token,const prb_link_t*l,const uint8_t*p,uint8_t n){
    d[0]=PRX_HID_TX_START;prb_put32(d+1,token);d[5]=pr_hid_battery(l);memcpy(d+6,p,n);return (uint8_t)(6+n);
}
static inline bool pr_hid_tx_available(const prb_link_t*l){
    return l->ext_checked&&l->ext_v1&&(l->ext_features&PRX_F_HID_TX)!=0;
}
static inline void pr_hid_cancel_tick(prb_link_t*l,uint32_t now){
    if(!l->hid_cancel_token)return;
    if(!l->enabled||l->timed_out||l->sleeping||l->closing||l->close_requested){l->hid_cancel_token=0;return;}
    if(!l->online||l->pending||l->queued_op)return;
    if(l->remote.power!=PRB_ACTIVE||!pr_hid_tx_available(l)){l->hid_cancel_token=0;return;}
    uint8_t d[5]={PRX_HID_TX_CANCEL};prb_put32(d+1,l->hid_cancel_token);
    if(prb_request(l,PRB_EXT,d,sizeof d,now))l->hid_cancel_token=0;
}
static inline ir_status_t pr_hid_tx_abort(pr_route_t*r,prb_link_t*l){
    if(r->hid_token)l->hid_cancel_token=r->hid_token;
    return pr_route_finish(r,IR_TX_ERROR);
}
static inline ir_status_t pr_hid_tx_step(pr_route_t*r,prb_link_t*l,const uint8_t*p,uint8_t n,uint32_t now){
    if(r->waiting){
        if(l->pending&&l->seq==r->seq&&l->op==r->op)return IR_TX_COOLDOWN;
        if(l->timed_out||!l->online||l->reply_seq!=r->seq||l->reply_op!=r->op||l->reply_len<15||l->reply_data[14]!=r->sub)
            return pr_hid_tx_abort(r,l);
        r->waiting=false;
        const uint8_t*d=l->reply_data;
        if(r->sub==PRX_HID_TX_START&&d[0]==PRB_BUSY&&r->hid_checks<4u){
            /* BUSY proves no new transaction was accepted. */
            ++r->hid_checks;r->hid_due=now+80u;
        }else{
            if(d[0]!=PRB_OK||l->reply_len!=15u+PRX_HID_TX_REPLY||prb_u32(d+15)!=r->hid_token)
                return pr_hid_tx_abort(r,l);
            r->hid_started=true;
            if(d[19]==PRX_HID_SENT)return pr_route_finish(r,IR_REPLAY_SENT);
            if(d[19]!=PRX_HID_PENDING)return pr_route_finish(r,IR_TX_ERROR);
            r->hid_due=now+(l->remote.ble==PRB_CONNECTED?20u:80u);
        }
    }
    if(!l->enabled||!l->online||l->timed_out||l->sleeping||l->closing||l->close_requested)
        return pr_hid_tx_abort(r,l);
    if(l->hid_cancel_token){pr_hid_cancel_tick(l,now);return IR_TX_COOLDOWN;}
    if(l->pending||l->queued_op||l->remote.power!=PRB_ACTIVE)return IR_TX_COOLDOWN;
    if(r->hid_due&&!prb_due(now,r->hid_due))return IR_TX_COOLDOWN;
    if(!r->hid_started){
        uint8_t d[22];uint8_t len=pr_hid_tx_data(d,r->hid_token,l,p,n);
        (void)pr_route_request(r,l,PRB_EXT,d,len,now);
    }else{
        uint8_t d[5]={PRX_HID_TX_STATUS};prb_put32(d+1,r->hid_token);
        (void)pr_route_request(r,l,PRB_EXT,d,sizeof d,now);
    }
    return IR_TX_COOLDOWN;
}
/* Preview-only warmup is safe only with a single unambiguous HID host.
 * It never sends a key, even if the RP subsequently abandons the request. */
static inline bool pr_hid_profile_peer(const pdp_view_t*v,uint8_t peer[7]){
    bool found=false;
    for(unsigned i=0;i<v->count;++i){
        const uint8_t*p;size_t n;
        uint8_t type=pdp_route(v,i,&p,&n);
        if(type==PDP_ROUTE_BLE)return false; /* do not preempt GATT */
        if(type!=PDP_ROUTE_HID)continue;
        if(!pdp_route_valid(PDP_ROUTE_HID,p,n))return false;
        if(found){if((p[0]&1u)!=(peer[0]&1u)||memcmp(p+1,peer+1,6))return false;}
        else{memcpy(peer,p,7);found=true;}
    }
    return found;
}
static inline ir_status_t pr_hid_route_step(pr_route_t *r,prb_link_t *l,const uint8_t *p,size_t n,uint32_t now){
    if(!pdp_route_valid(PDP_ROUTE_HID,p,n))return IR_TX_ERROR;
    if(!r->active){pr_route_cancel(r);r->active=true;r->type=PDP_ROUTE_HID;r->len=(uint8_t)n;r->started=now;memcpy(r->data,p,n);}
    if(r->type!=PDP_ROUTE_HID||r->len!=n||memcmp(r->data,p,n)||(uint32_t)(now-r->started)>=(r->hid_token?PRX_HID_TX_LIMIT_MS+6000u:PR_HID_ROUTE_TIMEOUT_MS))
        return r->hid_token?pr_hid_tx_abort(r,l):pr_route_finish(r,IR_TX_ERROR);
    if(r->hid_token)return pr_hid_tx_step(r,l,p,(uint8_t)n,now);
    if(r->waiting){
        if(l->pending&&l->seq==r->seq&&l->op==r->op)return IR_TX_COOLDOWN;
        if(l->timed_out||!l->online||l->reply_seq!=r->seq||l->reply_op!=r->op||l->reply_len<PRB_STATUS_SIZE)
            return pr_route_finish(r,IR_TX_ERROR);
        r->waiting=false;
        uint8_t result=l->reply_data[0];
        if(r->op==PRB_EXT&&(l->reply_len<15||l->reply_data[14]!=r->sub))
            return pr_route_finish(r,IR_TX_ERROR);
        /* Modem v1.5 rejects BAD_VALUE/BUSY before submitting a report.
         * Let a freshly connected host restore CCCDs, but never retry
         * HW_ERROR, a timed-out ACK, or an accepted press. */
        if(r->hid_stage==PR_HID_PRESS&&r->sub==PRX_HID_REPORT&&(result==PRB_BAD_VALUE||result==PRB_BUSY)&&r->hid_checks<10u){
            ++r->hid_checks;r->hid_stage=PR_HID_LINK;r->hid_due=now+120u; r->verified=false;
        }else if(result!=PRB_OK)return pr_route_finish(r,IR_TX_ERROR);
        else if(r->op==PRB_EXT&&r->sub==PRX_HID_ENABLE){r->hid_stage=PR_HID_ADV;}
        else if(r->op==PRB_EXT&&r->sub==PRX_BLE_ADV_START){l->hid_session=true;r->ble_tried=true;r->hid_stage=PR_HID_LINK;}
        else if(r->op==PRB_EXT&&r->sub==PRX_BLE_LINK){
            const uint8_t *d=l->reply_data;
            if(l->reply_len!=29||d[15]!=PRB_CONNECTED||d[28]!=1||(d[25]&5u)!=5u||d[18]>3)
                return pr_route_finish(r,IR_TX_ERROR);
            if((d[18]&1u)!=(p[0]&1u)||memcmp(d+19,p+1,6)){
                /* Switching profiles may find the previous bonded host.
                 * Re-advertise once; never send a report to that host. */
                if(r->ble_tried||r->ble_off_tried)return pr_route_finish(r,IR_TX_ERROR);
                r->ble_off_tried=true;r->verified=false;r->hid_stage=PR_HID_OFF;
            }else{r->verified=true;r->hid_stage=PR_HID_PRESS;}
        }else if(r->op==PRB_EXT&&r->sub==PRX_HID_REPORT){
            if(r->hid_stage==PR_HID_RELEASE)return pr_route_finish(r,IR_REPLAY_SENT);
            r->hid_stage=PR_HID_RELEASE;r->hid_due=now+15u;
        }else if(r->op==PRB_BLE_OFF){r->hid_stage=PR_HID_ENABLE;}
    }
    if(!l->enabled||l->closing||l->close_requested||!l->online||l->sleeping||l->pending||l->queued_op)return IR_TX_COOLDOWN;
    if(!(l->remote.caps&PRB_CAP_BLE))return pr_route_finish(r,IR_TX_ERROR);
    if(l->remote.power!=PRB_ACTIVE){
        if(r->hid_stage==PR_HID_RELEASE)return pr_route_finish(r,IR_TX_ERROR);
        uint8_t mode=PRB_ACTIVE;(void)pr_route_request(r,l,PRB_POWER,&mode,1,now);return IR_TX_COOLDOWN;
    }
    if(!l->ext_checked){uint8_t op=PRX_INFO;(void)pr_route_request(r,l,PRB_EXT,&op,1,now);return IR_TX_COOLDOWN;}
    if(!l->ext_v1||!(l->ext_features&PRX_F_HID))return pr_route_finish(r,IR_TX_ERROR);
    if(pr_hid_tx_available(l)){
        if(l->hid_cancel_token){pr_hid_cancel_tick(l,now);return IR_TX_COOLDOWN;}
        r->hid_token=pr_hid_token(l,now);
        return pr_hid_tx_step(r,l,p,(uint8_t)n,now);
    }
    if(r->hid_stage==PR_HID_INIT){
        if(l->hid_session&&(l->remote.ble==PRB_CONNECTED||l->remote.ble==PRB_ADVERTISING||l->remote.ble==PRB_CONNECTING))
            r->hid_stage=PR_HID_LINK;
        else if(l->remote.ble==PRB_OFF||l->remote.ble==PRB_DONE||l->remote.ble==PRB_ERROR)r->hid_stage=PR_HID_ENABLE;
        else r->hid_stage=PR_HID_OFF;
    }
    if(r->hid_stage==PR_HID_OFF){(void)pr_route_request(r,l,PRB_BLE_OFF,NULL,0,now);return IR_TX_COOLDOWN;}
    if(r->hid_stage==PR_HID_ENABLE){uint8_t d[]={PRX_HID_ENABLE,1};(void)pr_route_request(r,l,PRB_EXT,d,sizeof d,now);return IR_TX_COOLDOWN;}
    if(r->hid_stage==PR_HID_ADV){uint8_t d[]={PRX_BLE_ADV_START,1,PR_HID_ADV_SECONDS,0};(void)pr_route_request(r,l,PRB_EXT,d,sizeof d,now);return IR_TX_COOLDOWN;}
    if(r->hid_due&&!prb_due(now,r->hid_due))return IR_TX_COOLDOWN;
    r->hid_due=0;
    if(r->hid_stage==PR_HID_LINK){
        if(l->remote.ble==PRB_ADVERTISING||l->remote.ble==PRB_CONNECTING||l->remote.ble==PRB_STARTING)return IR_TX_COOLDOWN;
        if(!l->hid_session||l->remote.ble!=PRB_CONNECTED)return pr_route_finish(r,IR_TX_ERROR);
        uint8_t d=PRX_BLE_LINK;(void)pr_route_request(r,l,PRB_EXT,&d,1,now);return IR_TX_COOLDOWN;
    }
    if(!l->hid_session||l->remote.ble!=PRB_CONNECTED||!r->verified)return pr_route_finish(r,IR_TX_ERROR);
    uint8_t report[10]={PRX_HID_REPORT,p[7]};
    if(r->hid_stage==PR_HID_PRESS)memcpy(report+2,p+8,n-8u);
    (void)pr_route_request(r,l,PRB_EXT,report,(uint8_t)(n-6u),now);
    return IR_TX_COOLDOWN;
}
#endif
