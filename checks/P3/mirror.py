"""Verify operator-mirrored production refs without writing to the registry."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys

mirror=os.environ.get("IMAGE_MIRROR","").rstrip("/")
provider=os.environ.get("DID_LOGIN_IMAGE","")
if not mirror or not provider:
    print("P3-01 pending: IMAGE_MIRROR and the mirrored DID_LOGIN_IMAGE are required")
    sys.exit(77)
if not re.fullmatch(r"[a-z0-9.-]+(?::[0-9]+)?(?:/[a-z0-9._-]+)*",mirror) or not re.fullmatch(re.escape(mirror)+r"/did-login:[A-Za-z0-9._-]+@sha256:[0-9a-f]{64}",provider):
    sys.exit("P3-01 invalid configured mirror reference")
images=json.loads(Path("deploy/images.json").read_text())
refs=[f"{mirror}/{name}:{pin['version']}@{pin['digest']}" for name,pin in images.items()]
for ref in [*refs,provider]:
    subprocess.run(["docker","pull",ref],check=True)
print("P3-01 pulled every configured version and digest from the operator mirror")
