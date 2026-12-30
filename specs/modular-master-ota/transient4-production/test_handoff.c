#include "handoff.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
static uint32_t crc32(const uint8_t *p,size_t n){uint32_t c=UINT32_MAX;for(size_t i=0;i<n;i++){c^=p[i];for(unsigned j=0;j<8;j++)c=(c>>1)^((0u-(c&1u))&0xedb88320u);}return ~c;}
static void seal(uint8_t b[300]){uint32_t c=crc32(b,296);for(unsigned i=0;i<4;i++){b[296+i]=(uint8_t)c;c>>=8;}}
int main(int argc,char **argv){
 assert(argc==2||argc==3);FILE *f=NULL;assert(!fopen_s(&f,argv[1],"rb")&&f);
 uint8_t b[300],bad[300];assert(fread(b,1,300,f)==300&&fgetc(f)==EOF);fclose(f);tr4_handoff h;
 assert(tr4_handoff_decode(b,sizeof b,&h)&&h.generation==3&&h.boot_floor==19&&h.old_sequence==7&&h.old_epoch==2&&h.clock_floor==1800000000&&h.old.bytes==0x240000&&h.main.bytes==0x250000&&h.recovery.bytes==0xbb000&&!strcmp(h.old_version,"2.5.11"));
 tr4_journal j={.generation=3,.phase=TR4_J_RECOVERY_STAGED};memset(j.id,1,16);memset(j.binding,2,32);assert(tr4_handoff_matches_journal(&h,&j));j.phase=TR4_J_COMPLETE;assert(!tr4_handoff_matches_journal(&h,&j));j.phase=TR4_J_RECOVERY_STAGED;j.binding[0]^=1;assert(!tr4_handoff_matches_journal(&h,&j));
 for(size_t i=0;i<300;i++){memcpy(bad,b,300);bad[i]^=1;assert(!tr4_handoff_decode(bad,300,&h)&&!h.generation);}
 memcpy(bad,b,300);bad[239]='x';seal(bad);assert(!tr4_handoff_decode(bad,300,&h));
 memcpy(bad,b,300);memset(bad+64,0xff,8);seal(bad);assert(!tr4_handoff_decode(bad,300,&h));
 memcpy(bad,b,300);memset(bad+128,0xff,4);seal(bad);assert(!tr4_handoff_decode(bad,300,&h));
 memcpy(bad,b,300);memcpy(bad+128,bad+92,36);seal(bad);assert(tr4_handoff_decode(bad,300,&h)&&h.main.bytes==h.old.bytes&&!memcmp(h.main.sha256,h.old.sha256,32));
 bad[128]^=0x10;seal(bad);assert(!tr4_handoff_decode(bad,300,&h));
 if(argc==3){
  uint8_t blob[TR4_PROVISION_MAX],mac[6]={0x10,0xbd,0xa3,0x92,0xc4,0x4c};tr4_provision_view p;
  f=NULL;assert(!fopen_s(&f,argv[2],"rb")&&f);size_t n=fread(blob,1,sizeof blob,f);assert(fgetc(f)==EOF);fclose(f);
  assert(tr4_provision_decode(blob,n,mac,&p)&&p.port&&p.bootloader_bytes==22368&&p.host.len&&p.ca.len&&p.cert.len&&p.key.len);
  mac[5]^=1;assert(!tr4_provision_decode(blob,n,mac,&p)&&!p.device_signing);mac[5]^=1;
  assert(!tr4_provision_decode(blob,n-1,mac,&p));blob[100]^=1;assert(!tr4_provision_decode(blob,n,mac,&p));blob[100]^=1;
  blob[283]=0xff;blob[284]=0xff;uint32_t c=crc32(blob,n-4);for(unsigned i=0;i<4;i++){blob[n-4+i]=(uint8_t)c;c>>=8;}assert(!tr4_provision_decode(blob,n,mac,&p));
  volatile uint8_t *wipe=blob;for(size_t i=0;i<sizeof blob;i++)wipe[i]=0;
  puts("actual synthetic Rust provision parsed on C side; wrong MAC, truncation, CRC and bounds rejected");
 }
 puts("production handoff C decode matches Rust canonical non-secret fixture; negative tests passed");return 0;
}
