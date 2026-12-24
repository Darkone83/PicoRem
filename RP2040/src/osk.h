#ifndef PR_OSK_H
#define PR_OSK_H
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#define PR_OSK_NAME_MAX 31u
#define PR_OSK_CAP 161u
typedef struct { char text[PR_OSK_CAP]; uint8_t cursor,limit,mode; bool shift; } pr_osk_t;
enum {PR_OSK_ALPHA,PR_OSK_SYMBOLS,PR_OSK_MORE};
static inline void pr_osk_begin(pr_osk_t *k,const char *initial,unsigned limit){
    memset(k,0,sizeof *k);k->limit=(uint8_t)(limit<PR_OSK_CAP?limit:PR_OSK_CAP-1u);
    while(initial&&k->cursor<k->limit&&initial[k->cursor]){
        unsigned char c=(unsigned char)initial[k->cursor];
        k->text[k->cursor++]=(c>=32&&c<=126)?(char)c:'?';
    }
}
static inline bool pr_osk_insert(pr_osk_t *k,char c){
    unsigned n=(unsigned)strlen(k->text);
    if(n>=k->limit||(unsigned char)c<32||(unsigned char)c>126)return false;
    memmove(k->text+k->cursor+1,k->text+k->cursor,n-k->cursor+1);
    k->text[k->cursor++]=c;
    if(k->mode==PR_OSK_ALPHA)k->shift=false;
    return true;
}
static inline bool pr_osk_backspace(pr_osk_t *k){
    if(!k->cursor)return false;
    memmove(k->text+k->cursor-1,k->text+k->cursor,strlen(k->text+k->cursor)+1);--k->cursor;return true;
}
static inline void pr_osk_move(pr_osk_t *k,bool right){
    if(right){if(k->text[k->cursor])++k->cursor;}else if(k->cursor)--k->cursor;
}
static inline void pr_osk_clear(pr_osk_t *k){memset(k->text,0,sizeof k->text);k->cursor=0;}
static inline void pr_osk_trim(pr_osk_t *k){
    size_t n=strlen(k->text),a=0;
    while(a<n&&k->text[a]==' ')++a;
    while(n>a&&k->text[n-1]==' ')--n;
    memmove(k->text,k->text+a,n-a);memset(k->text+n-a,0,sizeof k->text-(n-a));k->cursor=(uint8_t)(n-a);
}
static inline char pr_osk_fold(char c){return c>='A'&&c<='Z'?(char)(c+('a'-'A')):c;}
static inline bool pr_osk_match(const char *text,const char *query){
    if(!*query)return true;
    for(;*text;++text){
        const char *a=text,*b=query;
        while(*a&&*b&&pr_osk_fold(*a)==pr_osk_fold(*b)){++a;++b;}
        if(!*b)return true;
    }
    return false;
}
static inline char pr_osk_char(const pr_osk_t *k,unsigned row,unsigned col){
    static const char *const alpha[]={"qwertyuiop","asdfghjkl","zxcvbnm"};
    static const char *const symbols[]={"1234567890","-_.:/@&+?","()!#%='"}; 
    static const char *const more[]={"~`$^*[]{}|","\\\"<>;,._-","!@#%&+="};
    if(row>=3)return 0;
    const char *r=k->mode==PR_OSK_MORE?more[row]:k->mode==PR_OSK_SYMBOLS?symbols[row]:alpha[row];
    if(col>=strlen(r))return 0;
    char c=r[col];return k->mode==PR_OSK_ALPHA&&k->shift?(char)(c-('a'-'A')):c;
}
#endif
