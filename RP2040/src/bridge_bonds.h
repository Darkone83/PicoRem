#ifndef PR_BRIDGE_BONDS_H
#define PR_BRIDGE_BONDS_H
#include "bridge_link.h"
/* RP-owned workflow. Never start either radio merely by entering settings.
 * Only the saved-device action initializes NimBLE to read its persistent bond
 * store. Shut it down once the result is cached; reconnect only explicitly. */
enum {PR_BONDS_LIST=1,PR_BONDS_FORGET=2,PR_BONDS_RECONNECT=3};
enum {PR_BOND_ERR_NONE=0,PR_BOND_ERR_UNSUPPORTED=1,PR_BOND_ERR_BUSY=2,PR_BOND_ERR_LINK=3,PR_BOND_ERR_REJECTED=4};
enum {PR_BOND_PROBE=1,PR_BOND_START=2,PR_BOND_FORGET=3,PR_BOND_LIST=4,PR_BOND_OFF=5,PR_BOND_CONNECT=6};
typedef struct {uint8_t action,stage,waiting,seq,op;uint32_t deadline;prb_bond_t target;} pr_bond_flow_t;
static inline void pr_bond_finish(pr_bond_flow_t *f,prb_link_t *l,uint8_t error){
    f->action=f->waiting=0;l->bond_busy=false;l->bond_error=error;
}
static inline bool pr_bond_idle(uint8_t s){return s==PRB_OFF||s==PRB_DONE||s==PRB_ERROR||s==PRB_ON;}
static inline bool pr_bond_begin(pr_bond_flow_t *f,prb_link_t *l,uint8_t action,uint8_t index,uint32_t now){
    if(f->action||action<PR_BONDS_LIST||action>PR_BONDS_RECONNECT||!pr_bond_idle(l->remote.ble)){l->bond_error=PR_BOND_ERR_BUSY;return false;}
    if(action!=PR_BONDS_LIST&&(!l->bond_valid||index>=l->bond_count)){l->bond_error=PR_BOND_ERR_LINK;return false;}
    prb_bond_t target={0};if(action!=PR_BONDS_LIST)target=l->bonds[index];
    *f=(pr_bond_flow_t){.action=action,.stage=PR_BOND_PROBE,.deadline=now+20000u,.target=target};
    l->bond_busy=true;l->bond_error=0;if(action!=PR_BONDS_RECONNECT)l->bond_valid=false;
    return true;
}
static inline bool pr_bond_send(pr_bond_flow_t *f,prb_link_t *l,uint8_t op,const uint8_t *p,uint8_t n,uint32_t now){
    if(!prb_request(l,op,p,n,now))return false;
    f->waiting=1;f->seq=l->seq;f->op=op;return true;
}
/* Returns true when a visible state changed, without blocking any other task. */
static inline bool pr_bond_step(pr_bond_flow_t *f,prb_link_t *l,uint32_t now){
    if(!f->action)return false;
    if(l->timed_out||prb_due(now,f->deadline)){pr_bond_finish(f,l,PR_BOND_ERR_LINK);return true;}
    if(!l->enabled||!l->online||l->sleeping||l->closing||l->close_requested||l->pending||l->queued_op)return false;
    if(f->waiting){
        f->waiting=0;
        if(l->reply_seq!=f->seq||l->reply_op!=f->op||l->reply_len<14||l->reply_data[0]!=PRB_OK){
            if(f->stage==PR_BOND_PROBE&&l->ext_checked&&!l->ext_v1){pr_bond_finish(f,l,PR_BOND_ERR_UNSUPPORTED);return true;}
            /* If we started the stack, make an orderly off request before finishing. */
            if(f->stage!=PR_BOND_OFF&&pr_bond_idle(l->remote.ble)&&l->remote.ble==PRB_ON){
                l->bond_error=PR_BOND_ERR_REJECTED;f->stage=PR_BOND_OFF;
            }else{pr_bond_finish(f,l,PR_BOND_ERR_REJECTED);return true;}
        }else if(f->stage==PR_BOND_PROBE){
            /* INFO populated by the correlated link parser. */
        }else if(f->stage==PR_BOND_START){
            /* Wait for the asynchronous STARTING->ON transition. */
            f->stage=f->action==PR_BONDS_FORGET?PR_BOND_FORGET:PR_BOND_LIST;
        }else if(f->stage==PR_BOND_FORGET){f->stage=PR_BOND_LIST;}
        else if(f->stage==PR_BOND_LIST){f->stage=PR_BOND_OFF;}
        else if(f->stage==PR_BOND_OFF){pr_bond_finish(f,l,l->bond_error);return true;}
        else if(f->stage==PR_BOND_CONNECT){pr_bond_finish(f,l,0);return true;}
    }
    if(l->remote.power!=PRB_ACTIVE){return prb_local_queue(l,PRB_POWER,PRB_ACTIVE,1);}
    if(f->stage==PR_BOND_PROBE){
        if(!l->ext_checked){uint8_t p=PRX_INFO;return pr_bond_send(f,l,PRB_EXT,&p,1,now);}
        if(!l->ext_v1||!(l->ext_features&PRX_F_BONDS)){pr_bond_finish(f,l,PR_BOND_ERR_UNSUPPORTED);return true;}
        f->stage=f->action==PR_BONDS_RECONNECT?PR_BOND_CONNECT:PR_BOND_START;
    }
    if(f->stage==PR_BOND_START){
        if(l->remote.ble==PRB_ON)f->stage=f->action==PR_BONDS_FORGET?PR_BOND_FORGET:PR_BOND_LIST;
        else if(pr_bond_idle(l->remote.ble)){uint8_t p=PRX_BLE_START;return pr_bond_send(f,l,PRB_EXT,&p,1,now);}
        else{pr_bond_finish(f,l,PR_BOND_ERR_BUSY);return true;}
    }
    if(f->stage==PR_BOND_FORGET||f->stage==PR_BOND_LIST){
        if(l->remote.ble==PRB_STARTING)return false;
        if(l->remote.ble!=PRB_ON){pr_bond_finish(f,l,PR_BOND_ERR_REJECTED);return true;}
        if(f->stage==PR_BOND_LIST){uint8_t p=PRX_BLE_BONDS;return pr_bond_send(f,l,PRB_EXT,&p,1,now);}
        uint8_t p[8]={PRX_BLE_FORGET,f->target.type};memcpy(p+2,f->target.addr,6);return pr_bond_send(f,l,PRB_EXT,p,sizeof p,now);
    }
    if(f->stage==PR_BOND_OFF)return pr_bond_send(f,l,PRB_BLE_OFF,NULL,0,now);
    if(f->stage==PR_BOND_CONNECT){
        if(!pr_bond_idle(l->remote.ble)){pr_bond_finish(f,l,PR_BOND_ERR_BUSY);return true;}
        uint8_t p[9]={PRX_BLE_RECONNECT,1,f->target.type};memcpy(p+3,f->target.addr,6);return pr_bond_send(f,l,PRB_EXT,p,sizeof p,now);
    }
    return false;
}
#endif
