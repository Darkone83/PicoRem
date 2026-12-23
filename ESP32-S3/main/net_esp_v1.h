#ifndef PR_NET_ESP_V1_H
#define PR_NET_ESP_V1_H
#include "tls_v1.h"
#include "lwip/netdb.h"
#include <sys/time.h>
static prx_net_t net_v1;
static uint8_t ca_stage[PRX_CA_MAX+1],ca_active[PRX_CA_MAX+1];
static uint16_t ca_total,ca_have,ca_len;
static bool ca_staging;
static atomic_uint dns_state; /* 0 idle 1 pending 2 ready 3 failed 4 canceled */
static atomic_bool dns_cancel;
static char dns_host[112];
static uint8_t dns_ip[4];
static int dns_error;
static void prx_dns_task(void *arg){
 (void)arg;struct addrinfo hints={.ai_family=AF_INET,.ai_socktype=SOCK_STREAM},*result=NULL;
 int e=getaddrinfo(dns_host,NULL,&hints,&result);
 if(!e&&result&&result->ai_addrlen>=sizeof(struct sockaddr_in)){
  const struct sockaddr_in *a=(const struct sockaddr_in *)result->ai_addr;memcpy(dns_ip,&a->sin_addr.s_addr,4);
 }else if(!e)e=EAI_FAIL;
 if(result)freeaddrinfo(result);
 dns_error=e;
 atomic_store(&dns_state,atomic_load(&dns_cancel)?4u:e?3u:2u);
 vTaskDelete(NULL);
}
static void prx_net_close(prx_socket_t *s){prx_tls_free(s);prx_release(&net_v1,s);}
static void prx_net_reset(void){
 for(unsigned i=0;i<PRX_NET_SLOTS;i++)if(net_v1.s[i].id)prx_net_close(&net_v1.s[i]);
 atomic_store(&dns_cancel,true);
 if(atomic_load(&dns_state)!=1u)atomic_store(&dns_state,0);
 ca_staging=false;ca_have=ca_total=0;
}
static void prx_net_tick(uint32_t now){
 for(unsigned i=0;i<PRX_NET_SLOTS;i++){
  prx_socket_t *s=&net_v1.s[i];if(!s->id)continue;
  if((int32_t)(now-s->deadline)>=0){prx_net_close(s);continue;}
  if(s->kind==PRX_TLS)prx_tls_tick(s);else prx_plain_tick(s);
 }
}
static bool prx_name_ok(const uint8_t *p,uint8_t n){
 if(!n||n>111)return false;
 for(unsigned i=0;i<n;i++){unsigned c=p[i];if(!((c>='a'&&c<='z')||(c>='A'&&c<='Z')||(c>='0'&&c<='9')||c=='.'||c=='-'))return false;}
 return true;
}
/* Dispatch network extension. Native error is separate from PRB error. */
static uint8_t prx_net_command(uint8_t op,const uint8_t *p,uint8_t len,uint8_t *out,uint8_t *out_n,uint32_t now,int32_t *native){
 uint16_t id=0;uint8_t result=PRB_OK;
 *out_n=0;*native=0;
 if(op==PRX_DNS_START){
  if(!prx_name_ok(p,len))return PRB_BAD_VALUE;
  if(atomic_load(&dns_state)==1)return PRB_BUSY;
  memcpy(dns_host,p,len);dns_host[len]=0;atomic_store(&dns_cancel,false);atomic_store(&dns_state,1);
  if(xTaskCreate(prx_dns_task,"prb_dns",4096,NULL,3,NULL)!=pdPASS){atomic_store(&dns_state,0);return PRB_HW_ERROR;}
  return PRB_OK;
 }
 if(op==PRX_DNS_RESULT){
  if(len)return PRB_BAD_LENGTH;
  unsigned state=atomic_load(&dns_state);out[0]=(uint8_t)state;
  memset(out+1,0,8);if(state==2)memcpy(out+1,dns_ip,4);if(state==3)prb_put32(out+5,(uint32_t)dns_error);
  *out_n=9;return PRB_OK;
 }
 if(op==PRX_CA_BEGIN){
  if(len!=2)return PRB_BAD_LENGTH;
  uint16_t n=prb_u16(p);if(!n||n>PRX_CA_MAX)return PRB_BAD_VALUE;
  ca_total=n;ca_have=0;ca_staging=true;return PRB_OK;
 }
 if(op==PRX_CA_PART){
  if(len<3)return PRB_BAD_LENGTH;
  uint16_t off=prb_u16(p),n=len-2;
  if(!ca_staging||off!=ca_have||!prx_extent(off,n,ca_total))return PRB_BAD_VALUE;
  memcpy(ca_stage+off,p+2,n);ca_have=(uint16_t)(off+n);return PRB_OK;
 }
 if(op==PRX_CA_COMMIT){
  if(len)return PRB_BAD_LENGTH;
  if(!ca_staging||ca_have!=ca_total)return PRB_BAD_VALUE;
  ca_stage[ca_total]=0;mbedtls_x509_crt crt;mbedtls_x509_crt_init(&crt);
  int e=mbedtls_x509_crt_parse(&crt,ca_stage,ca_total+1u);mbedtls_x509_crt_free(&crt);
  if(e){*native=e;return PRB_HW_ERROR;}
  memcpy(ca_active,ca_stage,ca_total+1u);ca_len=(uint16_t)(ca_total+1u);ca_staging=false;return PRB_OK;
 }
 if(op==PRX_CA_CLEAR){
  if(len)return PRB_BAD_LENGTH;
  ca_len=ca_total=ca_have=0;ca_staging=false;memset(ca_active,0,sizeof ca_active);return PRB_OK;
 }
 if(op==PRX_TCP_CONNECT||op==PRX_TCP_LISTEN||op==PRX_UDP_BIND||op==PRX_TLS_CONNECT){
  if(op==PRX_TLS_CONNECT){
   for(unsigned i=0;i<PRX_NET_SLOTS;i++)if(net_v1.s[i].id&&net_v1.s[i].kind==PRX_TLS)return PRB_BUSY;
   if(len<10||p[8]>1||!prx_name_ok(p+9,len-9))return PRB_BAD_VALUE;
   if(p[8]&&!ca_len)return PRB_BAD_VALUE;
  }else if(len!=8)return PRB_BAD_LENGTH;
  uint8_t kind=op==PRX_TCP_CONNECT?PRX_TCP:op==PRX_TCP_LISTEN?PRX_LISTENER:op==PRX_UDP_BIND?PRX_UDP:PRX_TLS;
  result=prx_open(&net_v1,kind,p,prb_u16(p+4),prb_u16(p+6),now,&id);
  if(result){if(result==PRB_HW_ERROR)*native=errno;return result;}
  if(kind==PRX_TLS){
   prx_socket_t *s=prx_find(&net_v1,id);char host[112];memcpy(host,p+9,len-9);host[len-9]=0;
   int e=prx_tls_prepare(s,host,p[8]?ca_active:NULL,p[8]?ca_len:0);
   if(e){prx_net_close(s);*native=e;return PRB_HW_ERROR;}
  }
  prb_put16(out,id);*out_n=2;return PRB_OK;
 }
 if(len<2)return PRB_BAD_LENGTH;
 prx_socket_t *s=prx_find(&net_v1,prb_u16(p));if(!s)return PRB_BAD_VALUE;
 switch(op){
  case PRX_TCP_ACCEPT:{
   if(len!=4)return PRB_BAD_LENGTH;
   struct sockaddr_in peer;result=prx_accept(&net_v1,s,now,prb_u16(p+2),&id,&peer);
   if(result){if(result==PRB_HW_ERROR)*native=errno;return result;}
   prb_put16(out,id);memcpy(out+2,&peer.sin_addr.s_addr,4);prb_put16(out+6,ntohs(peer.sin_port));*out_n=8;return PRB_OK;}
  case PRX_NET_STATUS:{
   if(len!=2&&len!=4)return PRB_BAD_LENGTH;
   if(len==4){uint16_t sec=prb_u16(p+2);if(!sec||sec>300)return PRB_BAD_VALUE;s->deadline=now+(uint32_t)sec*1000u;}
   out[0]=s->kind;out[1]=s->state;out[2]=(uint8_t)((s->tx_pending?1u:0u)|(s->rx_valid?2u:0u)|(s->staged?4u:0u));
   prb_put32(out+3,(uint32_t)s->error);prb_put16(out+7,s->rx_n);prb_put16(out+9,s->tx_pending?s->tx_n-s->tx_pos:0);
   struct sockaddr_in a={0};socklen_t size=sizeof a;if(getsockname(s->fd,(struct sockaddr *)&a,&size)<0)memset(&a,0,sizeof a);
   prb_put16(out+11,ntohs(a.sin_port));*out_n=13;return PRB_OK;}
  case PRX_NET_WRITE:if(len<3)return PRB_BAD_LENGTH;return prx_queue_stream(s,p+2,len-2);
  case PRX_NET_READ:if(len!=4)return PRB_BAD_LENGTH;if(s->kind==PRX_LISTENER||(!s->rx_valid&&prb_u16(p+2)))return PRB_BAD_VALUE;if(s->kind==PRX_TLS)prx_tls_read(s);else prx_plain_read(s);return prx_rx_slice(s,prb_u16(p+2),out,out_n);
  case PRX_NET_CONSUME:if(len!=2)return PRB_BAD_LENGTH;prx_rx_consume(s);return PRB_OK;
  case PRX_NET_CLOSE:if(len!=2&&len!=3)return PRB_BAD_LENGTH;if(len==3&&p[2]>1)return PRB_BAD_VALUE;if(s->tx_pending&&(len==2||!p[2]))return PRB_BUSY;prx_net_close(s);return PRB_OK;
  case PRX_NET_OPTION:if(len!=4)return PRB_BAD_LENGTH;result=prx_net_option(s,p[2],p[3]);if(result==PRB_HW_ERROR)*native=errno;return result;
  case PRX_UDP_BEGIN:if(len!=10)return PRB_BAD_LENGTH;return prx_udp_begin(s,p+2,prb_u16(p+6),prb_u16(p+8));
  case PRX_UDP_PART:if(len<5)return PRB_BAD_LENGTH;return prx_udp_part(s,prb_u16(p+2),p+4,len-4);
  case PRX_UDP_COMMIT:if(len!=2)return PRB_BAD_LENGTH;return prx_udp_commit(s);
  case PRX_UDP_GROUP:{
   if(len!=7||p[2]>1||(p[3]&0xf0u)!=0xe0u||s->kind!=PRX_UDP)return PRB_BAD_VALUE;
   struct ip_mreq m={0};memcpy(&m.imr_multiaddr.s_addr,p+3,4);m.imr_interface.s_addr=htonl(INADDR_ANY);
   if(setsockopt(s->fd,IPPROTO_IP,p[2]?IP_ADD_MEMBERSHIP:IP_DROP_MEMBERSHIP,&m,sizeof m)<0){*native=errno;return PRB_HW_ERROR;}return PRB_OK;}
  default:return PRB_UNSUPPORTED;
 }
}
#endif
