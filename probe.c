#define _GNU_SOURCE
#include <unistd.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>
ssize_t readlink(const char *p,char *b,size_t n){
 ssize_t r=syscall(SYS_readlink,p,b,n);
 const char *m=getenv("PROBE");
 if(!m || strcmp(p,"/proc/self/exe") || r<=0 || r>=n) return r;
 b[r]=0;
 if(strcmp(b,getenv("COPY_PATH"))) return r;
 if(!strcmp(m,"lookup")){errno=EACCES;return -1;}
 if(!strcmp(m,"missing") && r+8<n){memcpy(b+r,".missing",8);return r+8;}
 if(!strcmp(m,"deleted")){if(unlink(b))abort();return syscall(SYS_readlink,p,b,n);}
 if(!strcmp(m,"denied") && chmod(b,0600))abort();
 return r;
}
