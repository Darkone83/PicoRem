#ifndef PR_BLE_V1_H
#define PR_BLE_V1_H
/* NimBLE adapter. Single connection by design, supports central OR peripheral.
 * GATT application payloads and service configuration are owned by RP2040.
 * All callbacks publish bounded, acknowledged events; never use UART in host task. */
#include "bridge_v1.h"
#include "ble_session_policy.h"
#include "host/ble_store.h"
#include "host/ble_att.h"
#include "host/ble_uuid.h"
#include "os/os_mbuf.h"
static portMUX_TYPE prx_ble_mux=portMUX_INITIALIZER_UNLOCKED;
static prx_events_t prx_ble_events;
static atomic_bool prx_gatt_busy,prx_raw_scan;
static uint8_t prx_gatt_tag;
static bool prx_ble_mitm=true,prx_ble_bond=true;
static uint8_t prx_adv[31],prx_scan_rsp[31],prx_adv_n,prx_rsp_n;static bool prx_adv_custom;
typedef struct {
 ble_uuid_any_t uuid;
 uint8_t service,props,n,value[PRX_GATT_VALUE];
 uint16_t handle;uint8_t subscribed;
} prx_chr_t;
static ble_uuid_any_t prx_svc_uuid[PRX_GATT_SERVICES];
static uint8_t prx_svc_n,prx_chr_n;
static prx_chr_t prx_chars[PRX_GATT_CHARS];
static struct ble_gatt_svc_def prx_defs[PRX_GATT_SERVICES+4];
static struct ble_gatt_chr_def prx_chr_defs[PRX_GATT_SERVICES][PRX_GATT_CHARS+1];
static bool prx_hid_enabled,prx_hid_configured;
static const ble_uuid16_t prx_hid_uuid=BLE_UUID16_INIT(0x1812);
static uint16_t prx_hid_handles[3];static uint8_t prx_hid_sub[2],prx_hid_kbd[8],prx_hid_consumer[2],prx_hid_leds,prx_hid_suspend;
/* Main task submits reports; GAP callbacks may invalidate the session. */
static pr_hid_guard_t prx_hid_guard[2];
static bool prx_hid_neutral[2];
static uint32_t prx_hid_generation;
/* Caller holds prx_ble_mux. Never retain a held report across unsubscribe
 * or host suspend; send neutral before accepting more controls on resume. */
static void prx_hid_mark_neutral(unsigned i){
 if(prx_hid_guard[i].held||prx_hid_neutral[i])prx_hid_neutral[i]=true;
 memset(i?prx_hid_consumer:prx_hid_kbd,0,pr_hid_report_size(i));
 prx_hid_guard[i]=(pr_hid_guard_t){0};
}
static const uint8_t prx_hid_map[]={
 /* report 1: 8-byte keyboard + one-byte LED output; report 2: consumer usage */
 0x05,0x01,0x09,0x06,0xa1,0x01,0x85,0x01,0x05,0x07,0x19,0xe0,0x29,0xe7,
 0x15,0x00,0x25,0x01,0x75,0x01,0x95,0x08,0x81,0x02,0x95,0x01,0x75,0x08,0x81,0x01,
 0x95,0x06,0x75,0x08,0x15,0x00,0x25,0x65,0x19,0x00,0x29,0x65,0x81,0x00,
 0x05,0x08,0x19,0x01,0x29,0x05,0x95,0x05,0x75,0x01,0x91,0x02,0x95,0x01,0x75,0x03,0x91,0x01,0xc0,
 0x05,0x0c,0x09,0x01,0xa1,0x01,0x85,0x02,0x15,0x00,0x26,0xff,0x03,0x19,0x00,0x2a,0xff,0x03,
 0x75,0x10,0x95,0x01,0x81,0x00,0xc0
};
static void prx_emit(const uint8_t *p,uint8_t n){
 portENTER_CRITICAL(&prx_ble_mux);(void)prx_event_push(&prx_ble_events,p,n);portEXIT_CRITICAL(&prx_ble_mux);
}
static void prx_emit_done(int status){
 uint8_t e[4]={PRX_E_DONE,prx_gatt_tag};prb_put16(e+2,(uint16_t)(status==BLE_HS_EDONE?0:status));prx_emit(e,sizeof e);
 atomic_store(&prx_gatt_busy,false);
}
static uint8_t prx_uuid_put(uint8_t *out,const ble_uuid_t *u){
 if(u->type==BLE_UUID_TYPE_16){out[0]=2;prb_put16(out+1,((const ble_uuid16_t *)u)->value);return 3;}
 if(u->type==BLE_UUID_TYPE_32){out[0]=4;prb_put32(out+1,((const ble_uuid32_t *)u)->value);return 5;}
 if(u->type==BLE_UUID_TYPE_128){out[0]=16;memcpy(out+1,((const ble_uuid128_t *)u)->value,16);return 17;}
 out[0]=0;return 1;
}
static bool prx_uuid_read(ble_uuid_any_t *u,const uint8_t *p,uint8_t n){
 memset(u,0,sizeof *u);
 if(n==2){u->u16.u.type=BLE_UUID_TYPE_16;u->u16.value=prb_u16(p);return true;}
 if(n==4){u->u32.u.type=BLE_UUID_TYPE_32;u->u32.value=prb_u32(p);return true;}
 if(n==16){u->u128.u.type=BLE_UUID_TYPE_128;memcpy(u->u128.value,p,16);return true;}
 return false;
}
static int prx_svc_cb(uint16_t h,const struct ble_gatt_error *err,const struct ble_gatt_svc *svc,void *arg){
 (void)h;(void)arg;
 if(err->status||!svc){prx_emit_done(err->status);return 0;}
 uint8_t e[24]={PRX_E_SERVICE,prx_gatt_tag};prb_put16(e+2,svc->start_handle);prb_put16(e+4,svc->end_handle);
 uint8_t n=prx_uuid_put(e+6,&svc->uuid.u);prx_emit(e,(uint8_t)(6+n));return 0;
}
static int prx_chr_cb(uint16_t h,const struct ble_gatt_error *err,const struct ble_gatt_chr *chr,void *arg){
 (void)h;(void)arg;
 if(err->status||!chr){prx_emit_done(err->status);return 0;}
 uint8_t e[25]={PRX_E_CHAR,prx_gatt_tag};prb_put16(e+2,chr->def_handle);prb_put16(e+4,chr->val_handle);e[6]=chr->properties;
 uint8_t n=prx_uuid_put(e+7,&chr->uuid.u);prx_emit(e,(uint8_t)(7+n));return 0;
}
static int prx_dsc_cb(uint16_t h,const struct ble_gatt_error *err,uint16_t chr,const struct ble_gatt_dsc *dsc,void *arg){
 (void)h;(void)arg;
 if(err->status||!dsc){prx_emit_done(err->status);return 0;}
 uint8_t e[24]={PRX_E_DESCRIPTOR,prx_gatt_tag};prb_put16(e+2,chr);prb_put16(e+4,dsc->handle);
 uint8_t n=prx_uuid_put(e+6,&dsc->uuid.u);prx_emit(e,(uint8_t)(6+n));return 0;
}
static void prx_mbuf_event(uint8_t kind,uint8_t tag,uint16_t handle,struct os_mbuf *om){
 uint16_t total=om?OS_MBUF_PKTLEN(om):0,off=0;
 do{
  uint8_t e[PRX_EVENT_DATA]={kind,tag};prb_put16(e+2,handle);prb_put16(e+4,total);prb_put16(e+6,off);
  uint16_t n=total-off;if(n>sizeof e-8)n=sizeof e-8;
  if(n&&os_mbuf_copydata(om,off,n,e+8))return;
  prx_emit(e,(uint8_t)(8+n));off=(uint16_t)(off+n);
 }while(off<total);
}
static int prx_read_cb(uint16_t h,const struct ble_gatt_error *err,struct ble_gatt_attr *attr,void *arg){
 (void)h;(void)arg;
 if(!err->status&&attr)prx_mbuf_event(PRX_E_READ,prx_gatt_tag,attr->handle,attr->om);
 prx_emit_done(err->status);return 0;
}
static int prx_write_cb(uint16_t h,const struct ble_gatt_error *err,struct ble_gatt_attr *attr,void *arg){
 (void)h;(void)attr;(void)arg;prx_emit_done(err->status);return 0;
}
static int prx_mtu_cb(uint16_t h,const struct ble_gatt_error *err,uint16_t mtu,void *arg){
 (void)h;(void)arg;
 if(!err->status){uint8_t e[4]={PRX_E_MTU,prx_gatt_tag};prb_put16(e+2,mtu);prx_emit(e,sizeof e);}
 prx_emit_done(err->status);return 0;
}
static void prx_ble_notify_rx(struct ble_gap_event *ev){prx_mbuf_event(PRX_E_NOTIFY,ev->notify_rx.indication?1:0,ev->notify_rx.attr_handle,ev->notify_rx.om);}
static void prx_ble_scan_ev(struct ble_gap_event *ev){
 if(!atomic_load(&prx_raw_scan))return;
 uint8_t e[PRX_EVENT_DATA]={PRX_E_SCAN,ev->disc.event_type,ev->disc.addr.type};
 memcpy(e+3,ev->disc.addr.val,6);e[9]=(uint8_t)ev->disc.rssi;
 uint8_t n=ev->disc.length_data>sizeof e-11?sizeof e-11:ev->disc.length_data;e[10]=ev->disc.length_data;
 if(n)memcpy(e+11,ev->disc.data,n);
 prx_emit(e,(uint8_t)(11+n));
}
static void prx_ble_subscribe(struct ble_gap_event *ev){
 uint16_t h=ev->subscribe.attr_handle;uint8_t flags=(ev->subscribe.cur_notify?1u:0u)|(ev->subscribe.cur_indicate?2u:0u);
 portENTER_CRITICAL(&prx_ble_mux);
 for(unsigned i=0;i<prx_chr_n;i++)if(prx_chars[i].handle==h)prx_chars[i].subscribed=flags;
 for(unsigned i=0;i<2;i++)if(prx_hid_handles[i]==h){
  prx_hid_sub[i]=flags;if(!(flags&1u))prx_hid_mark_neutral(i);
 }
 portEXIT_CRITICAL(&prx_ble_mux);
 uint8_t e[4]={PRX_E_SUBSCRIBE,flags};prb_put16(e+2,h);prx_emit(e,sizeof e);
}
static void prx_ble_session_end(void){
 atomic_store(&prx_gatt_busy,false);
 portENTER_CRITICAL(&prx_ble_mux);
 for(unsigned i=0;i<prx_chr_n;i++)prx_chars[i].subscribed=0;
 memset(prx_hid_sub,0,sizeof prx_hid_sub);memset(prx_hid_kbd,0,sizeof prx_hid_kbd);memset(prx_hid_consumer,0,sizeof prx_hid_consumer);prx_hid_suspend=0;prx_hid_leds=0;
 memset(prx_hid_guard,0,sizeof prx_hid_guard);memset(prx_hid_neutral,0,sizeof prx_hid_neutral);++prx_hid_generation;
 portEXIT_CRITICAL(&prx_ble_mux);
}
static int prx_generic_access(uint16_t conn,uint16_t handle,struct ble_gatt_access_ctxt *ctxt,void *arg){
 (void)conn;prx_chr_t *c=arg;uint8_t buf[PRX_GATT_VALUE];uint16_t n;
 if(ctxt->op==BLE_GATT_ACCESS_OP_READ_CHR){
  portENTER_CRITICAL(&prx_ble_mux);n=c->n;memcpy(buf,c->value,n);portEXIT_CRITICAL(&prx_ble_mux);
  return os_mbuf_append(ctxt->om,buf,n)?BLE_ATT_ERR_INSUFFICIENT_RES:0;
 }
 if(ctxt->op!=BLE_GATT_ACCESS_OP_WRITE_CHR)return BLE_ATT_ERR_UNLIKELY;
 n=OS_MBUF_PKTLEN(ctxt->om);if(n>sizeof buf)return BLE_ATT_ERR_INVALID_ATTR_VALUE_LEN;
 if(n&&os_mbuf_copydata(ctxt->om,0,n,buf))return BLE_ATT_ERR_UNLIKELY;
 /* Require enough event space before accepting a write; no silent loss. */
 uint16_t needed=(n+PRX_EVENT_DATA-9)/(PRX_EVENT_DATA-8);if(!needed)needed=1;
 portENTER_CRITICAL(&prx_ble_mux);bool ok=needed<=PRX_EVENT_COUNT-prx_ble_events.count;
 if(ok){
  uint16_t off=0;
  do{
   uint8_t e[PRX_EVENT_DATA]={PRX_E_SERVER_WRITE,(uint8_t)(c-prx_chars)};
   prb_put16(e+2,handle);prb_put16(e+4,n);prb_put16(e+6,off);
   unsigned k=n-off;if(k>sizeof e-8)k=sizeof e-8;
   if(k)memcpy(e+8,buf+off,k);
   (void)prx_event_push(&prx_ble_events,e,(uint8_t)(8+k));off=(uint16_t)(off+k);
  }while(off<n);
  c->n=(uint8_t)n;memcpy(c->value,buf,n);
 }else if(prx_ble_events.lost!=UINT32_MAX)prx_ble_events.lost++;
 portEXIT_CRITICAL(&prx_ble_mux);
 return ok?0:BLE_ATT_ERR_INSUFFICIENT_RES;
}
enum {HID_INFO=1,HID_MAP=2,HID_CONTROL=3,HID_KBD=4,HID_CONSUMER=5,HID_OUTPUT=6,HID_REF_KBD=7,HID_REF_CONSUMER=8,HID_REF_OUTPUT=9};
static int prx_hid_access(uint16_t conn,uint16_t handle,struct ble_gatt_access_ctxt *ctxt,void *arg){
 (void)conn;unsigned kind=(unsigned)(uintptr_t)arg;
 const uint8_t info[]={0x11,0x01,0,0x00};uint8_t buf[8]={0};const uint8_t *p=buf;uint16_t n=0;
 if(ctxt->op==BLE_GATT_ACCESS_OP_WRITE_CHR){
  if((kind!=HID_CONTROL&&kind!=HID_OUTPUT)||OS_MBUF_PKTLEN(ctxt->om)!=1)return BLE_ATT_ERR_INVALID_ATTR_VALUE_LEN;
  if(os_mbuf_copydata(ctxt->om,0,1,buf))return BLE_ATT_ERR_UNLIKELY;
  if(kind==HID_CONTROL&&buf[0]>1)return BLE_ATT_ERR_INVALID_ATTR_VALUE_LEN;
  uint8_t e[9]={PRX_E_SERVER_WRITE,(uint8_t)(0xf0u+kind)};prb_put16(e+2,handle);prb_put16(e+4,1);e[8]=buf[0];
  /* HID control and LED state are handled locally. A full diagnostic
   * event queue must not reject host suspend/resume or keyboard LEDs. */
  portENTER_CRITICAL(&prx_ble_mux);(void)prx_event_push(&prx_ble_events,e,sizeof e);
  if(kind==HID_CONTROL){prx_hid_suspend=(uint8_t)!buf[0];if(prx_hid_suspend){prx_hid_mark_neutral(0);prx_hid_mark_neutral(1);}}
  else prx_hid_leds=buf[0];
  portEXIT_CRITICAL(&prx_ble_mux);return 0;
 }
 if(ctxt->op!=BLE_GATT_ACCESS_OP_READ_CHR&&ctxt->op!=BLE_GATT_ACCESS_OP_READ_DSC)return BLE_ATT_ERR_UNLIKELY;
 portENTER_CRITICAL(&prx_ble_mux);
 switch(kind){
 case HID_INFO:p=info;n=sizeof info;break;
 case HID_MAP:p=prx_hid_map;n=sizeof prx_hid_map;break;
 case HID_KBD:memcpy(buf,prx_hid_kbd,8);n=8;break;
 case HID_CONSUMER:memcpy(buf,prx_hid_consumer,2);n=2;break;
 case HID_OUTPUT:buf[0]=prx_hid_leds;n=1;break;
 case HID_REF_KBD:buf[0]=1;buf[1]=1;n=2;break;
 case HID_REF_CONSUMER:buf[0]=2;buf[1]=1;n=2;break;
 case HID_REF_OUTPUT:buf[0]=1;buf[1]=2;n=2;break;
 default:break;
 }
 portEXIT_CRITICAL(&prx_ble_mux);return n?(os_mbuf_append(ctxt->om,p,n)?BLE_ATT_ERR_INSUFFICIENT_RES:0):BLE_ATT_ERR_UNLIKELY;
}
#define PRX_HID_DSC(kind) { .uuid=BLE_UUID16_DECLARE(0x2908),.att_flags=BLE_ATT_F_READ|BLE_ATT_F_READ_ENC,.access_cb=prx_hid_access,.arg=(void *)(uintptr_t)(kind) },{0}
static const struct ble_gatt_dsc_def prx_kbd_dsc[]={PRX_HID_DSC(HID_REF_KBD)};
static const struct ble_gatt_dsc_def prx_consumer_dsc[]={PRX_HID_DSC(HID_REF_CONSUMER)};
static const struct ble_gatt_dsc_def prx_output_dsc[]={PRX_HID_DSC(HID_REF_OUTPUT)};
#define PRX_HID_CHR(uuid16,prop,kind) .uuid=BLE_UUID16_DECLARE(uuid16),.flags=(prop),.access_cb=prx_hid_access,.arg=(void *)(uintptr_t)(kind)
static const struct ble_gatt_chr_def prx_hid_defs[]={
 {PRX_HID_CHR(0x2a4a,BLE_GATT_CHR_F_READ,HID_INFO)},
 {PRX_HID_CHR(0x2a4b,BLE_GATT_CHR_F_READ|BLE_GATT_CHR_F_READ_ENC,HID_MAP)},
 {PRX_HID_CHR(0x2a4c,BLE_GATT_CHR_F_WRITE_NO_RSP|BLE_GATT_CHR_F_WRITE_ENC,HID_CONTROL)},
 {PRX_HID_CHR(0x2a4d,BLE_GATT_CHR_F_READ|BLE_GATT_CHR_F_NOTIFY|BLE_GATT_CHR_F_READ_ENC,HID_KBD),.val_handle=&prx_hid_handles[0],.descriptors=prx_kbd_dsc},
 {PRX_HID_CHR(0x2a4d,BLE_GATT_CHR_F_READ|BLE_GATT_CHR_F_NOTIFY|BLE_GATT_CHR_F_READ_ENC,HID_CONSUMER),.val_handle=&prx_hid_handles[1],.descriptors=prx_consumer_dsc},
 {PRX_HID_CHR(0x2a4d,BLE_GATT_CHR_F_READ|BLE_GATT_CHR_F_WRITE|BLE_GATT_CHR_F_WRITE_NO_RSP|BLE_GATT_CHR_F_READ_ENC|BLE_GATT_CHR_F_WRITE_ENC,HID_OUTPUT),.val_handle=&prx_hid_handles[2],.descriptors=prx_output_dsc},
 {0}
};
/* Optional supporting services are appended AFTER the existing HID
 * definition to preserve its report map and attribute ordering. No
 * fabricated VID/PID or battery value. Battery is supplied by RP2040. */
static atomic_uchar prx_hid_battery=255;
static uint16_t prx_battery_handle;
static void prx_hid_battery_set(uint8_t level){atomic_store(&prx_hid_battery,level);}
static int prx_hid_support_read(uint16_t conn,uint16_t handle,struct ble_gatt_access_ctxt *ctxt,void*arg){
 (void)conn;(void)handle;
 if(ctxt->op!=BLE_GATT_ACCESS_OP_READ_CHR)return BLE_ATT_ERR_UNLIKELY;
 unsigned field=(unsigned)(uintptr_t)arg;
 if(field==0){
  uint8_t level=atomic_load(&prx_hid_battery);
  if(level>100)return BLE_ATT_ERR_UNLIKELY;
  return os_mbuf_append(ctxt->om,&level,1)?BLE_ATT_ERR_INSUFFICIENT_RES:0;
 }
 const char*value=field==1?"PicoRem":field==2?"PicoRem RP2040":"Modem 1.6";
 return os_mbuf_append(ctxt->om,value,strlen(value))?BLE_ATT_ERR_INSUFFICIENT_RES:0;
}
static const ble_uuid16_t prx_bas_uuid=BLE_UUID16_INIT(0x180f),prx_dis_uuid=BLE_UUID16_INIT(0x180a);
static const struct ble_gatt_chr_def prx_bas_defs[]={
 {.uuid=BLE_UUID16_DECLARE(0x2a19),.flags=BLE_GATT_CHR_F_READ|BLE_GATT_CHR_F_NOTIFY,.access_cb=prx_hid_support_read,.val_handle=&prx_battery_handle},
 {0}
};
static const struct ble_gatt_chr_def prx_dis_defs[]={
 {.uuid=BLE_UUID16_DECLARE(0x2a29),.flags=BLE_GATT_CHR_F_READ,.access_cb=prx_hid_support_read,.arg=(void *)(uintptr_t)1},
 {.uuid=BLE_UUID16_DECLARE(0x2a24),.flags=BLE_GATT_CHR_F_READ,.access_cb=prx_hid_support_read,.arg=(void *)(uintptr_t)2},
 {.uuid=BLE_UUID16_DECLARE(0x2a26),.flags=BLE_GATT_CHR_F_READ,.access_cb=prx_hid_support_read,.arg=(void *)(uintptr_t)3},
 {0}
};
static int prx_ble_register(void){
 memset(prx_defs,0,sizeof prx_defs);memset(prx_chr_defs,0,sizeof prx_chr_defs);memset(prx_hid_handles,0,sizeof prx_hid_handles);prx_battery_handle=0;
 unsigned ns=0;
 for(unsigned i=0;i<prx_svc_n;i++){
  unsigned count=0;
  for(unsigned j=0;j<prx_chr_n;j++){
   prx_chr_t *c=&prx_chars[j];if(c->service!=i)continue;
   uint16_t f=0;
   if(c->props&PRX_BLE_READ)f|=BLE_GATT_CHR_F_READ;
   if(c->props&PRX_BLE_WRITE)f|=BLE_GATT_CHR_F_WRITE;
   if(c->props&PRX_BLE_WRITE_NR)f|=BLE_GATT_CHR_F_WRITE_NO_RSP;
   if(c->props&PRX_BLE_NOTIFY)f|=BLE_GATT_CHR_F_NOTIFY;
   if(c->props&PRX_BLE_INDICATE)f|=BLE_GATT_CHR_F_INDICATE;
   if(c->props&PRX_BLE_ENCRYPT){
    if(f&BLE_GATT_CHR_F_READ)f|=BLE_GATT_CHR_F_READ_ENC;
    if(f&(BLE_GATT_CHR_F_WRITE|BLE_GATT_CHR_F_WRITE_NO_RSP))f|=BLE_GATT_CHR_F_WRITE_ENC;
   }
   c->handle=0;c->subscribed=0;prx_chr_defs[i][count++]=(struct ble_gatt_chr_def){.uuid=&c->uuid.u,.access_cb=prx_generic_access,.arg=c,.flags=f,.val_handle=&c->handle};
  }
  if(count)prx_defs[ns++]=(struct ble_gatt_svc_def){.type=BLE_GATT_SVC_TYPE_PRIMARY,.uuid=&prx_svc_uuid[i].u,.characteristics=prx_chr_defs[i]};
 }
 if(prx_hid_enabled){
  prx_defs[ns++]=(struct ble_gatt_svc_def){.type=BLE_GATT_SVC_TYPE_PRIMARY,.uuid=&prx_hid_uuid.u,.characteristics=prx_hid_defs};
  prx_defs[ns++]=(struct ble_gatt_svc_def){.type=BLE_GATT_SVC_TYPE_PRIMARY,.uuid=&prx_bas_uuid.u,.characteristics=prx_bas_defs};
  prx_defs[ns++]=(struct ble_gatt_svc_def){.type=BLE_GATT_SVC_TYPE_PRIMARY,.uuid=&prx_dis_uuid.u,.characteristics=prx_dis_defs};
 }
 if(!ns)return 0;
 int rc=ble_gatts_count_cfg(prx_defs);return rc?rc:ble_gatts_add_svcs(prx_defs);
}
static bool prx_ble_encrypted(uint16_t h){
 struct ble_gap_conn_desc d;return !ble_gap_conn_find(h,&d)&&d.sec_state.encrypted;
}
static int prx_send_notify(uint16_t conn,uint16_t handle,const uint8_t *p,uint8_t len,bool indicate){
 struct os_mbuf *om=ble_hs_mbuf_from_flat(p,len);if(!om)return BLE_HS_ENOMEM;
 return indicate?ble_gatts_indicate_custom(conn,handle,om):ble_gatts_notify_custom(conn,handle,om);
}
/* HID is a server/peripheral data path, not a raw GATT write to a peer.
 * The session role is checked in main.c; encryption is required. */
static bool prx_hid_ready(uint16_t h,unsigned i){
 if(i>1||!prx_hid_enabled||!prx_hid_handles[i]||!prx_ble_encrypted(h))return false;
 portENTER_CRITICAL(&prx_ble_mux);bool ok=(prx_hid_sub[i]&1u)&&!prx_hid_suspend;portEXIT_CRITICAL(&prx_ble_mux);return ok;
}
static bool prx_hid_needs_neutral(unsigned i){
 portENTER_CRITICAL(&prx_ble_mux);bool pending=prx_hid_neutral[i];portEXIT_CRITICAL(&prx_ble_mux);return pending;
}
static int prx_hid_submit(uint16_t h,unsigned i,const uint8_t *data,unsigned n,uint32_t now){
 if(!pr_hid_report_valid(i,data,n)||!prx_hid_ready(h,i))return BLE_HS_EINVAL;
 portENTER_CRITICAL(&prx_ble_mux);uint32_t generation=prx_hid_generation;portEXIT_CRITICAL(&prx_ble_mux);
 int rc=prx_send_notify(h,prx_hid_handles[i],data,(uint8_t)n,false);if(rc)return rc;
 portENTER_CRITICAL(&prx_ble_mux);
 bool current=generation==prx_hid_generation;
 if(current){
  if((prx_hid_sub[i]&1u)&&!prx_hid_suspend){
   memcpy(i?prx_hid_consumer:prx_hid_kbd,data,n);pr_hid_report_note(&prx_hid_guard[i],data,n,now);prx_hid_neutral[i]=false;
  }else if(pr_hid_nonzero(data,n)){prx_hid_neutral[i]=true;prx_hid_guard[i]=(pr_hid_guard_t){0};}
 }
 portEXIT_CRITICAL(&prx_ble_mux);return current?0:BLE_HS_ENOTCONN;
}
/* Returns false if the bounded neutral-release attempt failed repeatedly.
 * The main task then disconnects; never replay a nonzero report. */
static bool prx_hid_tick(uint16_t h,uint32_t now){
 for(unsigned i=0;i<2;i++){
  portENTER_CRITICAL(&prx_ble_mux);
  const uint32_t generation=prx_hid_generation;
  bool due=pr_hid_release_due(&prx_hid_guard[i],now)||(prx_hid_neutral[i]&&(!prx_hid_guard[i].attempts||pr_ble_due(now,prx_hid_guard[i].due)));
  portEXIT_CRITICAL(&prx_ble_mux);
  if(!due||!prx_hid_ready(h,i))continue;
  const uint8_t zero[8]={0};int rc=prx_hid_submit(h,i,zero,pr_hid_report_size(i),now);if(!rc)continue;
  portENTER_CRITICAL(&prx_ble_mux);bool keep=true;
  if(generation==prx_hid_generation&&((prx_hid_sub[i]&1u)&&!prx_hid_suspend))keep=pr_hid_release_retry(&prx_hid_guard[i],now);
  portEXIT_CRITICAL(&prx_ble_mux);if(!keep)return false;
 }
 return true;
}
static void prx_hid_release_all(uint16_t h,uint32_t now){
 const uint8_t zero[8]={0};
 for(unsigned i=0;i<2;i++){
  portENTER_CRITICAL(&prx_ble_mux);bool held=prx_hid_guard[i].held||prx_hid_neutral[i];portEXIT_CRITICAL(&prx_ble_mux);
  if(held&&prx_hid_ready(h,i))(void)prx_hid_submit(h,i,zero,pr_hid_report_size(i),now);
 }
}
#endif
