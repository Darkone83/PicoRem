#ifndef PR_TLS_V1_H
#define PR_TLS_V1_H
#include <stdlib.h>
#include <time.h>
#include "mbedtls/ssl.h"
#include "mbedtls/ctr_drbg.h"
#include "mbedtls/entropy.h"
#include "mbedtls/x509_crt.h"
#include "esp_crt_bundle.h"
#include "net_v1.h"
#define PRX_CA_MAX 4096u
typedef struct {
 mbedtls_ssl_context ssl;mbedtls_ssl_config cfg;mbedtls_ctr_drbg_context rng;mbedtls_entropy_context entropy;mbedtls_x509_crt ca;
 bool handshake_done;
} prx_tls_t;
static inline int prx_tls_bio_send(void *ctx,const unsigned char *p,size_t n){
 prx_socket_t *s=ctx;int r=(int)send(s->fd,p,n,0);
 if(r<0)return prx_wait_io()?MBEDTLS_ERR_SSL_WANT_WRITE:MBEDTLS_ERR_SSL_INTERNAL_ERROR;
 return r;
}
static inline int prx_tls_bio_recv(void *ctx,unsigned char *p,size_t n){
 prx_socket_t *s=ctx;int r=(int)recv(s->fd,p,n,0);
 if(r<0)return prx_wait_io()?MBEDTLS_ERR_SSL_WANT_READ:MBEDTLS_ERR_SSL_INTERNAL_ERROR;
 return r;
}
static inline void prx_tls_free(prx_socket_t *s){
 prx_tls_t *t=s->tls;if(!t)return;
 if(t->handshake_done&&s->fd>=0)(void)mbedtls_ssl_close_notify(&t->ssl);
 mbedtls_ssl_free(&t->ssl);mbedtls_ssl_config_free(&t->cfg);mbedtls_ctr_drbg_free(&t->rng);mbedtls_entropy_free(&t->entropy);mbedtls_x509_crt_free(&t->ca);
 free(t);s->tls=NULL;
}
static inline int prx_tls_prepare(prx_socket_t *s,const char *host,const uint8_t *ca,size_t ca_n){
 /* RP2040 supplies a trusted UTC time before any TLS handshake. Never use
    VERIFY_NONE, skip hostname validation, or accept an unset RTC. */
 #if !defined(MBEDTLS_HAVE_TIME_DATE)
 (void)s;(void)host;(void)ca;(void)ca_n;return -4; /* refuse TLS without expiry validation */
#endif
 if(time(NULL)<1577836800LL||!host||!*host)return -1;
 prx_tls_t *t=calloc(1,sizeof *t);if(!t)return -2;
 s->tls=t;mbedtls_ssl_init(&t->ssl);mbedtls_ssl_config_init(&t->cfg);mbedtls_ctr_drbg_init(&t->rng);mbedtls_entropy_init(&t->entropy);mbedtls_x509_crt_init(&t->ca);
 const unsigned char tag[]="picorem-bridge-tls";
 int e=mbedtls_ctr_drbg_seed(&t->rng,mbedtls_entropy_func,&t->entropy,tag,sizeof tag-1);
 if(!e)e=mbedtls_ssl_config_defaults(&t->cfg,MBEDTLS_SSL_IS_CLIENT,MBEDTLS_SSL_TRANSPORT_STREAM,MBEDTLS_SSL_PRESET_DEFAULT);
 if(!e){
  mbedtls_ssl_conf_authmode(&t->cfg,MBEDTLS_SSL_VERIFY_REQUIRED);
  mbedtls_ssl_conf_rng(&t->cfg,mbedtls_ctr_drbg_random,&t->rng);
  if(ca_n){e=mbedtls_x509_crt_parse(&t->ca,ca,ca_n);if(!e)mbedtls_ssl_conf_ca_chain(&t->cfg,&t->ca,NULL);}
  else {
#if defined(CONFIG_MBEDTLS_CERTIFICATE_BUNDLE) && CONFIG_MBEDTLS_CERTIFICATE_BUNDLE
   e=esp_crt_bundle_attach(&t->cfg);
#else
   e=-4; /* custom CA is still available if bundle was disabled */
#endif
  }
 }
 if(!e)e=mbedtls_ssl_setup(&t->ssl,&t->cfg);
 if(!e)e=mbedtls_ssl_set_hostname(&t->ssl,host);
 if(e){prx_tls_free(s);return e;}
 mbedtls_ssl_set_bio(&t->ssl,s,prx_tls_bio_send,prx_tls_bio_recv,NULL);
 return 0;
}
static inline bool prx_tls_wait(int r){return r==MBEDTLS_ERR_SSL_WANT_READ||r==MBEDTLS_ERR_SSL_WANT_WRITE;}
static inline void prx_tls_tick(prx_socket_t *s){
 prx_tls_t *t=s->tls;if(!t||s->state==PRX_NET_ERROR)return;
 prx_connect_tick(s);if(s->state==PRX_NET_CONNECTING||s->state==PRX_NET_ERROR)return;
 if(!t->handshake_done){
  s->state=PRX_NET_HANDSHAKE;int e=mbedtls_ssl_handshake(&t->ssl);
  if(!e){
   if(mbedtls_ssl_get_verify_result(&t->ssl)!=0){prx_net_error(s,-3);return;}
   t->handshake_done=true;s->state=PRX_NET_READY;
  }else if(!prx_tls_wait(e))prx_net_error(s,e);
  return;
 }
 if(s->tx_pending&&(s->state==PRX_NET_READY||s->state==PRX_NET_EOF)){
  int n=mbedtls_ssl_write(&t->ssl,s->tx+s->tx_pos,s->tx_n-s->tx_pos);
  if(n>0){s->tx_pos=(uint16_t)(s->tx_pos+n);if(s->tx_pos==s->tx_n)s->tx_pending=false;}
  else if(!prx_tls_wait(n))prx_net_error(s,n);
 }
}
static inline void prx_tls_read(prx_socket_t *s){
 prx_tls_t *t=s->tls;if(!t||!t->handshake_done||s->rx_valid||s->state!=PRX_NET_READY)return;
 /* Do not interleave a separate read with a pending write retry. */
 if(s->tx_pending)return;
 int n=mbedtls_ssl_read(&t->ssl,s->rx,PRX_NET_BLOCK);
 if(n>0){s->rx_valid=true;s->rx_n=(uint16_t)n;s->rx_trunc=false;}
 else if(!n||n==MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY)s->state=PRX_NET_EOF;
 else if(!prx_tls_wait(n))prx_net_error(s,n);
}
#endif
