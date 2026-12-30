import json,re,subprocess
from pathlib import Path
root=Path.cwd()
p=root/'specs/modular-master-ota/transient4-handshake'
g=root/'specs/modular-master-ota/transient4-grant'
a=root/'specs/modular-master-ota/transient4-authority'
r=root/'specs/modular-master-ota/transient4-receiver'
entries=json.loads((root/'.m/tvr6/compile_commands.json').read_text())
e=next(x for x in entries if x['file'].replace('\\','/').endswith('/main/device.c'))
for src in ('handshake.c','esp_sign.c','esp_preflight.c'):
    cmd=e['command']
    cmd=re.sub(r'-o\s+(?:"[^"]+"|\S+)',f'-fstack-usage -o "{root.as_posix()}/.m/{src}.obj"',cmd,count=1)
    # File argument last from CMake compile database.
    cmd=cmd.replace(e['file'],str(p/src).replace('\\','/'))
    if src not in cmd: raise RuntimeError(cmd)
    cmd+=f' -I"{p.as_posix()}" -I"{r.as_posix()}" -I"{a.as_posix()}" -I"{g.as_posix()}"'
    subprocess.run(cmd,cwd=e['directory'],check=True)
