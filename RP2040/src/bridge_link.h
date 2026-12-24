#ifndef PR_BRIDGE_LINK_H
#define PR_BRIDGE_LINK_H
#include "bridge_v1.h"
#include "bridge_bulk.h"

/* TX preamble for HELLO is independent of the binary frame and nonblocking.
 * The first burst wakes the S3, the second clears the wake indication; only
 * the framed HELLO is interpreted as a command. Mutating requests never retry. */
typedef struct {uint8_t type,addr[6];} prb_bond_t;
typedef struct {
    prb_stream_t parser;
    prb_status_t remote;
    prb_detail_t detail;prb_peer_t peers[PRB_PEER_LIMIT];uint8_t peer_loaded;
    uint8_t seq,op,tx[PRB_BULK_FRAME];uint16_t tx_n,tx_pos;bool bulk_pending;
    uint8_t wake_phase,wake_bytes;
    uint8_t reply_seq,reply_op,reply_len,reply_data[PRB_MAX_PAYLOAD];
    /* UI requests wait behind a read-only status transaction rather than
       disappearing when the user taps during the poll. */
    uint8_t queued_op,queued_value,queued_len,local_notice;
    uint8_t queued_data[8];
    uint8_t tcp_reply[PRB_BULK_PAYLOAD];uint16_t tcp_reply_len;bool tcp_reply_ready,tcp_reply_bulk;
    uint32_t detail_polled;
    bool ext_checked,ext_v1,bond_busy,bond_valid;
    bool modem,modem_attempted,modem_tcp_hint,modem_lan_wanted;
    bool hid_session; /* only a correlated local HID advertise ACK sets this */
    uint32_t hid_serial,hid_cancel_token,mqtt_cancel_token;
    uint8_t hid_battery,hid_battery_last;
    bool hid_battery_valid,hid_battery_sent;
    uint32_t modem_events;
    uint8_t bond_count,bond_error,ext_major,ext_minor;
    uint32_t ext_features;
    prb_bond_t bonds[PRB_PEER_LIMIT];
    bool close_requested,studio_owner;
    uint8_t close_attempts;uint32_t close_retry_at;
    uint32_t tx_bytes,rx_bytes,valid_replies,bulk_replies,uart_errors;
    /* Session-local timing of complete TCP UART request/ACK pairs, including
       firmware scheduling. The average is an EWMA, not network RTT. */
    uint32_t tcp_roundtrips,tcp_last_ms,tcp_max_ms,tcp_avg_q8;
    uint32_t frame_crc_errors,frame_format_errors,frame_gap_resets;
    bool enabled,online,pending,timed_out,closing,sleeping;
    uint32_t requested,polled,wake_deadline,sleep_ack;
    /* Fast LAN handshake has its own ACK mailbox; never replace a user
       command's correlated reply or replay an uncertain write. */
    uint32_t baud,wire_baud,baud_target,baud_deadline,baud_attempt_at,baud_failures,rx_overruns,link_timeouts;
    uint8_t baud_phase,baud_limit,baud_tries,baud_reply_len,baud_reply_seq,baud_reply_op;
    uint8_t baud_reply[33];
    bool baud_done;

} prb_link_t;
/* Explicitly rejected shutdown may retry; a lost ACK is uncertain and
 * never replayed. Modem's independent host-loss timer is the fallback. */
static inline bool prb_shutdown_ok(const prb_link_t *l){
    return l->online&&!l->pending&&l->reply_op==PRB_POWER&&l->reply_seq==l->seq&&
        l->remote.result==PRB_OK&&
        (l->remote.power==PRB_LIGHT_SLEEP||l->remote.power==PRB_STANDBY)&&
        l->remote.wifi==PRB_OFF&&l->remote.ble==PRB_OFF&&l->remote.rgb==PRB_LED_OFF;
}
static inline bool prb_shutdown_retry(const prb_link_t *l){
    return l->online&&!l->pending&&!l->timed_out&&l->reply_op==PRB_POWER&&
        l->reply_seq==l->seq&&l->remote.result!=PRB_OK&&l->close_attempts<3u;
}
static inline bool prb_due(uint32_t now,uint32_t deadline){
    return (int32_t)(now-deadline)>=0;
}
static inline bool prb_baud_busy(const prb_link_t *l){return l->baud_phase!=0;}
static inline bool prb_request_raw(prb_link_t *l,uint8_t op,const uint8_t *data,uint8_t n,uint32_t now){
    if(!l->enabled||l->pending||(l->sleeping&&op!=PRB_HELLO))return false;
    size_t len=prb_encode(l->tx,++l->seq,op,data,n);
    if(!len)return false;
    if(prb_baud_busy(l))l->baud_reply_len=0;
    else if(op!=PRB_STATUS&&op!=PRB_INFO&&op!=PRB_DETAIL&&op!=PRB_BLE_PEER&&op!=PRB_TCP_IO)l->reply_len=0;
    if(op==PRB_TCP_IO)l->tcp_reply_ready=false;
    if(op==PRB_DETAIL)l->detail_polled=now;
    if(op==PRB_BLE_SCAN){l->peer_loaded=0;l->detail.peer_count=0;l->detail.security=0;}
    if(op==PRB_BLE_PAIR||op==PRB_BLE_PAIR_ADV||(op==PRB_EXT&&n&&data[0]==PRX_BLE_RECONNECT)){l->detail.security=0;l->detail.auth=0;}
    if(op==PRB_HELLO||op==PRB_BLE_OFF||op==PRB_BLE_SCAN||op==PRB_BLE_ADV||op==PRB_BLE_PAIR_ADV||op==PRB_BLE_CONNECT||op==PRB_BLE_PAIR||
       (op==PRB_EXT&&n&&(data[0]==PRX_BLE_RECONNECT||data[0]==PRX_MODEM_BLE_TARGET||data[0]==PRX_BLE_ADV_START||data[0]==PRX_BLE_DISCONNECT||data[0]==PRX_HID_ENABLE||data[0]==PRX_HID_TX_START)))
        l->hid_session=false;
    l->bulk_pending=false;l->op=op;l->tx_n=(uint16_t)len;l->tx_pos=0;l->pending=true;l->timed_out=false;
    l->requested=now;l->polled=now;l->wake_phase=0;
    if(op==PRB_HELLO){
        l->wake_phase=1;l->wake_bytes=8;
        l->wake_deadline=l->sleeping&&!prb_due(now,l->sleep_ack+PRB_SLEEP_GUARD_MS+50u)
            ?l->sleep_ack+PRB_SLEEP_GUARD_MS+50u:now;
        l->sleeping=false;l->online=false;
        if(l->modem)l->detail_polled=now-PRX_MODEM_HEALTH_MS;
        memset(&l->parser,0,sizeof l->parser);
    }
    return true;
}
static inline bool prb_request(prb_link_t *l,uint8_t op,const uint8_t *data,uint8_t n,uint32_t now){
    return !prb_baud_busy(l)&&prb_request_raw(l,op,data,n,now);
}
static inline bool prb_modem_available(const prb_link_t *l){
    return l->ext_checked&&l->ext_v1&&(l->ext_features&PRX_F_MODEM)!=0;
}
static inline bool prb_bulk_supported(const prb_link_t *l){
    return l->ext_checked&&l->ext_v1&&(l->ext_features&PRB_BULK_FEATURE)!=0;
}
static inline bool prb_request_bulk(prb_link_t *l,const uint8_t *p,uint16_t n,uint32_t now){
    if(!l->enabled||!l->online||l->pending||l->sleeping||prb_baud_busy(l)||!prb_bulk_supported(l)||
       n<PRB_TCP_HEAD||n>PRB_TCP_HEAD+PRB_BULK_BLOCK)return false;
    size_t bytes=prb_bulk_encode(l->tx,++l->seq,PRB_TCP_IO,p,n);if(!bytes)return false;
    l->op=PRB_TCP_IO;l->bulk_pending=true;l->tx_n=(uint16_t)bytes;l->tx_pos=0;
    l->pending=true;l->timed_out=false;l->tcp_reply_ready=false;
    l->requested=l->polled=now;l->wake_phase=0;return true;
}
/* Call only when hardware TX can accept a byte. Gaps start after the final
 * byte has entered the FIFO; the delay substantially exceeds FIFO wire time. */
static inline bool prb_next_tx(prb_link_t *l,uint32_t now,uint8_t *b){
    if(!l->pending)return false;
    if(l->wake_phase){
        if(!prb_due(now,l->wake_deadline))return false;
        if(l->wake_phase==3){l->wake_phase=0;}
        else{
            *b=0x55;
            if(--l->wake_bytes==0){
                if(l->wake_phase==1){l->wake_phase=2;l->wake_bytes=8;l->wake_deadline=now+PRB_WAKE_GAP_MS;}
                else{l->wake_phase=3;l->wake_deadline=now+PRB_WAKE_SETTLE_MS;}
            }
            return true;
        }
    }
    if(l->tx_pos>=l->tx_n)return false;
    *b=l->tx[l->tx_pos++];return true;
}
static inline void prb_tcp_timing(prb_link_t *l,uint32_t now){
    uint32_t ms=now-l->requested;
    if(ms>6000u)ms=6000u;
    l->tcp_last_ms=ms;
    if(ms>l->tcp_max_ms)l->tcp_max_ms=ms;
    uint32_t q=ms*256u;
    l->tcp_avg_q8=l->tcp_roundtrips?(l->tcp_avg_q8*7u+q)/8u:q;
    ++l->tcp_roundtrips;
}
static inline bool prb_receive(prb_link_t *l,uint8_t b,uint32_t now){
    prb_stream_frame_t stream={0};prb_frame_t f;prb_status_t s;
    uint32_t crc=l->parser.crc_errors,fmt=l->parser.format_errors,gap=l->parser.gap_resets;
    bool valid=prb_stream_feed(&l->parser,b,now,&stream);
    l->frame_crc_errors+=l->parser.crc_errors-crc;
    l->frame_format_errors+=l->parser.format_errors-fmt;
    l->frame_gap_resets+=l->parser.gap_resets-gap;
    if(!valid)return false;
    /* Unsolicited snapshots have a distinct opcode, never complete or
       replace the solicited command mailbox, including at sequence wrap. */
    if(!stream.bulk&&stream.op==PRX_MODEM_EVENT&&stream.seq==0&&stream.len==PRX_MODEM_EVENT_SIZE){
        if(!l->modem||!l->online||l->sleeping||l->closing||prb_baud_busy(l))return false;
        uint8_t flags=stream.data[PRB_DETAIL_SIZE];
        if(flags&~(PRX_MODEM_TCP_READY|PRX_MODEM_LAN_WANTED))return false;
        f=(prb_frame_t){.op=PRB_DETAIL|0x80u,.len=PRB_DETAIL_SIZE};
        memcpy(f.data,stream.data,PRB_DETAIL_SIZE);
        prb_detail_t d;
        if(!prb_status_decode(&s,&f)||!prb_detail_decode(&d,f.data))return false;
        s.result=l->remote.result; /* only correlated replies report command results */
        l->remote=s;l->detail=d;
        if(s.wifi!=PRB_CONNECTED){l->detail.lan_seconds=0;memset(l->detail.ip,0,4);}
        l->modem_tcp_hint=(flags&PRX_MODEM_TCP_READY)!=0;
        l->modem_lan_wanted=(flags&PRX_MODEM_LAN_WANTED)!=0;
        l->modem_events++;
        return true;
    }
    if(!l->pending||stream.seq!=l->seq||stream.op!=(uint8_t)(l->op|0x80u)||stream.bulk!=l->bulk_pending)return false;
    if(stream.bulk){
        if(l->op!=PRB_TCP_IO||stream.len<PRB_STATUS_SIZE+PRB_BULK_HEAD||
           stream.len>PRB_BULK_PAYLOAD)return false;
        const uint8_t *d=stream.data+PRB_STATUS_SIZE;
        uint16_t request_n=prb_u16(l->tx+5),accepted=prb_u16(d+3);
        if(request_n<PRB_TCP_HEAD||accepted>request_n-PRB_TCP_HEAD||
           (d[2]&~(PRB_TCP_FIN|PRB_TCP_WRITABLE|PRB_BULK_CLOSE_ACK|PRB_BULK_GONE)))return false;
        if((d[2]&PRB_BULK_CLOSE_ACK)&&(!(l->tx[9]&PRB_TCP_CLOSE)||accepted!=request_n-PRB_TCP_HEAD||
           prb_u16(d)!=prb_u16(l->tx+7)))return false;
        if(stream.data[0]==PRB_BUSY&&accepted)return false;
        f.seq=stream.seq;f.op=stream.op;f.len=PRB_STATUS_SIZE;memcpy(f.data,stream.data,f.len);
        if(!prb_status_decode(&s,&f))return false;
        l->tcp_reply_len=stream.len;memcpy(l->tcp_reply,stream.data,stream.len);
        l->tcp_reply_bulk=true;l->tcp_reply_ready=true;l->bulk_replies++;prb_tcp_timing(l,now);
        s.uart_wakes=l->remote.uart_wakes;s.timer_wakes=l->remote.timer_wakes;s.last_wake=l->remote.last_wake;
        s.result=l->remote.result;s.error=l->remote.error;
        bool changed=s.wifi!=l->remote.wifi||s.ble!=l->remote.ble||s.power!=l->remote.power||s.rgb!=l->remote.rgb;
        l->remote=s;if(s.wifi!=PRB_CONNECTED){l->detail.lan_seconds=0;memset(l->detail.ip,0,4);}
        l->valid_replies++;l->online=true;l->pending=false;l->bulk_pending=false;l->timed_out=false;l->tx_n=l->tx_pos=0;return changed;
    }
    f.seq=stream.seq;f.op=stream.op;f.len=(uint8_t)stream.len;
    if(f.len)memcpy(f.data,stream.data,f.len);
    if(!prb_status_decode(&s,&f))return false;
    if(l->op==PRB_EXT){
        uint8_t sub=l->tx[6];
        if(f.len>PRB_STATUS_SIZE&&f.data[14]!=sub)return false;
        if(sub==PRX_INFO){
            if(s.result==PRB_UNSUPPORTED||(s.result==PRB_BAD_LENGTH&&f.len==14)){l->ext_checked=true;l->ext_v1=false;}
            else if(s.result==PRB_OK){
                if(f.len!=33)return false;
                l->ext_major=f.data[15];l->ext_minor=f.data[16];l->ext_features=prb_u32(f.data+17);
                l->ext_checked=true;l->ext_v1=l->ext_major==PRX_ABI_MAJOR;
            }
        }else if(sub==PRX_BLE_BONDS&&s.result==PRB_OK){
            if(f.len<16||f.data[15]>PRB_PEER_LIMIT||f.len!=16u+7u*f.data[15])return false;
            for(unsigned i=0;i<f.data[15];i++)if(f.data[16+7*i]>3)return false;
            l->bond_count=f.data[15];
            for(unsigned i=0;i<l->bond_count;i++){l->bonds[i].type=f.data[16+7*i];memcpy(l->bonds[i].addr,f.data+17+7*i,6);}
            l->bond_valid=true;
        }
    }
    if(l->op==PRB_DETAIL){if(!prb_detail_decode(&l->detail,f.data))return false;if(!(s.caps&PRB_CAP_TCP))l->detail.lan_seconds=0;}
    if(l->op==PRB_BLE_PEER&&s.result==PRB_OK&&f.len==56&&l->tx[6]==l->peer_loaded&&l->peer_loaded<PRB_PEER_LIMIT){if(prb_peer_decode(&l->peers[l->peer_loaded],f.data+14))l->peer_loaded++;}
    if(f.op!=(PRB_INFO|0x80u)&&f.op!=(PRB_DETAIL|0x80u)){
        s.uart_wakes=l->remote.uart_wakes;s.timer_wakes=l->remote.timer_wakes;s.last_wake=l->remote.last_wake;
    }
    if(prb_baud_busy(l)){
        l->baud_reply_seq=f.seq;l->baud_reply_op=l->op;
        l->baud_reply_len=(uint8_t)(f.len<=sizeof l->baud_reply?f.len:0);
        if(l->baud_reply_len)memcpy(l->baud_reply,f.data,l->baud_reply_len);
    }else if(l->op!=PRB_STATUS&&l->op!=PRB_INFO&&l->op!=PRB_DETAIL&&l->op!=PRB_BLE_PEER&&l->op!=PRB_TCP_IO){
        l->reply_seq=f.seq;l->reply_op=l->op;l->reply_len=f.len;memcpy(l->reply_data,f.data,f.len);
    }
    bool tcp=l->op==PRB_TCP_IO;
    if(tcp){prb_tcp_timing(l,now);l->tcp_reply_bulk=false;l->tcp_reply_len=f.len;memcpy(l->tcp_reply,f.data,f.len);l->tcp_reply_ready=true;s.result=l->remote.result;s.error=l->remote.error;}
    bool radio_changed=s.wifi!=l->remote.wifi||s.ble!=l->remote.ble||s.power!=l->remote.power||s.rgb!=l->remote.rgb;
    memset(l->tx,0,sizeof l->tx);
    l->valid_replies++;l->remote=s;if(s.wifi!=PRB_CONNECTED){l->detail.lan_seconds=0;memset(l->detail.ip,0,4);}l->online=true;l->pending=false;l->timed_out=false;l->wake_phase=0;
    l->sleeping=s.result==PRB_OK&&s.power==PRB_LIGHT_SLEEP;
    /* Power-off tears down the ESP's negotiated attachment. A fresh
       activation can attach again on the same physical UART. */
    if(s.power!=PRB_ACTIVE&&s.result==PRB_OK){
        l->modem=false;l->modem_attempted=false;l->modem_tcp_hint=false;l->modem_lan_wanted=false;l->hid_session=false;
    }
    if(l->sleeping)l->sleep_ack=now;
    return !tcp||radio_changed;
}
static inline bool prb_expire(prb_link_t *l,uint32_t now){
    if(!l->pending||(uint32_t)(now-l->requested)<6000u)return false;
    memset(l->tx,0,sizeof l->tx);l->pending=false;l->online=false;l->timed_out=true;l->tx_n=l->tx_pos=l->wake_phase=0;
    l->queued_op=0;l->local_notice=2;l->hid_session=false;l->tcp_reply_ready=false;l->bulk_pending=false;++l->link_timeouts;
    return true;
}
/* A bounded one-command local queue. No replay of uncertain writes. */
static inline bool prb_local_queue(prb_link_t *l,uint8_t op,uint8_t value,uint8_t len){
    if(!l->enabled||l->closing||l->close_requested||l->queued_op||!op||len>1||
       (l->sleeping&&op!=PRB_HELLO)){
        l->local_notice=1;return false;
    }
    l->queued_op=op;l->queued_value=value;l->queued_data[0]=value;l->queued_len=len;l->local_notice=0;
    return true;
}
static inline bool prb_local_data(prb_link_t *l,uint8_t op,const uint8_t *p,uint8_t n){
    if(n>sizeof l->queued_data||!prb_local_queue(l,op,0,0))return false;
    l->queued_len=n;if(n)memcpy(l->queued_data,p,n);return true;
}
static inline bool prb_local_service(prb_link_t *l,uint32_t now){
    if(!l->queued_op||l->pending||prb_baud_busy(l)||l->closing||l->close_requested)return false;
    if(l->queued_op!=PRB_HELLO&&(!l->online||l->sleeping)){
        l->queued_op=0;l->local_notice=2;return true;
    }
    uint8_t op=l->queued_op,n=l->queued_len;
    l->queued_op=0;l->local_notice=0;
    if(!prb_request(l,op,n?l->queued_data:NULL,n,now)){l->local_notice=2;}
    return true;
}
static inline bool prb_poll(prb_link_t *l,uint32_t now){
    uint32_t since=l->modem?l->detail_polled:((l->remote.caps&PRB_CAP_TCP)&&l->detail.lan_seconds?l->detail_polled:l->polled);
    uint32_t period=l->modem&&l->online?PRX_MODEM_HEALTH_MS:1000u;
    if(!l->enabled||l->pending||prb_baud_busy(l)||l->sleeping||l->queued_op||l->close_requested||(uint32_t)(now-since)<period)return false;
    return prb_request(l,!l->online?PRB_HELLO:(l->remote.caps&PRB_CAP_MENUS)?PRB_DETAIL:(l->remote.caps&PRB_CAP_LIGHT_SLEEP)?PRB_INFO:PRB_STATUS,NULL,0,now);
}
#endif
