#include "journal.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
static void file(const char *dir,const char *name,uint8_t *b,size_t n){
 char path[512];assert(snprintf(path,sizeof(path),"%s/%s",dir,name)>0);FILE *f=NULL;
 assert(!fopen_s(&f,path,"rb")&&f);assert(fread(b,1,n,f)==n&&fgetc(f)==EOF);fclose(f);
}
int main(int argc,char **argv){
 assert(argc==2);uint8_t raw[56],b[4096],expect[4096],encoded[56];tr4_anchor a,next;tr4_journal j,nj;
 file(argv[1],"ready.anchor",raw,56);assert(tr4_decode_anchor(raw,56,&a));file(argv[1],"ready.a",b,4096);assert(tr4_decode_record(b,4096,&a,&j));
 static const char *names[]={"writing.b","main_staged.a","trial.b"},*anchors[]={"writing.anchor","main_staged.anchor","trial.anchor"};
 for(unsigned i=0;i<3;i++){
  assert(tr4_lab_next_record(&a,&j,(tr4_jphase)(TR4_J_MAIN_WRITING+i),42,b,&next,&nj));
  file(argv[1],names[i],expect,4096);assert(!memcmp(b,expect,4096));
  file(argv[1],anchors[i],raw,56);assert(tr4_lab_encode_anchor(&next,encoded)&&!memcmp(raw,encoded,56));
  a=next;j=nj;
 }
 assert(!tr4_lab_next_record(&a,&j,TR4_J_COMPLETE,43,b,&next,&nj));
 puts("C successor writer matches Rust Store full 4096-byte records and CTA1 anchors (all three phases).");
}
