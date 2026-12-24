#ifndef PR_HID_TRANSACTION_RUNTIME_H
#define PR_HID_TRANSACTION_RUNTIME_H
/* Included after the existing GAP state machine. Radio selection belongs to
 * modem main task. Press/release run on NimBLE's own host event queue so
 * peer validation and notification cannot interleave with GAP callbacks. */
static bool hid_tx_match(const uint8_t *peer,uint16_t *handle,uint32_t *generation){
    unsigned h=atomic_load(&ble_handle);
    struct ble_gap_conn_desc d;
    if(h==UINT16_MAX||atomic_load(&ble_session)!=BLE_SESSION_HID||
       ble_gap_conn_find((uint16_t)h,&d)||!d.sec_state.encrypted||!d.sec_state.bonded||
       !pr_ble_identity_equal(peer[0],peer+1,d.peer_id_addr.type,d.peer_id_addr.val))return false;
    if(handle)*handle=(uint16_t)h;
    if(generation){portENTER_CRITICAL(&prx_ble_mux);*generation=prx_hid_generation;portEXIT_CRITICAL(&prx_ble_mux);}
    return true;
}
static void hid_job_run(struct ble_npl_event *ev){
    (void)ev;
    uint16_t h=UINT16_MAX;uint32_t gen=0;
    uint8_t result=HJ_LINK;
    if(!hid_job.release&&(atomic_load(&hid_job_cancel)||pr_ble_due(now_ms(),hid_job.deadline)))result=HJ_CANCEL;
    else if(hid_tx_match(hid_job.route,&h,&gen)&&h==hid_job.handle&&gen==hid_job.generation){
        unsigned i=hid_job.route[7],n=pr_hid_report_size(i);
        if(!prx_hid_ready(h,i)||(!hid_job.release&&prx_hid_needs_neutral(i)))result=HJ_WAIT;
        else{
            const uint8_t zero[8]={0};
            int rc=prx_hid_submit(h,i,hid_job.release?zero:hid_job.route+8,n,now_ms());
            result=rc?HJ_ERROR:HJ_SENT; /* never retry a potentially accepted press */
        }
    }
    atomic_store(&hid_job_result,result);
    atomic_store(&hid_job_state,HJ_DONE);
}
static bool hid_job_queue(pr_hid_tx_t*t,bool release,uint32_t now){
    if(atomic_load(&hid_job_state)!=HJ_IDLE||!ble_initialized||!atomic_load(&ble_synced))return false;
    hid_job.handle=t->handle;hid_job.generation=t->generation;hid_job.release=release;
    hid_job.deadline=t->last_poll+PR_HID_TX_POLL_GUARD_MS;
    if(pr_ble_due(hid_job.deadline,t->deadline))hid_job.deadline=t->deadline;
    memcpy(hid_job.route,t->route,t->len);
    atomic_store(&hid_job_cancel,false);atomic_store(&hid_job_result,HJ_WAIT);
    ble_npl_event_init(&hid_job_event,hid_job_run,NULL);
    atomic_store(&hid_job_state,HJ_QUEUED);
    ble_npl_eventq_put(nimble_port_get_dflt_eventq(),&hid_job_event);
    t->due=now;return true;
}
static void hid_tx_terminal(uint8_t result,uint8_t reason,bool turn_off){
    pr_hid_tx_finish(&hid_tx,result,reason);
    atomic_store(&hid_job_cancel,true);
    if(turn_off){esp_err_t e=ble_off();if(e){st.error=(uint32_t)e;st.ble=PRB_ERROR;}}
}
static void hid_tx_shutdown(void){
    /* Explicit radio/power shutdown wins; ble_off releases held reports
     * and terminates the link, even if a callback has already run. */
    if(pr_hid_tx_pending(&hid_tx))pr_hid_tx_finish(&hid_tx,PRX_HID_CANCELED,PRX_HID_ERR_CANCELED);
    atomic_store(&hid_job_cancel,true);
}
static bool hid_tx_connect(pr_hid_tx_t*t,uint32_t now){
    if(t->attempts>=PR_HID_TX_TRIES)return false;
    if(ble_initialized){esp_err_t e=ble_off();if(e){st.error=(uint32_t)e;return false;}}
    prx_hid_enabled=true;prx_hid_configured=true;
    prx_adv_mode=1;prx_adv_seconds=t->attempts==0?3u:4u;
    if(ble_request(PRX_BLE_ADV_OP)!=PRB_OK)return false;
    /* Set identity before the modem can start advertising. Directed first;
     * undirected fallback still checks the resolved saved identity. */
    ble_addr_t target={.type=t->route[0]};memcpy(target.val,t->route+1,6);
    ble_target_set(&target);ble_hid_directed=t->attempts==0;
    ++t->attempts;t->phase=HT_WAIT_LINK;t->due=now;
    return true;
}
static void hid_tx_tick(uint32_t now){
    pr_hid_tx_t*t=&hid_tx;
    if(!pr_hid_tx_pending(t))return;
    bool expired=pr_hid_tx_expired(t,now);
    if(st.power!=PRB_ACTIVE){hid_tx_shutdown();return;}
    if(t->phase==HT_SELECT||t->phase==HT_WAIT_LINK){
        if(t->cancel||expired){hid_tx_terminal(t->cancel?PRX_HID_CANCELED:PRX_HID_FAILED,
            t->cancel?PRX_HID_ERR_CANCELED:PRX_HID_ERR_TIMEOUT,t->phase==HT_WAIT_LINK);return;}
        if(hid_tx_match(t->route,&t->handle,&t->generation)){
            if(pr_hid_tx_prepare(t)){ble_used=now;hid_tx_terminal(PRX_HID_PREPARED,0,false);return;}
            if(!pr_hid_tx_press_allowed(t,now)||!prx_hid_ready(t->handle,t->route[7])||prx_hid_needs_neutral(t->route[7]))return;
            if(hid_job_queue(t,false,now))t->phase=HT_PRESS_JOB;
            return;
        }
        if(t->phase==HT_WAIT_LINK&&(st.ble==PRB_STARTING||st.ble==PRB_ADVERTISING||st.ble==PRB_CONNECTING))return;
        if(!hid_tx_connect(t,now))hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_LINK,true);
        return;
    }
    if(t->phase==HT_PRESS_JOB){
        if(t->cancel||expired)atomic_store(&hid_job_cancel,true);
        unsigned state=atomic_load(&hid_job_state);
        if(state==HJ_QUEUED){
            if((uint32_t)(now-t->due)>1000u)hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_NOTIFY,true);
            return;
        }
        if(state!=HJ_DONE){hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_LINK,true);return;}
        unsigned result=atomic_load(&hid_job_result);atomic_store(&hid_job_state,HJ_IDLE);
        if(result==HJ_SENT){
            /* Never submit the press again. Even if the host disconnects
             * or RP cancels, neutral/teardown is mandatory. */
            ble_used=now;t->phase=HT_RELEASE_DUE;t->due=now+PR_HID_TX_PRESS_MS;return;
        }
        if(result==HJ_WAIT&&!t->cancel&&!expired){t->phase=HT_WAIT_LINK;return;}
        hid_tx_terminal(t->cancel?PRX_HID_CANCELED:PRX_HID_FAILED,
            t->cancel?PRX_HID_ERR_CANCELED:expired?PRX_HID_ERR_TIMEOUT:PRX_HID_ERR_NOTIFY,true);
        return;
    }
    if(t->phase==HT_RELEASE_DUE){
        uint16_t h;uint32_t generation;
        if(!hid_tx_match(t->route,&h,&generation)||h!=t->handle||generation!=t->generation){
            hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_RELEASE,true);return;
        }
        if(!pr_ble_due(now,t->due))return;
        if(hid_job_queue(t,true,now))t->phase=HT_RELEASE_JOB;
        else if(expired&&(uint32_t)(now-t->deadline)>1000u)hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_RELEASE,true);
        return;
    }
    if(t->phase==HT_RELEASE_JOB){
        unsigned state=atomic_load(&hid_job_state);
        if(state==HJ_QUEUED){if((uint32_t)(now-t->due)>1000u)hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_RELEASE,true);return;}
        unsigned result=atomic_load(&hid_job_result);atomic_store(&hid_job_state,HJ_IDLE);
        if(state==HJ_DONE&&result==HJ_SENT){
            ble_used=now;hid_tx_terminal(t->cancel?PRX_HID_CANCELED:PRX_HID_SENT,t->cancel?PRX_HID_ERR_CANCELED:0,t->cancel);return;
        }
        /* Neutral is safe to retry, never the nonzero report. */
        if(state==HJ_DONE&&(result==HJ_WAIT||result==HJ_ERROR)&&++t->release_attempts<PR_HID_RELEASE_MAX){
            t->phase=HT_RELEASE_DUE;t->due=now+PR_HID_RELEASE_RETRY_MS;return;
        }
        hid_tx_terminal(PRX_HID_FAILED,PRX_HID_ERR_RELEASE,true);
    }
}
static void hid_tx_battery(uint8_t level){
    uint8_t old=atomic_load(&prx_hid_battery);prx_hid_battery_set(level);
    if(level<=100&&old!=level&&ble_initialized&&atomic_load(&ble_synced)&&
       atomic_load(&ble_session)==BLE_SESSION_HID&&st.ble==PRB_CONNECTED&&prx_battery_handle)
        ble_gatts_chr_updated(prx_battery_handle);
}
static uint8_t hid_tx_command(uint8_t op,const uint8_t*p,uint8_t n,uint8_t*out,uint8_t*out_n,uint32_t now){
    if(op==PRX_HID_BATTERY){
        if(n!=1||(p[0]>100&&p[0]!=255))return PRB_BAD_VALUE;
        hid_tx_battery(p[0]);return PRB_OK;
    }
    if(op==PRX_HID_TX_START){
        if(n!=12&&n!=15&&n!=21)return PRB_BAD_LENGTH;
        if(p[4]>100&&p[4]!=255)return PRB_BAD_VALUE;
        if(atomic_load(&pairing)||atomic_load(&auth_action))return PRB_BUSY;
        uint8_t r=pr_hid_tx_begin(&hid_tx,prb_u32(p),p+5,(uint8_t)(n-5),now);
        if(r!=PRB_OK)return r;
        hid_tx_battery(p[4]);
    }else{
        if(n!=4)return PRB_BAD_LENGTH;
        if(!hid_tx.token||prb_u32(p)!=hid_tx.token)return PRB_BAD_VALUE;
        if(op==PRX_HID_TX_CANCEL&&pr_hid_tx_pending(&hid_tx)){
            hid_tx.cancel=true;atomic_store(&hid_job_cancel,true);
        }else if(op==PRX_HID_TX_STATUS)pr_hid_tx_poll(&hid_tx,now);
    }
    pr_hid_tx_reply(&hid_tx,out);*out_n=PRX_HID_TX_REPLY;return PRB_OK;
}
#endif
