#ifndef PR_BRIDGE_V1_H
#define PR_BRIDGE_V1_H
#include "bridge_protocol.h"
/* Legacy opcodes 1..23 and framing are frozen. Extension 24 carries one
 * subcommand byte and a bounded payload. Replies: base status, subcommand,
 * result data. All integer fields little-endian unless noted. */
#define PRX_ABI_MAJOR 1u
#define PRX_ABI_MINOR 4u
#define PRX_REPLY_MAX (PRB_MAX_PAYLOAD-PRB_STATUS_SIZE-1u)
#define PRX_NET_SLOTS 4u
#define PRX_NET_BLOCK 1536u
#define PRX_EVENT_DATA 104u
#define PRX_EVENT_COUNT 16u
#define PRX_GATT_SERVICES 4u
#define PRX_GATT_CHARS 12u
#define PRX_GATT_VALUE 128u
enum {
 PRX_INFO=1,PRX_DIAG=2,PRX_CLOCK=3,PRX_UART=4,PRX_WIFI_INFO=5,
 PRX_DNS_START=10,PRX_DNS_RESULT=11,
 PRX_TCP_CONNECT=16,PRX_TCP_LISTEN=17,PRX_TCP_ACCEPT=18,PRX_UDP_BIND=19,
 PRX_NET_STATUS=20,PRX_NET_WRITE=21,PRX_NET_READ=22,PRX_NET_CONSUME=23,PRX_NET_CLOSE=24,
 PRX_UDP_BEGIN=25,PRX_UDP_PART=26,PRX_UDP_COMMIT=27,PRX_UDP_GROUP=28,
 PRX_TLS_CONNECT=29,PRX_CA_BEGIN=30,PRX_CA_PART=31,PRX_CA_COMMIT=32,PRX_CA_CLEAR=33,PRX_NET_OPTION=34,
 PRX_BLE_START=40,PRX_BLE_SECURITY=41,PRX_BLE_ADV_DATA=42,PRX_BLE_SCAN_RAW=43,
 PRX_BLE_LINK=44,PRX_BLE_DISCONNECT=45,PRX_BLE_BONDS=46,PRX_BLE_FORGET=47,
 PRX_GATT_DISC=48,PRX_GATT_READ=49,PRX_GATT_WRITE=50,PRX_GATT_SUBSCRIBE=51,
 PRX_BLE_EVENT=52,PRX_SERVER_CLEAR=56,PRX_SERVER_SERVICE=57,PRX_SERVER_CHAR=58,
 PRX_SERVER_VALUE=59,PRX_SERVER_NOTIFY=60,PRX_HID_ENABLE=61,PRX_HID_REPORT=62,
 PRX_BLE_ADV_START=63,PRX_BLE_MTU=64,PRX_BLE_RECONNECT=65,
 PRX_MODEM_ATTACH=66,PRX_MODEM_LAN=67,PRX_MODEM_BLE_TARGET=68,PRX_MODEM_BLE_WRITE=69,
 PRX_HID_TX_START=70,PRX_HID_TX_STATUS=71,PRX_HID_TX_CANCEL=72,PRX_HID_BATTERY=73,
 PRX_MQTT_BEGIN=74,PRX_MQTT_PART=75,PRX_MQTT_COMMIT=76,PRX_MQTT_STATUS=77,
 PRX_MQTT_CANCEL=78,PRX_MQTT_BROKER_INFO=79,PRX_MQTT_BROKER_CLEAR=80
};
enum {PRX_F_TCP=1u,PRX_F_UDP=2u,PRX_F_MULTICAST=4u,PRX_F_DNS=8u,
 PRX_F_TLS=16u,PRX_F_GATT_CLIENT=32u,PRX_F_GATT_SERVER=64u,PRX_F_HID=128u,
 PRX_F_BONDS=256u,PRX_F_BAUD=512u,PRX_F_RAW_ADV=1024u,PRX_F_MODEM=4096u,PRX_F_HID_TX=8192u,PRX_F_MQTT=16384u};
/* HID transaction extension: START token LE32, battery 0..100/255,
 * identity (type + 6 bytes), optional selector and report (PDP route).
 * Seven identity bytes alone means prepare-only (never sends input).
 * STATUS/CANCEL token LE32. START/STATUS/CANCEL response: token LE32,
 * state, reason. OK means notification submitted, not host application ACK. */
enum {PRX_HID_PENDING=1,PRX_HID_SENT=2,PRX_HID_FAILED=3,PRX_HID_CANCELED=4,PRX_HID_PREPARED=5};
enum {PRX_HID_ERR_NONE,PRX_HID_ERR_TIMEOUT,PRX_HID_ERR_BOND,PRX_HID_ERR_LINK,
 PRX_HID_ERR_NOTIFY,PRX_HID_ERR_RELEASE,PRX_HID_ERR_CANCELED};
#define PRX_HID_TX_REPLY 6u
#define PRX_HID_TX_LIMIT_MS 12000u
#define PRX_HID_PREPARE_LIMIT_MS 5000u
/* Modem mode is explicitly negotiated. No changes to legacy PRB replies.
 * Event: full PRB_DETAIL snapshot + flags; never an ACK to a command.
 * Persistent listener uses a sentinel instead of a renewable lease. */
#define PRX_MODEM_EVENT (25u|0x80u)
#define PRX_MODEM_EVENT_SIZE (PRB_DETAIL_SIZE+1u)
#define PRX_MODEM_PERSIST 65535u
#define PRX_MODEM_TCP_READY 1u
#define PRX_MODEM_LAN_WANTED 2u
#define PRX_MODEM_HEALTH_MS 10000u
#define PRX_MODEM_HOST_LOST_MS 120000u
enum {PRX_TCP=1,PRX_LISTENER=2,PRX_UDP=3,PRX_TLS=4};
enum {PRX_NET_CONNECTING=1,PRX_NET_READY=2,PRX_NET_EOF=3,PRX_NET_ERROR=4,PRX_NET_HANDSHAKE=5};
enum {PRX_E_SERVICE=1,PRX_E_CHAR=2,PRX_E_DESCRIPTOR=3,PRX_E_READ=4,PRX_E_DONE=5,
 PRX_E_NOTIFY=6,PRX_E_SERVER_WRITE=7,PRX_E_SUBSCRIBE=8,PRX_E_SCAN=9,PRX_E_MTU=10};
enum {PRX_BLE_READ=1,PRX_BLE_WRITE=2,PRX_BLE_WRITE_NR=4,PRX_BLE_NOTIFY=8,
 PRX_BLE_INDICATE=16,PRX_BLE_ENCRYPT=32};
typedef struct {uint16_t id;uint8_t len;uint8_t bytes[PRX_EVENT_DATA];} prx_event_t;
typedef struct {uint8_t head,count;uint16_t serial;uint32_t lost;prx_event_t e[PRX_EVENT_COUNT];} prx_events_t;
/* Caller serializes producer/consumer (ESP portMUX); allocation-free. */
static inline bool prx_event_push(prx_events_t *q,const uint8_t *p,uint8_t n){
 if(n>PRX_EVENT_DATA||q->count==PRX_EVENT_COUNT){if(q->lost!=UINT32_MAX)q->lost++;return false;}
 unsigned i=(q->head+q->count)%PRX_EVENT_COUNT;q->e[i].len=n;if(++q->serial==0)++q->serial;q->e[i].id=q->serial;
 if(n)memcpy(q->e[i].bytes,p,n);
 q->count++;return true;
}
static inline uint8_t prx_event_peek(const prx_events_t *q,uint8_t *p){
 if(!q->count)return 0;
 const prx_event_t *e=&q->e[q->head];memcpy(p,e->bytes,e->len);return e->len;
}
static inline bool prx_event_pop(prx_events_t *q){
 if(!q->count)return false;
 q->head=(uint8_t)((q->head+1)%PRX_EVENT_COUNT);q->count--;return true;
}
static inline bool prx_extent(uint16_t offset,uint16_t n,uint16_t capacity){
 return offset<=capacity&&n<=capacity-offset;
}
#endif
