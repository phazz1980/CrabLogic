import re, subprocess, hashlib
from pathlib import Path
root=Path.cwd(); b=root/'.m/tvr6'; out=root/'.m/tvh6';out.mkdir(exist_ok=True)
ninja=(b/'build.ninja').read_text()
m=re.search(r'^build crab_transient4_receiver\.elf:[^\n]*? (CMakeFiles/[^|\n]+)\|[^\n]*\n((?:  [^\n]*\n)+)',ninja,re.M)
assert m
objects=m.group(1).strip(); variables=dict(line.strip().split(' = ',1) for line in m.group(2).splitlines() if ' = ' in line)
flags=variables['FLAGS']+' '+variables['LINK_FLAGS']
flags=flags.replace((b/'crab_transient4_receiver.map').as_posix(),(out/'handshake.map').as_posix())
rsp=out/'handshake.rsp'
rsp.write_text(objects+' '+(root/'.m/authority.c.obj').as_posix()+' '+(root/'.m/esp_authority.c.obj').as_posix()+' '+(root/'.m/grant.c.obj').as_posix()+' '+(root/'.m/esp_grant.c.obj').as_posix()+' '+(root/'.m/handshake.c.obj').as_posix()+' '+(root/'.m/esp_sign.c.obj').as_posix()+' '+(root/'.m/esp_preflight.c.obj').as_posix()+' '+variables['LINK_PATH']+' '+variables['LINK_LIBRARIES'])
compiler=root/'.embuild/espressif/tools/riscv32-esp-elf/esp-13.2.0_20240530/riscv32-esp-elf/bin/riscv32-esp-elf-g++.exe'
elf=out/'handshake.elf'
subprocess.run([str(compiler),*flags.split(),'-Wl,--undefined=tr4_esp_read_authorized','-Wl,--undefined=tr4_esp_protected_reader','-Wl,--undefined=tr4_esp_grant_begin','-Wl,--undefined=tr4_esp_grant_verify','-Wl,--undefined=tr4_handshake_provider_init','-Wl,--undefined=tr4_handshake_provider_preflight','-Wl,--undefined=tr4_handshake_provider_post_connect','-Wl,--undefined=tr4_esp_sign_digest','-Wl,--undefined=tr4_esp_preflight_candidate','@'+str(rsp),'-o',str(elf)],cwd=b,check=True)
py=root/'.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe'
bin=out/'handshake.bin'
subprocess.run([str(py),str(root/'.embuild/espressif/esp-idf/v5.3.3/components/esptool_py/esptool/esptool.py'),'--chip','esp32c6','elf2image','--flash_mode','dio','--flash_freq','80m','--flash_size','4MB','--elf-sha256-offset','0xb0','--min-rev-full','0','--max-rev-full','99','-o',str(bin),str(elf)],check=True)
for path in (bin,elf,out/'handshake.map'):
 print(path.name,path.stat().st_size,hashlib.sha256(path.read_bytes()).hexdigest())
