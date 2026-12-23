#ifndef PR_WIFI_SESSION_H
#define PR_WIFI_SESSION_H
#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>
#include <string.h>
/* Same compact credential packet as PRB1. Only the RP2040 retains it. */
typedef struct {uint8_t len,data[97];} pr_wifi_session_t;
static inline bool pr_wifi_session_valid(const uint8_t *p,size_t n){
    return n>=3&&n<=97&&p[0]&&p[0]<=32&&p[1]<=63&&(!p[1]||p[1]>=8)&&n==2u+p[0]+p[1]&&!memchr(p+2,0,n-2);
}
static inline bool pr_wifi_equal(const pr_wifi_session_t *a,const pr_wifi_session_t *b){
    return a->len==b->len&&(!a->len||!memcmp(a->data,b->data,a->len));
}
static inline void pr_wifi_name(const pr_wifi_session_t *s,char name[33]){
    memset(name,0,33);
    if(!pr_wifi_session_valid(s->data,s->len))return;
    for(unsigned i=0;i<s->data[0];i++){unsigned c=s->data[2+i];name[i]=(c>=32&&c<=126)?(char)c:'?';}
}
#endif
