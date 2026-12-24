/* Generate a synthetic PRM1 recovery transcript against the unchanged
 * RP2040 RC2 r0.18.1 firmware headers. Usage:
 * cc -std=c11 -I<RP2040>/src make-recovery-replay.c -o replay
 * ./replay <Python PDP2 image> <Python PDP3 image> > firmware-recovery-replay.bin
 * The third installed image is the firmware's own PDP4 demo.
 * No flash operations, USB devices or private user data are involved. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include "pdp4_layout.h"
#include "pdp4_demo.h"

static pdp_directory_t directory;
static prm_parser_t parser;
static uint8_t images[2][PDP_MAX_BYTES];
static unsigned request_id = 1;

static uint16_t dispatch(uint8_t op, const uint8_t *b, size_t n, uint32_t now,
                         uint8_t *out, size_t *extra, void *context) {
    (void)now; (void)context;
    if (op == PRM_PROFILE_READ) return pdp_read_chunk(&directory, b, n, out, extra);
    assert(op == PRM_GET_PROFILE_LIST && n == 1);
    /* Same GET_PROFILE_LIST record serialization as firmware main.c. */
    out[0]=directory.count; out[1]=directory.capacity; out[2]=directory.selected;
    out[3]=255; *extra=4;
    for (unsigned i=b[0]; i<directory.capacity; ++i) if(directory.entries[i].used) {
        const pdp_view_t *v=&directory.entries[i].view; uint8_t *q=out+4;
        out[3]=(i+1<directory.capacity)?(uint8_t)(i+1):255;
        q[0]=(uint8_t)i; q[1]=v->kind; prm_put16(q+2,v->count);
        prm_put32(q+4,v->generation); prm_put32(q+8,v->crc); prm_put32(q+12,v->len);
        memcpy(q+16,v->id,16); memcpy(q+32,v->name,32);
        *extra=68; break;
    }
    return PRM_OK;
}
static void emit_block(const uint8_t *p,size_t n) {
    uint8_t length[2]; prm_put16(length,(uint16_t)n);
    assert(fwrite(length,1,2,stdout)==2);
    assert(fwrite(p,1,n,stdout)==n);
}
static void send(uint8_t op,const uint8_t *payload,size_t n) {
    uint8_t frame[PRM_MAX_FRAME],reply[PRM_REPLY_MAX];
    prm_context_t ctx={.profile=dispatch,.profile_caps=PRM_CAP_MULTI|PRM_CAP_PROFILE_READ|PRM_CAP_PROFILE};
    memcpy(frame,"PRM1",4); frame[4]=1; frame[5]=op;
    prm_put16(frame+6,0); prm_put32(frame+8,request_id++);prm_put32(frame+12,(uint32_t)n);
    if(n)memcpy(frame+16,payload,n);
    prm_put32(frame+16+n,prm_crc32(frame,16+n));
    size_t got=0;
    for(size_t i=0;i<n+20;++i) {
        size_t result=prm_feed(&parser,frame[i],request_id, &ctx,reply);
        if(result) { assert(i==n+19 && !got); got=result; }
    }
    assert(got && prm_get16(reply+16)==PRM_OK);
    emit_block(frame,n+20);emit_block(reply,got);
}
static void slot(unsigned index,const uint8_t *blob,size_t n) {
    pdp_entry_t *e=&directory.entries[index];
    assert(pdp_installed_parse(blob,n,&e->view));
    e->used=true; e->generation=e->view.generation=index+1;
    ++directory.count;
}
static void list(void) {
    uint8_t cur=0;
    send(PRM_GET_PROFILE_LIST,&cur,1);
    cur=1;send(PRM_GET_PROFILE_LIST,&cur,1);
    cur=8;send(PRM_GET_PROFILE_LIST,&cur,1);
}
int main(int argc,char **argv) {
    assert(argc==3);
    directory.capacity=24;directory.selected=7;
    for(unsigned i=0;i<2;++i) {
        FILE *f=fopen(argv[i+1],"rb");assert(f);
        size_t n=fread(images[i],1,sizeof images[i],f);assert(n>0 && feof(f));
        fclose(f);slot(i?7:0,images[i],n);
    }
    slot(23,pdp4_demo,sizeof pdp4_demo);
    send(PRM_GET_INFO,NULL,0);list();
    for(unsigned i=0;i<directory.capacity;++i) if(directory.entries[i].used) {
        const pdp_view_t *v=&directory.entries[i].view;
        for(uint32_t off=0;off<v->len;off+=PDP_CHUNK_BYTES) {
            uint8_t q[27];q[0]=(uint8_t)i;prm_put32(q+1,v->generation);
            memcpy(q+5,v->id,16);prm_put32(q+21,off);
            uint32_t n=v->len-off;prm_put16(q+25,(uint16_t)(n>PDP_CHUNK_BYTES?PDP_CHUNK_BYTES:n));
            send(PRM_PROFILE_READ,q,sizeof q);
        }
    }
    list();
    return 0;
}
