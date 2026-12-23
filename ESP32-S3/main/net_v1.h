#ifndef PR_NET_V1_H
#define PR_NET_V1_H
/* Include socket/fcntl/errno declarations before this header.
 * Single owner: bridge UART task. All operations are nonblocking.
 * TLS callbacks are platform-specific and kept outside this module. */
#include "bridge_v1.h"
typedef struct {
 int fd;uint16_t id;uint8_t kind,state;int32_t error;
 uint32_t deadline;uint16_t tx_n,tx_pos,rx_n,stage_n,stage_have;
 bool rx_valid,rx_trunc,staged,tx_pending;
 struct sockaddr_in dest,source;
 uint8_t tx[PRX_NET_BLOCK],rx[PRX_NET_BLOCK+1];
 void *tls;
} prx_socket_t;
typedef struct {prx_socket_t s[PRX_NET_SLOTS];uint16_t generation;uint16_t count;} prx_net_t;
static inline bool prx_wait_io(void){return errno==EAGAIN||errno==EWOULDBLOCK||errno==EINTR||errno==EINPROGRESS||errno==EALREADY;}
static inline prx_socket_t *prx_find(prx_net_t *n,uint16_t id){
 unsigned i=id&7u;
 if(!id||i>=PRX_NET_SLOTS||!n->s[i].id||n->s[i].id!=id)return NULL;
 return &n->s[i];
}
static inline prx_socket_t *prx_alloc(prx_net_t *n,int fd,uint8_t kind,uint32_t now,uint16_t seconds){
 for(unsigned i=0;i<PRX_NET_SLOTS;i++)if(!n->s[i].id){
  prx_socket_t *s=&n->s[i];memset(s,0,sizeof *s);s->fd=fd;
  n->generation=(uint16_t)((n->generation%8191u)+1u);s->id=(uint16_t)((n->generation<<3)|i);
  s->kind=kind;s->state=PRX_NET_READY;s->deadline=now+(uint32_t)seconds*1000u;n->count++;return s;
 }
 return NULL;
}
static inline void prx_release(prx_net_t *n,prx_socket_t *s){
 if(!s||!s->id)return;
 if(s->fd>=0)close(s->fd);
 memset(s,0,sizeof *s);s->fd=-1;n->count--;
}
static inline struct sockaddr_in prx_addr(const uint8_t *ip,uint16_t port){
 struct sockaddr_in a={0};a.sin_family=AF_INET;a.sin_port=htons(port);
 if(ip)memcpy(&a.sin_addr.s_addr,ip,4);
 return a;
}
static inline int prx_socket_new(int type){
 int fd=socket(AF_INET,type,type==SOCK_STREAM?IPPROTO_TCP:IPPROTO_UDP);
 if(fd>=0&&fcntl(fd,F_SETFL,O_NONBLOCK)<0){int e=errno;close(fd);errno=e;return -1;}
 return fd;
}
static inline uint8_t prx_open(prx_net_t *n,uint8_t kind,const uint8_t *ip,uint16_t port,uint16_t sec,uint32_t now,uint16_t *id){
 if(!sec||sec>300||(!port&&(kind==PRX_TCP||kind==PRX_TLS))||n->count>=PRX_NET_SLOTS)return n->count>=PRX_NET_SLOTS?PRB_BUSY:PRB_BAD_VALUE;
 int fd=prx_socket_new(kind==PRX_UDP?SOCK_DGRAM:SOCK_STREAM);
 if(fd<0)return PRB_HW_ERROR;
 struct sockaddr_in a=prx_addr(ip,port);
 bool connecting=false;
 if(kind==PRX_TCP||kind==PRX_TLS){
  if(connect(fd,(struct sockaddr *)&a,sizeof a)<0){
   if(!prx_wait_io()){int e=errno;close(fd);errno=e;return PRB_HW_ERROR;}
   connecting=true;
  }
 }else{
  int one=1;if(setsockopt(fd,SOL_SOCKET,SO_REUSEADDR,&one,sizeof one)<0){int e=errno;close(fd);errno=e;return PRB_HW_ERROR;}
  if(kind==PRX_UDP&&setsockopt(fd,SOL_SOCKET,SO_BROADCAST,&one,sizeof one)<0){int e=errno;close(fd);errno=e;return PRB_HW_ERROR;}
  if(bind(fd,(struct sockaddr *)&a,sizeof a)<0||(kind==PRX_LISTENER&&listen(fd,PRX_NET_SLOTS)<0)){int e=errno;close(fd);errno=e;return PRB_HW_ERROR;}
 }
 prx_socket_t *s=prx_alloc(n,fd,kind,now,sec);
 if(!s){close(fd);return PRB_BUSY;}
 s->state=connecting?PRX_NET_CONNECTING:PRX_NET_READY;*id=s->id;
 return PRB_OK;
}
static inline uint8_t prx_accept(prx_net_t *n,prx_socket_t *s,uint32_t now,uint16_t sec,uint16_t *id,struct sockaddr_in *peer){
 if(s->kind!=PRX_LISTENER||!sec||sec>300)return PRB_BAD_VALUE;
 if(n->count>=PRX_NET_SLOTS)return PRB_BUSY;
 socklen_t len=sizeof *peer;int fd=accept(s->fd,(struct sockaddr *)peer,&len);
 if(fd<0)return prx_wait_io()?PRB_BUSY:PRB_HW_ERROR;
 if(fcntl(fd,F_SETFL,O_NONBLOCK)<0){int e=errno;close(fd);errno=e;return PRB_HW_ERROR;}
 prx_socket_t *c=prx_alloc(n,fd,PRX_TCP,now,sec);
 if(!c){close(fd);return PRB_BUSY;}*id=c->id;return PRB_OK;
}
static inline void prx_net_error(prx_socket_t *s,int e){
 s->state=PRX_NET_ERROR;s->error=e?e:-1;s->tx_pending=false;
}
static inline void prx_connect_tick(prx_socket_t *s){
 if(s->state!=PRX_NET_CONNECTING)return;
 fd_set w,x;FD_ZERO(&w);FD_ZERO(&x);FD_SET(s->fd,&w);FD_SET(s->fd,&x);
 struct timeval zero={0};int n=select(s->fd+1,NULL,&w,&x,&zero);
 if(n<0){if(!prx_wait_io())prx_net_error(s,errno);return;}
 if(n>0){int e=0;socklen_t len=sizeof e;if(getsockopt(s->fd,SOL_SOCKET,SO_ERROR,&e,&len)<0)e=errno;
  if(e)prx_net_error(s,e);else s->state=PRX_NET_READY;}
}
static inline uint8_t prx_queue_stream(prx_socket_t *s,const uint8_t *p,uint16_t n){
 if((s->kind!=PRX_TCP&&s->kind!=PRX_TLS)||(s->state!=PRX_NET_READY&&s->state!=PRX_NET_EOF)||!n||n>PRX_NET_BLOCK)return PRB_BAD_VALUE;
 if(s->tx_pending)return PRB_BUSY;
 memcpy(s->tx,p,n);s->tx_n=n;s->tx_pos=0;s->tx_pending=true;return PRB_OK;
}
static inline uint8_t prx_udp_begin(prx_socket_t *s,const uint8_t *ip,uint16_t port,uint16_t total){
 if(s->kind!=PRX_UDP||s->state!=PRX_NET_READY||!port||total>PRX_NET_BLOCK)return PRB_BAD_VALUE;
 if(s->tx_pending)return PRB_BUSY;
 s->dest=prx_addr(ip,port);s->stage_n=total;s->stage_have=0;s->staged=true;return PRB_OK;
}
static inline uint8_t prx_udp_part(prx_socket_t *s,uint16_t off,const uint8_t *p,uint16_t n){
 if(!s->staged||off!=s->stage_have||!prx_extent(off,n,s->stage_n))return PRB_BAD_VALUE;
 if(n)memcpy(s->tx+off,p,n);
 s->stage_have=(uint16_t)(off+n);return PRB_OK;
}
static inline uint8_t prx_udp_commit(prx_socket_t *s){
 if(!s->staged||s->stage_have!=s->stage_n)return PRB_BAD_VALUE;
 s->tx_n=s->stage_n;s->tx_pos=0;s->staged=false;s->tx_pending=true;return PRB_OK;
}
static inline void prx_plain_tick(prx_socket_t *s){
 prx_connect_tick(s);
 if((s->state!=PRX_NET_READY&&s->state!=PRX_NET_EOF)||!s->tx_pending||s->kind==PRX_TLS)return;
 int n;
 if(s->kind==PRX_UDP)n=(int)sendto(s->fd,s->tx,s->tx_n,0,(struct sockaddr *)&s->dest,sizeof s->dest);
 else n=(int)send(s->fd,s->tx+s->tx_pos,s->tx_n-s->tx_pos,0);
 if(n<0){if(!prx_wait_io())prx_net_error(s,errno);return;}
 if(s->kind==PRX_UDP){if(n!=s->tx_n){prx_net_error(s,-1);return;}s->tx_pending=false;}
 else if(n>0){s->tx_pos=(uint16_t)(s->tx_pos+n);if(s->tx_pos==s->tx_n)s->tx_pending=false;}
 else prx_net_error(s,-1);
}
static inline void prx_plain_read(prx_socket_t *s){
 if(s->rx_valid||s->state!=PRX_NET_READY||s->kind==PRX_LISTENER||s->kind==PRX_TLS)return;
 int n;
 if(s->kind==PRX_UDP){socklen_t a=sizeof s->source;n=(int)recvfrom(s->fd,s->rx,sizeof s->rx,0,(struct sockaddr *)&s->source,&a);}
 else n=(int)recv(s->fd,s->rx,PRX_NET_BLOCK,0);
 if(n<0){if(!prx_wait_io())prx_net_error(s,errno);return;}
 if(!n&&s->kind!=PRX_UDP){s->state=PRX_NET_EOF;return;}
 s->rx_trunc=n>(int)PRX_NET_BLOCK;s->rx_n=(uint16_t)(s->rx_trunc?(int)PRX_NET_BLOCK:n);s->rx_valid=true;
}
static inline uint8_t prx_rx_slice(prx_socket_t *s,uint16_t off,uint8_t *out,uint8_t *n){
 if(off>s->rx_n||(!s->rx_valid&&off))return PRB_BAD_VALUE;
 out[0]=s->state;out[1]=(uint8_t)((s->rx_valid?1u:0u)|(s->rx_trunc?2u:0u));
 prb_put16(out+2,s->rx_n);prb_put16(out+4,off);
 memcpy(out+6,&s->source.sin_addr.s_addr,4);prb_put16(out+10,ntohs(s->source.sin_port));
 uint16_t count=s->rx_valid?s->rx_n-off:0;
 if(count>PRX_REPLY_MAX-12u)count=PRX_REPLY_MAX-12u;
 if(count)memcpy(out+12,s->rx+off,count);
 *n=(uint8_t)(12u+count);return PRB_OK;
}
static inline uint8_t prx_net_option(prx_socket_t *s,uint8_t opt,uint8_t value){
 int level=0,name=0,v=value;uint8_t small=value;const void *data=&v;socklen_t len=sizeof v;
 switch(opt){
 case 1:if(!value)return PRB_BAD_VALUE;level=IPPROTO_IP;name=IP_TTL;break;
 case 2:if(s->kind!=PRX_UDP)return PRB_BAD_VALUE;level=IPPROTO_IP;name=IP_MULTICAST_TTL;data=&small;len=sizeof small;break;
 case 3:if(s->kind!=PRX_UDP||value>1)return PRB_BAD_VALUE;level=IPPROTO_IP;name=IP_MULTICAST_LOOP;data=&small;len=sizeof small;break;
 case 4:if(s->kind!=PRX_UDP||value>1)return PRB_BAD_VALUE;level=SOL_SOCKET;name=SO_BROADCAST;break;
 case 5:if((s->kind!=PRX_TCP&&s->kind!=PRX_TLS)||value>1)return PRB_BAD_VALUE;level=IPPROTO_TCP;name=TCP_NODELAY;break;
 default:return PRB_BAD_VALUE;
 }
 return setsockopt(s->fd,level,name,data,len)<0?PRB_HW_ERROR:PRB_OK;
}
static inline void prx_rx_consume(prx_socket_t *s){s->rx_valid=false;s->rx_n=0;s->rx_trunc=false;}
#endif
