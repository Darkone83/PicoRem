/* Optional cross-language validation, compiled against the unchanged
   RP2040 r0.18.1 source tree. No hardware access and no transmissions. */
#include <stdio.h>
#include "pdp4_layout.h"
int main(int argc,char **argv){
 if(argc!=2)return 2;
 FILE *f=fopen(argv[1],"rb");if(!f)return 3;
 static uint8_t b[PDP_MAX_BYTES+1];
 size_t n=fread(b,1,sizeof b,f);fclose(f);
 pdp4_view_t view;
 if(!pdp4_parse(b,n,&view)){fprintf(stderr,"Firmware rejected Rust PDP4 fixture\n");return 1;}
 printf("Firmware accepted Rust PDP4 fixture: %zu bytes, %u widgets, %u pages, %u icons\n",n,view.widget_count,view.page_count,view.icon_count);
 return 0;
}
