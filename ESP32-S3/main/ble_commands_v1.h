#ifndef PR_BLE_COMMANDS_V1_H
#define PR_BLE_COMMANDS_V1_H
/* Included after legacy BLE driver definitions in main.c. */
static uint8_t prx_ble_command(uint8_t op,const uint8_t *p,uint8_t len,uint8_t *out,uint8_t *out_n,uint32_t now,int32_t *native){
 *out_n=0;*native=0;unsigned h=atomic_load(&ble_handle);
 bool connected=st.ble==PRB_CONNECTED&&h!=UINT16_MAX;
 switch(op){
 case PRX_BLE_START:
  if(len)return PRB_BAD_LENGTH;
  if(ble_initialized&&atomic_load(&ble_synced)&&st.ble==PRB_ON){ble_used=now;return PRB_OK;}
  return ble_request(PRX_BLE_IDLE_OP);
 case PRX_BLE_SECURITY:
  if(len!=2||p[0]>1||p[1]>1)return PRB_BAD_VALUE;
  if(ble_initialized)return PRB_BUSY;
  prx_ble_mitm=p[0];prx_ble_bond=p[1];return PRB_OK;
 case PRX_BLE_ADV_DATA:
  if(len<2||p[0]>31||p[1]>31||len!=2u+p[0]+p[1])return PRB_BAD_LENGTH;
  if(ble_initialized&&st.ble!=PRB_ON)return PRB_BUSY;
  prx_adv_n=p[0];prx_rsp_n=p[1];memcpy(prx_adv,p+2,prx_adv_n);memcpy(prx_scan_rsp,p+2+prx_adv_n,prx_rsp_n);
  prx_adv_custom=prx_adv_n||prx_rsp_n;return PRB_OK;
 case PRX_BLE_SCAN_RAW:
  if(len!=1||p[0]>1)return PRB_BAD_VALUE;
  atomic_store(&prx_raw_scan,p[0]);return PRB_OK;
 case PRX_BLE_LINK:{
  if(len)return PRB_BAD_LENGTH;
  memset(out,0,14);out[0]=st.ble;
  if(h!=UINT16_MAX){
   struct ble_gap_conn_desc d;int e=ble_gap_conn_find((uint16_t)h,&d);if(e){*native=e;return PRB_HW_ERROR;}
   prb_put16(out+1,(uint16_t)h);out[3]=d.peer_id_addr.type;memcpy(out+4,d.peer_id_addr.val,6);
   out[10]=(uint8_t)((d.sec_state.encrypted?1u:0u)|(d.sec_state.authenticated?2u:0u)|(d.sec_state.bonded?4u:0u));
   prb_put16(out+11,ble_att_mtu((uint16_t)h));out[13]=1;
  }
  *out_n=14;return PRB_OK;}
 case PRX_BLE_DISCONNECT:
  if(len)return PRB_BAD_LENGTH;
  if(h==UINT16_MAX){
   if(!ble_initialized||(!ble_retry.pending&&st.ble!=PRB_STARTING&&st.ble!=PRB_CONNECTING&&st.ble!=PRB_ADVERTISING))return PRB_BAD_VALUE;
   esp_err_t e=ble_off();if(e){*native=e;return PRB_HW_ERROR;}return PRB_OK;
  }
  ble_cancel_retry();if(ble_hid_peer((uint16_t)h))prx_hid_release_all((uint16_t)h,now);
  {int e=ble_gap_terminate((uint16_t)h,BLE_ERR_REM_USER_CONN_TERM);if(e){*native=e;return PRB_HW_ERROR;}}return PRB_OK;
 case PRX_BLE_BONDS:{
  if(len)return PRB_BAD_LENGTH;
  if(!ble_initialized||!atomic_load(&ble_synced))return PRB_BUSY;
  ble_addr_t peers[12];int count=0,rc=ble_store_util_bonded_peers(peers,&count,12);
  if(rc||count<0||count>12){*native=rc;return PRB_HW_ERROR;}
  out[0]=(uint8_t)count;for(int i=0;i<count;i++){out[1+7*i]=peers[i].type;memcpy(out+2+7*i,peers[i].val,6);}
  *out_n=(uint8_t)(1+7*count);ble_used=now;return PRB_OK;}
 case PRX_BLE_FORGET:{
  if(len!=7||p[0]>3)return PRB_BAD_VALUE;
  if(!ble_initialized||!atomic_load(&ble_synced)||st.ble!=PRB_ON)return PRB_BUSY;
  ble_addr_t a={.type=p[0]};memcpy(a.val,p+1,6);int rc=ble_store_util_delete_peer(&a);
  if(rc){*native=rc;return PRB_HW_ERROR;}ble_used=now;return PRB_OK;}
 case PRX_BLE_EVENT:{
  if(len!=2)return PRB_BAD_LENGTH;
  uint16_t ack=prb_u16(p);
  portENTER_CRITICAL(&prx_ble_mux);
  if(ack&&(!prx_ble_events.count||prx_ble_events.e[prx_ble_events.head].id!=ack)){
   portEXIT_CRITICAL(&prx_ble_mux);return PRB_BAD_VALUE;
  }
  if(ack)(void)prx_event_pop(&prx_ble_events);
  prb_put32(out,prx_ble_events.lost);out[4]=prx_ble_events.count;
  prb_put16(out+5,prx_ble_events.count?prx_ble_events.e[prx_ble_events.head].id:0);
  *out_n=(uint8_t)(7+prx_event_peek(&prx_ble_events,out+7));portEXIT_CRITICAL(&prx_ble_mux);return PRB_OK;}
 case PRX_SERVER_CLEAR:
  if(len)return PRB_BAD_LENGTH;
  if(ble_initialized)return PRB_BUSY;
  prx_chr_n=prx_svc_n=0;memset(prx_chars,0,sizeof prx_chars);memset(prx_svc_uuid,0,sizeof prx_svc_uuid);return PRB_OK;
 case PRX_SERVER_SERVICE:
  if(len<2||len!=1u+p[0])return PRB_BAD_LENGTH;
  if(ble_initialized)return PRB_BUSY;
  if(prx_svc_n>=PRX_GATT_SERVICES)return PRB_BUSY;
  if(!prx_uuid_read(&prx_svc_uuid[prx_svc_n],p+1,p[0]))return PRB_BAD_VALUE;
  out[0]=prx_svc_n++;*out_n=1;return PRB_OK;
 case PRX_SERVER_CHAR:{
  if(len<4||p[0]>=prx_svc_n||(p[1]&~63u)||!(p[1]&31u)||len<3u+p[2])return PRB_BAD_VALUE;
  if(ble_initialized||prx_chr_n>=PRX_GATT_CHARS)return PRB_BUSY;
  prx_chr_t *c=&prx_chars[prx_chr_n];memset(c,0,sizeof *c);
  if(!prx_uuid_read(&c->uuid,p+3,p[2]))return PRB_BAD_VALUE;
  c->service=p[0];c->props=p[1];c->n=(uint8_t)(len-3u-p[2]);memcpy(c->value,p+3+p[2],c->n);
  out[0]=prx_chr_n++;*out_n=1;return PRB_OK;}
 case PRX_SERVER_VALUE:{
  if(len<1||p[0]>=prx_chr_n)return PRB_BAD_VALUE;
  prx_chr_t *c=&prx_chars[p[0]];portENTER_CRITICAL(&prx_ble_mux);c->n=(uint8_t)(len-1);memcpy(c->value,p+1,c->n);portEXIT_CRITICAL(&prx_ble_mux);return PRB_OK;}
 case PRX_SERVER_NOTIFY:{
  if(len<2||p[0]>=prx_chr_n||p[1]>1||!connected)return PRB_BAD_VALUE;
  prx_chr_t *c=&prx_chars[p[0]];uint8_t sub;
  portENTER_CRITICAL(&prx_ble_mux);sub=c->subscribed;portEXIT_CRITICAL(&prx_ble_mux);
  if(!(sub&(p[1]?2u:1u))||((c->props&PRX_BLE_ENCRYPT)&&!prx_ble_encrypted((uint16_t)h)))return PRB_BAD_VALUE;
  int e=prx_send_notify((uint16_t)h,c->handle,p+2,(uint8_t)(len-2),p[1]);
  if(e){*native=e;return PRB_HW_ERROR;}ble_used=now;return PRB_OK;}
 case PRX_HID_ENABLE:
  if(len!=1||p[0]>1)return PRB_BAD_VALUE;
  if(ble_initialized)return PRB_BUSY;
  prx_hid_enabled=p[0];prx_hid_configured=true;return PRB_OK;
 case PRX_HID_REPORT:{
  if(!connected||len<1||!pr_hid_report_valid(p[0],p+1,len-1)||!ble_hid_peer((uint16_t)h)||!prx_hid_ready((uint16_t)h,p[0]))return PRB_BAD_VALUE;
  unsigned i=p[0];
  if(prx_hid_needs_neutral(i)&&pr_hid_nonzero(p+1,len-1))return PRB_BUSY;
  int e=prx_hid_submit((uint16_t)h,i,p+1,len-1,now);
  if(e){*native=e;return PRB_HW_ERROR;}
  ble_used=now;return PRB_OK;}
 case PRX_BLE_RECONNECT:{
  if(len!=8||p[0]>1||p[1]>3)return PRB_BAD_VALUE;
  uint8_t target[7];target[0]=(uint8_t)(p[1]&1u);memcpy(target+1,p+2,6);
  /* Secure saved-device reconnect is not permission to create a new
   * bond. Pair explicitly if the stored identity was forgotten. */
  uint8_t r=ble_connect(target,sizeof target,PRB_BLE_CONNECT);
  if(r==PRB_OK)ble_require_bond=p[0]!=0;
  return r;}
 case PRX_BLE_ADV_START:
  if(len!=3||p[0]>2||!prb_u16(p+1)||prb_u16(p+1)>60)return PRB_BAD_VALUE;
  if(ble_initialized&&st.ble!=PRB_ON)return PRB_BUSY;
  prx_adv_mode=p[0];prx_adv_seconds=prb_u16(p+1);return ble_request(PRX_BLE_ADV_OP);
 default:break;
 }
 if(!connected)return PRB_BAD_VALUE;
 if(op!=PRX_GATT_DISC&&op!=PRX_GATT_READ&&op!=PRX_GATT_WRITE&&op!=PRX_GATT_SUBSCRIBE&&op!=PRX_BLE_MTU)return PRB_UNSUPPORTED;
 if(!len)return PRB_BAD_LENGTH;
 if(op==PRX_GATT_DISC){
  if(len<2||p[1]>2||(p[1]?len!=6:len!=2))return PRB_BAD_LENGTH;
  if(p[1]&&(!prb_u16(p+2)||prb_u16(p+4)<prb_u16(p+2)))return PRB_BAD_VALUE;
 }else if(op==PRX_GATT_READ){if(len!=3||!prb_u16(p+1))return PRB_BAD_VALUE;}
 else if(op==PRX_GATT_WRITE){if(len<4||p[3]>1||!prb_u16(p+1))return PRB_BAD_VALUE;}
 else if(op==PRX_GATT_SUBSCRIBE){if(len!=4||p[3]>3||!prb_u16(p+1))return PRB_BAD_VALUE;}
 else if(len!=1)return PRB_BAD_LENGTH;
 bool expected=false;if(!atomic_compare_exchange_strong(&prx_gatt_busy,&expected,true))return PRB_BUSY;
 prx_gatt_tag=p[0];int rc=0;
 switch(op){
 case PRX_GATT_DISC:
  if(!p[1])rc=ble_gattc_disc_all_svcs((uint16_t)h,prx_svc_cb,NULL);
  else if(p[1]==1)rc=ble_gattc_disc_all_chrs((uint16_t)h,prb_u16(p+2),prb_u16(p+4),prx_chr_cb,NULL);
  else rc=ble_gattc_disc_all_dscs((uint16_t)h,prb_u16(p+2),prb_u16(p+4),prx_dsc_cb,NULL);
  break;
 case PRX_GATT_READ:rc=ble_gattc_read((uint16_t)h,prb_u16(p+1),prx_read_cb,NULL);break;
 case PRX_GATT_WRITE:
  if(p[3]){rc=ble_gattc_write_no_rsp_flat((uint16_t)h,prb_u16(p+1),p+4,len-4);if(!rc)prx_emit_done(0);}
  else rc=ble_gattc_write_flat((uint16_t)h,prb_u16(p+1),p+4,len-4,prx_write_cb,NULL);
  break;
 case PRX_GATT_SUBSCRIBE:{uint8_t v[2]={p[3],0};rc=ble_gattc_write_flat((uint16_t)h,prb_u16(p+1),v,sizeof v,prx_write_cb,NULL);break;}
 case PRX_BLE_MTU:rc=ble_gattc_exchange_mtu((uint16_t)h,prx_mtu_cb,NULL);break;
 default:rc=BLE_HS_EINVAL;break;
 }
 if(rc){atomic_store(&prx_gatt_busy,false);*native=rc;return PRB_HW_ERROR;}
 ble_used=now;return PRB_OK;
}
#endif
