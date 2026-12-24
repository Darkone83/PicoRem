#ifndef PR_WEB_SERVICE_H
#define PR_WEB_SERVICE_H
#include <stdio.h>
#include "bridge_link.h"
#include "update_image.h"
/* RP2040-owned application layer. ESP32 sees only TCP stream bytes.
 * A single request per connection; bounded header, body, response and timeout.
 * Configuration stays in Studio. Firmware uploads require local arming. */
#define PR_WEB_HEADER_MAX 1536u
#define PR_WEB_PORT 80u
#define PR_WEB_SESSION_SECONDS 300u
enum { PR_WEB_END_NONE, PR_WEB_END_OK, PR_WEB_END_ABORTED, PR_WEB_END_GONE, PR_WEB_END_LINK };
typedef struct pr_web pr_web_t;
typedef struct {
    bool (*defer)(const pr_web_t *);
    bool flash_ok,touch_ready,battery_valid,stop_new,usb_power;
    uint8_t battery_level,brightness,bridge_major,bridge_minor,ble;
    uint32_t sent,now,uart_baud;uint16_t tcp_block;
    uint32_t management_key;
    size_t (*rpc)(const uint8_t *,size_t,uint8_t *,uint32_t);
    void (*diagnostics)(char *,size_t,uint32_t);
    pr_update_t *update;
    pr_update_job_t *update_job;
    const pr_update_storage_t *storage;
} pr_web_status_t;
struct pr_web {
    uint16_t id,header_n,reply_n,reply_pos,body_n,body_expected;
    bool headers_done,gzip_ok,deferred;
    uint16_t submitted;bool submitted_close,writable,abort;
    uint32_t started,last_progress,last_poll,management_key,reply_ready_at;
    bool reply_timed;
    uint32_t completed,failed,polls,busy_replies,last_elapsed_ms,last_request_ms,last_send_ms;
    uint16_t last_bytes;
    uint8_t end_reason;
    char header[PR_WEB_HEADER_MAX+1],body[2048],reply[5000];
    uint8_t upload[PRM_MAX_FRAME],rpc_reply[PRM_REPLY_MAX];
};
static inline void pr_web_reset(pr_web_t *w){
    w->id=w->header_n=w->reply_n=w->reply_pos=w->body_n=w->body_expected=0;w->headers_done=w->gzip_ok=w->deferred=false;
    w->submitted=0;w->submitted_close=w->writable=w->abort=false;w->started=w->last_progress=0;w->management_key=0;
    w->reply_ready_at=0;w->reply_timed=false;
}
/* Keep the previous completed connection's counters across parser reset.
 * Timings begin when the first bytes reach the RP2040, not TCP SYN. */
static inline void pr_web_finish(pr_web_t *w,uint32_t now,uint8_t reason){
    if(w->id){
        if(reason==PR_WEB_END_OK)++w->completed;else ++w->failed;
        w->last_elapsed_ms=now-w->started;
        w->last_request_ms=w->reply_timed?w->reply_ready_at-w->started:now-w->started;
        w->last_send_ms=w->reply_timed?now-w->reply_ready_at:0u;
        w->last_bytes=w->reply_pos;
        w->end_reason=reason;
    }
    pr_web_reset(w);
}
static inline void pr_web_response(pr_web_t *w,unsigned status,const char *reason,const char *type,const char *body){
    size_t n=strlen(body);
    int k=snprintf(w->reply,sizeof w->reply,"HTTP/1.1 %u %s\r\nContent-Type: %s\r\nContent-Length: %u\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\r\n%s",status,reason,type,(unsigned)n,body);
    w->reply_pos=0;
    if(k<0||(size_t)k>=sizeof w->reply){w->reply_n=0;w->abort=true;}
    else w->reply_n=(uint16_t)k;
}
static inline void pr_web_binary(pr_web_t *w,const uint8_t *body,size_t n){
    int k=snprintf(w->reply,sizeof w->reply,"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: %u\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n",(unsigned)n);
    if(k<0||(size_t)k+n>sizeof w->reply){w->abort=true;return;}
    memcpy(w->reply+k,body,n);w->reply_n=(uint16_t)(k+n);w->reply_pos=0;
}
static inline void pr_web_error(pr_web_t *w,unsigned status,const char *why){
    pr_web_response(w,status,why,"text/plain; charset=utf-8",why);
}
static const char pr_web_update_page[]=
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width="
    "device-width,initial-scale=1\"><link rel=\"icon\" href=\"data:,\"><title>PicoRem | Firmware update</t"
    "itle><style>*{box-sizing:border-box}html{color-scheme:dark}body{margin:0;background:#101216;colo"
    "r:#eae9f2;font:15px/1.5 system-ui}header{background:#191b22;border-bottom:1px solid #393b49}head"
    "er div,main{max-width:740px;margin:auto;padding:20px}header div{display:flex;align-items:center;"
    "justify-content:space-between;gap:14px;flex-wrap:wrap}a{color:#ae9df7;text-decoration:none}nav{d"
    "isplay:flex;gap:15px;font-size:13px}h1{font-size:28px;margin:0 0 8px}p{color:#b8bac8}section{bac"
    "kground:#1b1e27;border:1px solid #3a3d4d;border-radius:12px;padding:20px;margin-top:20px}label{d"
    "isplay:block;margin:14px 0 6px}input,button{max-width:100%;border:1px solid #49465c;background:#"
    "232433;border-radius:7px;padding:10px;color:inherit;font:inherit}button{cursor:pointer;backgroun"
    "d:#514180}button:disabled{opacity:.5}progress{width:100%;accent-color:#ad9cf6;margin:12px 0}smal"
    "l{color:#a9abba}#msg{overflow-wrap:anywhere}</style></head><body><header><div><strong>PicoRem</s"
    "trong><nav><a href=\"/\">Overview</a><a href=\"/diagnostics\">Diagnostics</a><a href=\"/update\">Firmw"
    "are update</a></nav></div></header><main><h1>Wireless firmware update</h1><p>Prepare the update "
    "on PicoRem with USB power connected.</p><section><label for=\"code\">Update code</label><input id="
    "\"code\" maxlength=\"8\" autocomplete=\"off\" placeholder=\"8 hex digits\"><label for=\"file\">Firmware pa"
    "ckage (.pru)</label><input type=\"file\" id=\"file\" accept=\".pru\"><p><button id=\"go\">Upload and ver"
    "ify</button> <button id=\"cancel\">Cancel</button></p><progress id=\"bar\" max=\"100\" value=\"0\"></pro"
    "gress><p id=\"msg\" role=\"status\">Choose a PicoRem .pru package.</p></section><p><small>Confirm in"
    "stallation on PicoRem. Keep power connected. Retry interrupted uploads with the same code and fi"
    "le.</small></p><script>const el=id=>document.getElementById(id),msg=t=>el('msg').textContent=t,w"
    "ait=ms=>new Promise(r=>setTimeout(r,ms));let run=false,stop=false,code='';function getCode(){let"
    " c=el('code').value.trim();if(!/^[0-9a-f]{8}$/i.test(c))throw Error('Enter update code');return "
    "c}async function request(path,opts){let ac=new AbortController(),t=setTimeout(()=>ac.abort(),300"
    "00);try{let r=await fetch(path,{...opts,signal:ac.signal,cache:'no-store'}),b=await r.text(),j;t"
    "ry{j=JSON.parse(b)}catch(e){j={error:b}}if(!r.ok||!j.ok){let e=Error(j.error||'HTTP '+r.status);"
    "e.terminal=r.status<500&&j.error!=='update_busy';throw e}return j}finally{clearTimeout(t)}}async"
    " function settled(){for(let i=0;i<40;i++){await wait(180);let j=await request('/api/update/statu"
    "s');if(!j.processing){if(j.error){let e=Error(j.error);e.terminal=true;throw e}return j}}throw E"
    "rror('Update busy')}async function post(op,bytes,offset){let path='/api/update/'+op+'/'+code+(of"
    "fset===undefined?'':'/'+offset);for(let i=0;i<5;i++){if(stop&&op!=='cancel')throw Error('Cancell"
    "ed');try{let j=await request(path,{method:'POST',headers:{'Content-Type':'application/octet-stre"
    "am'},body:bytes});return op==='cancel'?j:await settled()}catch(e){if(e.terminal||i===4||op==='ca"
    "ncel')throw e;msg('Checking transfer');await wait(500*(i+1));try{if(op!=='begin'){let j=await se"
    "ttled();if((op==='chunk'&&j.received===offset+bytes.length)||(op==='finish'&&j.state==='ready'))"
    "return j}}catch(x){if(x.terminal)throw x}}}}el('go').onclick=async()=>{if(run)return;let f=el('f"
    "ile').files[0];if(!f){msg('Choose a .pru file');return}run=true;stop=false;el('go').disabled=el("
    "'file').disabled=el('code').disabled=true;try{code=getCode();let a=new Uint8Array(await f.arrayB"
    "uffer());if(a.length<576||a.length>0x17f040||new TextDecoder().decode(a.slice(0,8))!=='PICOREM1'"
    ")throw Error('Invalid PicoRem .pru');let j=await post('begin',a.slice(0,64)),n=a.length-64;if(j."
    "total!==n||j.received>n)throw Error('Package size mismatch');for(let p=j.received;p<n;){j=await "
    "post('chunk',a.slice(p+64,p+64+1024),p);if(j.received!==Math.min(n,p+1024))throw Error('Unexpect"
    "ed device offset');p=j.received;el('bar').value=p*100/n;msg('Received '+p+' / '+n+' bytes')}awai"
    "t post('finish',new Uint8Array());el('bar').value=100;msg('Verified. Confirm installation on Pic"
    "oRem.')}catch(e){msg(e.message+' - retry.')}finally{if(stop){try{await post('cancel',new Uint8Ar"
    "ray());msg('Cancelled')}catch(e){msg(e.message)}}run=false;el('go').disabled=el('code').disabled"
    "=el('file').disabled=false}};el('cancel').onclick=async()=>{if(run){stop=true;msg('Cancelling af"
    "ter current request');return}try{code=getCode();await post('cancel',new Uint8Array());msg('Cance"
    "lled')}catch(e){msg(e.message)}};</script></main></body></html>";
static const char pr_web_diagnostics_page[]=
    "<!doctype html><html lang='en'><head><meta charset='utf-8'><meta name='viewport' content='width=devi"
    "ce-width,initial-scale=1'><link rel='icon' href='data:,'><title>PicoRem | Diagnostics</title><style>"
    "*{box-sizing:border-box}html{color-scheme:dark}body{margin:0;background:#101216;color:#edf1f7;font:1"
    "5px/1.5 system-ui}a{color:#a6c8ff;text-decoration:none}a:hover{text-decoration:underline}header{back"
    "ground:#191d24;border-bottom:1px solid #303946}header div,main{max-width:920px;margin:auto;padding:1"
    "8px 22px}header div{display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap"
    ":wrap}.brand{font-size:21px;font-weight:750;color:#f5f8fc}nav{display:flex;flex-wrap:wrap;gap:18px;f"
    "ont-size:13px}nav a{color:#a8b5c7}nav [aria-current]{color:#a6c8ff;font-weight:700}h1{font-size:29px"
    ";letter-spacing:-.8px;line-height:1.2;margin:15px 0 8px}h2{font-size:16px;margin:0 0 10px}p{margin:8"
    "px 0 14px;color:#aab6c7}small,dt{color:#9ca9bc}section{background:#1c2129;border:1px solid #323b49;b"
    "order-radius:14px;padding:17px}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(1"
    "00%,240px),1fr));gap:12px;margin:20px 0}.metric{font-size:32px;font-weight:730;line-height:1.2}.good"
    ",.badge{color:#95e1b7}.warn{color:#f0bd7a}dl,dd{margin:0}dt{font-size:12px;margin-top:9px}dd{overflo"
    "w-wrap:anywhere}.button,button{display:inline-block;border:1px solid #46566b;background:#28384f;colo"
    "r:#d9e8ff;padding:10px 13px;border-radius:9px;font:600 13px system-ui;cursor:pointer}button:disabled"
    "{opacity:.45}.badge{font-size:12px;background:#203930;padding:5px 10px;border-radius:20px}.actions{d"
    "isplay:flex;flex-wrap:wrap;gap:8px}progress{width:100%;height:9px;accent-color:#a6c8ff;margin:8px 0}"
    ".foot{font-size:12px;color:#9ca9bc;margin:20px 0}input{max-width:100%;border:1px solid #435065;borde"
    "r-radius:8px;background:#141920;padding:10px;font:inherit}label{display:block;color:#b6c0ce;font-siz"
    "e:13px;margin:14px 0 6px}@media(max-width:520px){header div,main{padding:15px}h1{font-size:25px}}</s"
    "tyle></head><body><header><div><a class='brand' href='/'>PicoRem</a><nav aria-label='Main navigation"
    "'><a href='/'>Overview</a><a href='/diagnostics' aria-current='page'>Diagnostics</a><a href='/update"
    "'>Firmware update</a></nav></div></header><main><h1>Live diagnostics</h1><p id='status' role='status"
    "'>Reading device...</p><div class='actions'><a class='button' href='/api/diagnostics' download='Pico"
    "Rem-report.json'>Download JSON report</a></div><div class='grid' id='report'></div><script>const nam"
    "es={uart_baud:'UART speed',tcp_block_bytes:'TCP transfer block',uart_hw_errors:'UART hardware errors"
    "',bulk_replies:'Bulk replies',battery_mv:'Battery voltage',uptime_ms:'Uptime',wifi_recoveries:'Wi-Fi"
    " recoveries',flash_bytes:'Flash capacity',jedec:'JEDEC ID',usb_power:'USB power',brightness:'Screen "
    "brightness'};function label(k){let v=names[k]||k.replaceAll('_',' ');return v.charAt(0).toUpperCase("
    ")+v.slice(1)}function value(k,v){if(v===null)return 'Unknown';if(typeof v==='boolean')return v?'Yes'"
    ":'No';if(k==='uart_baud')return v.toLocaleString()+' baud';if(k==='tcp_block_bytes')return v+' bytes"
    "';if(k==='battery_mv')return v+' mV';if(k==='brightness'||k==='battery_percent')return v+'%';if(k==="
    "'flash_bytes')return (v/1048576).toFixed(0)+' MiB';if(k==='uptime_ms'){let m=Math.floor(v/60000);ret"
    "urn Math.floor(m/60)+'h '+m%60+'m'}return String(v)}async function refresh(){try{if(document.hidden)"
    "return;let r=await fetch('/api/diagnostics',{cache:'no-store'});if(!r.ok)throw Error(r.status);let j"
    "=await r.json();let m=document.getElementById('report');m.replaceChildren();for(let [k,v] of Object."
    "entries(j)){let s=document.createElement('section'),h=document.createElement('h2'),d=document.create"
    "Element('dl');h.textContent=k;s.append(h,d);for(let [a,b] of Object.entries(v)){let t=document.creat"
    "eElement('dt'),x=document.createElement('dd');t.textContent=label(a);x.textContent=value(a,b);d.appe"
    "nd(t,x)}m.append(s)}document.getElementById('status').textContent='Live | '+new Date().toLocaleTimeS"
    "tring()}catch(e){document.getElementById('status').textContent='Device unavailable'}finally{setTimeo"
    "ut(refresh,5000)}}refresh()</script></main></body></html>";
#include "web_compressed.h"
static inline void pr_web_page(pr_web_t *w,const char *plain,const uint8_t *gz,size_t n){
    if(!w->gzip_ok){pr_web_response(w,200,"OK","text/html; charset=utf-8",plain);return;}
    int k=snprintf(w->reply,sizeof w->reply,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Encoding: gzip\r\nVary: Accept-Encoding\r\nContent-Length: %u\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\r\n",(unsigned)n);
    if(k<0||(size_t)k+n>sizeof w->reply){w->abort=true;return;}
    memcpy(w->reply+k,gz,n);w->reply_n=(uint16_t)(k+n);w->reply_pos=0;
}
static inline bool pr_web_eq(const char *a,size_t n,const char *b){return strlen(b)==n&&!memcmp(a,b,n);}
static inline bool pr_web_ci(const char *a,size_t n,const char *b){
    if(strlen(b)!=n)return false;
    for(size_t i=0;i<n;i++){unsigned x=(uint8_t)a[i],y=(uint8_t)b[i];if(x>='A'&&x<='Z')x+=32;if(y>='A'&&y<='Z')y+=32;if(x!=y)return false;}return true;
}
static inline bool pr_web_decimal(const char *p,size_t n,uint32_t *value){
    if(!n||n>10)return false;
    uint32_t v=0;for(size_t i=0;i<n;i++){if(p[i]<'0'||p[i]>'9'||v>(UINT32_MAX-(uint32_t)(p[i]-'0'))/10u)return false;v=v*10u+(uint32_t)(p[i]-'0');}*value=v;return true;
}
static inline bool pr_web_hex8(const char *p,size_t n,uint32_t *value){
    if(n!=8)return false;
    uint32_t v=0;for(size_t i=0;i<n;i++){unsigned c=(uint8_t)p[i],d;if(c>='0'&&c<='9')d=c-'0';else if(c>='a'&&c<='f')d=c-'a'+10;else if(c>='A'&&c<='F')d=c-'A'+10;else return false;v=v*16u+d;}*value=v;return true;
}
static inline bool pr_web_request_line(pr_web_t *w,const char **path,size_t *n,bool *post){
    const char *end=strstr(w->header,"\r\n"),*space=strchr(w->header,' ');
    if(!end||!space||space>=end)return false;
    const char *version=memchr(space+1,' ',(size_t)(end-space-1));
    if(!version||end-version!=9||(memcmp(version," HTTP/1.1",9)&&memcmp(version," HTTP/1.0",9)))return false;
    *post=pr_web_eq(w->header,(size_t)(space-w->header),"POST");
    if(!*post&&!pr_web_eq(w->header,(size_t)(space-w->header),"GET"))return false;
    *path=space+1;*n=(size_t)(version-space-1);return *n!=0;
}
/* Strict, single Content-Length and no transfer encoding. Ignore all
   trailing bytes by closing the connection after the first response. */
static inline bool pr_web_headers(pr_web_t *w){
    const char *path;size_t path_n;bool post;
    if(!pr_web_request_line(w,&path,&path_n,&post))return false;
    const char *p=strstr(w->header,"\r\n")+2;bool seen=false,binary=false,key_seen=false;uint32_t size=0;
    while(*p&&memcmp(p,"\r\n",2)){
        const char *end=strstr(p,"\r\n");if(!end||p[0]==' '||p[0]=='\t')return false;
        const char *colon=memchr(p,':',(size_t)(end-p));if(!colon)return false;
        const char *v=colon+1;while(v<end&&(*v==' '||*v=='\t'))v++;
        const char *e=end;while(e>v&&(e[-1]==' '||e[-1]=='\t'))e--;
        if(pr_web_ci(p,(size_t)(colon-p),"Transfer-Encoding"))return false;
        if(pr_web_ci(p,(size_t)(colon-p),"Content-Length")){
            if(seen||!pr_web_decimal(v,(size_t)(e-v),&size)||size>(pr_web_eq(path,path_n,"/api/prm")?PRM_MAX_FRAME:PR_UPDATE_CHUNK))return false;
            seen=true;
        }
        if(pr_web_ci(p,(size_t)(colon-p),"X-PicoRem-Key")){
            if(key_seen||!pr_web_hex8(v,(size_t)(e-v),&w->management_key))return false;
            key_seen=true;
        }
        if(pr_web_ci(p,(size_t)(colon-p),"Accept-Encoding")){
            const char *a=v;
            while(a<e){
                while(a<e&&(*a==' '||*a=='\t'||*a==','))++a;
                const char *z=a;while(z<e&&*z!=',')++z;
                const char *t=z;while(t>a&&(t[-1]==' '||t[-1]=='\t'))--t;
                if(pr_web_ci(a,(size_t)(t-a),"gzip"))w->gzip_ok=true;
                a=z;
            }
        }
        if(pr_web_ci(p,(size_t)(colon-p),"Content-Type"))binary=pr_web_eq(v,(size_t)(e-v),"application/octet-stream");
        p=end+2;
    }
    if(post&&(!seen||!binary))return false;
    if(!post&&size)return false;
    w->body_expected=(uint16_t)size;w->headers_done=true;return true;
}
static inline void pr_web_update_result(pr_web_t *w,const pr_update_t *u,const pr_update_job_t *j,unsigned status,const char *err){
    const char *detail=err?err:u->error?u->error:j&&j->error?j->error:"";
    snprintf(w->body,sizeof w->body,"{\"ok\":%s,\"state\":\"%s\",\"processing\":%s,\"received\":%lu,\"total\":%lu,\"error\":\"%s\"}",status<300?"true":"false",pr_update_name(u->state),j&&j->kind?"true":"false",(unsigned long)u->received,(unsigned long)u->image.size,detail);
    pr_web_response(w,status,status==202?"Accepted":status==200?"OK":status==409?"Conflict":"Bad Request","application/json",w->body);
}
/* Server-render the overview in the existing response buffer. Reserve a
 * bounded header prefix and move only the finished HTML into place. */
static inline void pr_web_overview(pr_web_t *w,const pr_web_status_t *s){
    char battery[20],meter[80]="",baud[24],block[20];
    if(s->battery_valid){
        unsigned level=s->battery_level>100u?100u:s->battery_level;
        snprintf(battery,sizeof battery,"%u%%",level);
        snprintf(meter,sizeof meter,"<progress max='100' value='%u' aria-label='Battery level'></progress>",level);
    }else strcpy(battery,"Unavailable");
    if(s->uart_baud)snprintf(baud,sizeof baud,"%lu baud",(unsigned long)s->uart_baud);else strcpy(baud,"Unknown");
    if(s->tcp_block)snprintf(block,sizeof block,"%u bytes",(unsigned)s->tcp_block);else strcpy(block,"Unknown");
    const unsigned reserve=256;
    int n=snprintf(w->reply+reserve,sizeof w->reply-reserve,
    "<!doctype html><html lang='en'><head><meta charset='utf-8'><meta name='viewport' content='width=devi"
    "ce-width,initial-scale=1'><link rel='icon' href='data:,'><title>PicoRem | Overview</title><style>*{b"
    "ox-sizing:border-box}html{color-scheme:dark}body{margin:0;background:#101216;color:#edf1f7;font:15px"
    "/1.5 system-ui}a{color:#a6c8ff;text-decoration:none}a:hover{text-decoration:underline}header{backgro"
    "und:#191d24;border-bottom:1px solid #303946}header div,main{max-width:920px;margin:auto;padding:18px"
    " 22px}header div{display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wr"
    "ap}.brand{font-size:21px;font-weight:750;color:#f5f8fc}nav{display:flex;flex-wrap:wrap;gap:18px;font"
    "-size:13px}nav a{color:#a8b5c7}nav [aria-current]{color:#a6c8ff;font-weight:700}h1{font-size:29px;le"
    "tter-spacing:-.8px;line-height:1.2;margin:15px 0 8px}h2{font-size:16px;margin:0 0 10px}p{margin:8px "
    "0 14px;color:#aab6c7}small,dt{color:#9ca9bc}section{background:#1c2129;border:1px solid #323b49;bord"
    "er-radius:14px;padding:17px}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%"
    "%,240px),1fr));gap:12px;margin:20px 0}.metric{font-size:32px;font-weight:730;line-height:1.2}.good,."
    "badge{color:#95e1b7}.warn{color:#f0bd7a}dl,dd{margin:0}dt{font-size:12px;margin-top:9px}dd{overflow-"
    "wrap:anywhere}.button,button{display:inline-block;border:1px solid #46566b;background:#28384f;color:"
    "#d9e8ff;padding:10px 13px;border-radius:9px;font:600 13px system-ui;cursor:pointer}.badge{font-size:"
    "12px;background:#203930;padding:5px 10px;border-radius:20px}.actions{display:flex;flex-wrap:wrap;gap"
    ":8px}progress{width:100%%;height:9px;accent-color:#a6c8ff;margin:8px 0}@media(max-width:520px){heade"
    "r div,main{padding:15px}h1{font-size:25px}}</style></head><body><header><div><a class='brand' href='"
    "/'>PicoRem</a><nav aria-label='Main navigation'><a href='/' aria-current='page'>Overview</a><a href="
    "'/diagnostics'>Diagnostics</a><a href='/update'>Firmware update</a></nav></div></header><main><span "
    "class='badge'>Wi-Fi connected</span><h1>Device overview</h1><p>RP2040 &middot; ESP32 bridge<br><smal"
    "l>Firmware 0.22.1</small></p><div class='grid'><section><h2>Battery</h2><div class='metric'>%s</div>"
    "%s<small>%s</small><dl><dt>Screen brightness</dt><dd>%u%%</dd></dl></section><section><h2>Device hea"
    "lth</h2><dl><dt>Flash storage</dt><dd class='%s'>%s</dd><dt>Touch screen</dt><dd class='%s'>%s</dd><"
    "dt>IR commands sent</dt><dd>%lu</dd></dl></section><section><h2>Wireless bridge</h2><dl><dt>UART spe"
    "ed</dt><dd>%s</dd><dt>TCP transfer block</dt><dd>%s</dd><dt>Connection</dt><dd class='good'>Online</"
    "dd></dl></section></div><a class='button' href='/api/diagnostics' download='PicoRem-report.json'>Dow"
    "nload diagnostics report</a></main></body></html>",
        battery,meter,s->usb_power?"USB power":s->battery_valid?"Battery power":"Battery reading unavailable",
        (unsigned)s->brightness,s->flash_ok?"good":"warn",s->flash_ok?"Ready":"Check flash",
        s->touch_ready?"good":"warn",s->touch_ready?"Ready":"Offline",(unsigned long)s->sent,baud,block);
    if(n<0||(size_t)n>=sizeof w->reply-reserve){pr_web_error(w,500,"Page too large");return;}
    int h=snprintf(w->reply,reserve,"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: %u\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\r\n",(unsigned)n);
    if(h<0||(unsigned)h>=reserve){pr_web_error(w,500,"Header error");return;}
    memmove(w->reply+h,w->reply+reserve,(size_t)n+1u);w->reply_n=(uint16_t)(h+n);w->reply_pos=0;
}
static inline void pr_web_route(pr_web_t *w,const pr_web_status_t *s){
    const char *path;size_t n;bool post;
    if(!pr_web_request_line(w,&path,&n,&post)){pr_web_error(w,400,"Bad Request");return;}
    if(post&&s->stop_new){pr_web_error(w,503,"Installation pending");return;}
    if(s->defer&&(post||pr_web_eq(path,n,"/api/diagnostics")||pr_web_eq(path,n,"/api/update/status"))){
        if(s->defer(w))w->deferred=true;else pr_web_error(w,503,"Application busy");
        return;
    }
    if(post){
        if(pr_web_eq(path,n,"/api/prm")){
            if(!s->management_key||w->management_key!=s->management_key||!s->rpc){pr_web_error(w,403,"Studio access denied");return;}
            size_t bytes=s->rpc(w->upload,w->body_n,w->rpc_reply,s->now);
            if(!bytes||bytes>sizeof w->rpc_reply){pr_web_error(w,400,"Invalid PRM1 request");return;}
            pr_web_binary(w,w->rpc_reply,bytes);return;
        }
        pr_update_t *u=s->update;
        if(!u||!s->storage||!s->update_job||!pr_update_active(u)||n<20||memcmp(path,"/api/update/",12)){pr_web_error(w,403,"Update not enabled");return;}
        const char *verb=path+12,*slash=memchr(verb,'/',n-12);
        if(!slash){pr_web_error(w,400,"Bad Request");return;}
        const char *t=slash+1,*tail=memchr(t,'/',(size_t)(path+n-t));
        uint32_t token,offset=0;
        if(!pr_web_hex8(t,(size_t)((tail?tail:path+n)-t),&token)||!token||token!=u->token){pr_web_error(w,403,"Invalid update code");return;}
        size_t vn=(size_t)(slash-verb);const char *err="invalid_operation";
        pr_update_job_t *j=s->update_job;
        if(pr_update_check_session(u,s->usb_power,false,s->now)){pr_update_job_clear(j);pr_web_update_result(w,u,j,400,u->error);return;}
        if(!s->flash_ok){pr_update_job_clear(j);pr_update_fail(u,"flash_unavailable");pr_web_update_result(w,u,j,400,u->error);return;}
        if(pr_web_eq(verb,vn,"cancel")&&!tail&&!w->body_n){
            pr_update_job_clear(j);pr_update_cancel(u);pr_web_update_result(w,u,j,200,NULL);return;
        }
        if(j->kind){pr_web_update_result(w,u,j,409,"update_busy");return;}
        if(pr_web_eq(verb,vn,"begin")&&!tail)err=pr_update_job_queue(j,PR_UPDATE_JOB_BEGIN,token,0,w->upload,w->body_n);
        else if(pr_web_eq(verb,vn,"chunk")&&tail&&pr_web_decimal(tail+1,(size_t)(path+n-tail-1),&offset))err=pr_update_job_queue(j,PR_UPDATE_JOB_CHUNK,token,offset,w->upload,w->body_n);
        else if(pr_web_eq(verb,vn,"finish")&&!tail&&!w->body_n)err=pr_update_job_queue(j,PR_UPDATE_JOB_FINISH,token,0,NULL,0);
        pr_web_update_result(w,u,j,err?400:202,err);return;
    }
    if(pr_web_eq(path,n,"/favicon.ico")){pr_web_response(w,204,"No Content","image/x-icon","");return;}
    if(pr_web_eq(path,n,"/api/discover")){
        pr_web_response(w,200,"OK","application/json",s->management_key?"{\"device\":\"PicoRem\",\"protocol\":\"PRM1\",\"lan_rpc\":true,\"firmware\":\"0.22.1\"}":"{\"device\":\"PicoRem\",\"lan_rpc\":false}");return;
    }
    if(pr_web_eq(path,n,"/api/diagnostics")&&s->diagnostics){
        s->diagnostics(w->body,sizeof w->body,s->now);pr_web_response(w,200,"OK","application/json",w->body);return;
    }
    if(pr_web_eq(path,n,"/diagnostics")){
        pr_web_page(w,pr_web_diagnostics_page,pr_web_diagnostics_page_gz,sizeof pr_web_diagnostics_page_gz);return;
    }
    if(pr_web_eq(path,n,"/api/update/status")&&s->update){pr_web_update_result(w,s->update,s->update_job,200,NULL);return;}
    if(pr_web_eq(path,n,"/update")){pr_web_page(w,pr_web_update_page,pr_web_update_page_gz,sizeof pr_web_update_page_gz);return;}
    if(pr_web_eq(path,n,"/api/status")){
        char battery[8],bridge[16];
        if(s->bridge_major)snprintf(bridge,sizeof bridge,"%u.%u",(unsigned)s->bridge_major,(unsigned)s->bridge_minor);else strcpy(bridge,"legacy");
        if(s->battery_valid)snprintf(battery,sizeof battery,"%u",(unsigned)s->battery_level);else strcpy(battery,"null");
        snprintf(w->body,sizeof w->body,"{\"device\":\"PicoRem\",\"host\":\"RP2040\",\"bridge\":\"%s\",\"ble_state\":%u,\"wifi\":\"connected\",\"flash_ok\":%s,\"touch_ready\":%s,\"battery_percent\":%s,\"brightness\":%u,\"profile_commands_sent\":%lu}",bridge,(unsigned)s->ble,s->flash_ok?"true":"false",s->touch_ready?"true":"false",battery,(unsigned)s->brightness,(unsigned long)s->sent);
        pr_web_response(w,200,"OK","application/json",w->body);
    }else if(pr_web_eq(path,n,"/")){
        pr_web_overview(w,s);
    }else pr_web_error(w,404,"Not Found");
}
static inline void pr_web_feed(pr_web_t *w,const uint8_t *data,size_t n,const pr_web_status_t *s){
    for(size_t i=0;i<n&&!w->reply_n&&!w->abort&&!w->deferred;i++){
        unsigned c=data[i];
        if(w->headers_done){w->upload[w->body_n++]=(uint8_t)c;if(w->body_n==w->body_expected)pr_web_route(w,s);continue;}
        if(c==0||(c<32&&c!='\r'&&c!='\n'&&c!='\t')||c==127){pr_web_error(w,400,"Bad Request");break;}
        if(w->header_n>=PR_WEB_HEADER_MAX){pr_web_error(w,431,"Request Header Fields Too Large");break;}
        w->header[w->header_n++]=(char)c;w->header[w->header_n]=0;
        if(w->header_n>=4&&!memcmp(w->header+w->header_n-4,"\r\n\r\n",4)){
            if(!pr_web_headers(w)){pr_web_error(w,400,"Bad Request");break;}
            if(!w->body_expected)pr_web_route(w,s);
        }
    }
}
/* Poll and transfer raw bytes, never block touch/key/IR tasks.
 * A send is accounted for only after its matching UART acknowledgement.
 * The bridge drains a bounded TX queue; closing is deferred until it drains. */
static inline void pr_web_service(pr_web_t *w,prb_link_t *l,uint32_t now,const pr_web_status_t *s){
    if(!l->enabled||!l->online||l->remote.wifi!=PRB_CONNECTED||!(l->remote.caps&PRB_CAP_TCP)||!l->detail.lan_seconds){
        pr_web_finish(w,now,PR_WEB_END_LINK);l->tcp_reply_ready=false;return;
    }
    if(l->tcp_reply_ready){
        l->tcp_reply_ready=false;
        const uint8_t *p=l->tcp_reply;uint16_t len=l->tcp_reply_len;
        if(l->tcp_reply_bulk){
            if(len<PRB_STATUS_SIZE+PRB_BULK_HEAD){if(w->id)w->abort=true;else pr_web_reset(w);}
            else{
                const uint8_t *d=p+PRB_STATUS_SIZE;
                uint16_t id=prb_u16(d),accepted=prb_u16(d+3);uint8_t flags=d[2];
                if(flags&PRB_BULK_GONE){pr_web_finish(w,now,PR_WEB_END_GONE);}
                else if(flags&PRB_BULK_CLOSE_ACK){
                    if(w->submitted_close&&id==w->id&&accepted==w->submitted){
                        w->reply_pos=(uint16_t)(w->reply_pos+accepted);
                        pr_web_finish(w,now,!w->abort&&w->reply_n&&w->reply_pos==w->reply_n?PR_WEB_END_OK:PR_WEB_END_ABORTED);
                    }
                    else if(w->id)w->abort=true;
                }else if(p[0]!=PRB_OK&&p[0]!=PRB_BUSY){
                    if(w->id)w->abort=true;else pr_web_reset(w);
                }else if(w->id&&id!=w->id){
                    /* An uncertain existing socket never transfers data to
                       a new generation. Ask again for the next client. */
                    pr_web_finish(w,now,PR_WEB_END_GONE);
                }else{
                    if(p[0]==PRB_BUSY)++w->busy_replies;
                    if(id&&!w->id){w->id=id;w->started=w->last_progress=now;}
                    if(accepted>w->submitted||(p[0]==PRB_OK&&accepted!=w->submitted))w->abort=true;
                    else if(accepted){w->reply_pos=(uint16_t)(w->reply_pos+accepted);w->last_progress=now;}
                    w->writable=(flags&PRB_TCP_WRITABLE)!=0;
                    if(id&&!w->reply_n&&!w->abort&&!w->deferred){
                        if(len>PRB_STATUS_SIZE+PRB_BULK_HEAD)w->last_progress=now;
                        pr_web_feed(w,d+PRB_BULK_HEAD,len-PRB_STATUS_SIZE-PRB_BULK_HEAD,s);
                        if((flags&PRB_TCP_FIN)&&!w->reply_n&&!w->deferred)w->abort=true;
                    }
                }
            }
            w->submitted=0;w->submitted_close=false;
        }else if(p[0]!=PRB_OK||len<PRB_STATUS_SIZE+PRB_TCP_HEAD){
            /* Nothing is replayed after a failed/uncertain transaction. */
            if(w->id)w->abort=true;else pr_web_reset(w);
            if(w->submitted_close||p[0]==PRB_BAD_VALUE)pr_web_finish(w,now,PR_WEB_END_ABORTED);
            w->submitted=0;w->submitted_close=false;
        }else{
            const uint8_t *d=p+PRB_STATUS_SIZE;uint16_t id=prb_u16(d);
            if(w->submitted_close){
                w->reply_pos=(uint16_t)(w->reply_pos+w->submitted);
                pr_web_finish(w,now,!w->abort&&w->reply_n&&w->reply_pos==w->reply_n?PR_WEB_END_OK:PR_WEB_END_ABORTED);
            }
            else{
                if(id!=w->id){pr_web_finish(w,now,PR_WEB_END_GONE);w->id=id;w->started=w->last_progress=now;}
                else if(w->submitted){w->reply_pos=(uint16_t)(w->reply_pos+w->submitted);w->submitted=0;w->last_progress=now;}
                w->writable=(d[2]&PRB_TCP_WRITABLE)!=0;
                if(id&&!w->reply_n&&!w->abort&&!w->deferred){
                    if(len>PRB_STATUS_SIZE+PRB_TCP_HEAD)w->last_progress=now;
                    pr_web_feed(w,d+PRB_TCP_HEAD,len-PRB_STATUS_SIZE-PRB_TCP_HEAD,s);
                    if((d[2]&PRB_TCP_FIN)&&!w->reply_n&&!w->deferred)w->abort=true;
                }
            }
        }
    }
    if(w->id&&w->reply_n&&!w->reply_timed){w->reply_ready_at=now;w->reply_timed=true;}
    if(w->id&&((uint32_t)(now-w->last_progress)>12000u||(uint32_t)(now-w->started)>30000u))w->abort=true;
    if((w->deferred&&!w->abort)||(s->stop_new&&!w->id)||l->pending||l->queued_op||l->closing||l->close_requested||l->sleeping)return;
    /* The matching UART ACK is already flow control. Don't add another
       20 ms per chunk; keep a short backoff for idle/unwritable sockets. */
    bool bulk=prb_bulk_supported(l);
    /* Modem signals pending TCP input; retain a bounded idle fallback
       for event loss, while the active transfer path remains unchanged. */
    unsigned period=!w->id?(l->modem?(l->modem_tcp_hint?5u:1000u):(bulk?10u:40u)):(w->reply_n&&!w->writable?(bulk?4u:8u):(bulk?1u:2u));
    if((uint32_t)(now-w->last_poll)<period)return;
    /* Static scratch, single owner (application loop). Keeps the 1 KB
       payload off the RP2040 stack and does not outlive request encoding. */
    static uint8_t tx[PRB_TCP_HEAD+PRB_BULK_BLOCK];memset(tx,0,PRB_TCP_HEAD);
    uint16_t n=0;bool close=false;
    if(w->id){
        prb_put16(tx,w->id);
        if(w->abort)close=true;
        else if(w->writable&&w->reply_n>w->reply_pos){
            unsigned remaining=w->reply_n-w->reply_pos;
            unsigned cap=bulk?PRB_BULK_BLOCK:PRB_TCP_TX_MAX;
            n=(uint16_t)(remaining>cap?cap:remaining);
            memcpy(tx+PRB_TCP_HEAD,w->reply+w->reply_pos,n);
            close=remaining==n;
        }
        if(close)tx[2]=PRB_TCP_CLOSE;
    }
    if(bulk?prb_request_bulk(l,tx,(uint16_t)(PRB_TCP_HEAD+n),now):prb_request(l,PRB_TCP_IO,tx,(uint8_t)(PRB_TCP_HEAD+n),now)){
        if(!w->id)l->modem_tcp_hint=false;
        w->last_poll=now;w->submitted=n;w->submitted_close=close;++w->polls;
    }
}
#endif
