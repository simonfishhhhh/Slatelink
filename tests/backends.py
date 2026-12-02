#!/usr/bin/env python3
"""Check connections and quality arguments at the real CLI boundary using stand-in backends."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

binary = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as d:
    base = Path(d)
    def stub(name, body):
        path = base / name
        path.write_text("#!/usr/bin/env python3\nimport sys,json\nargs=sys.argv[1:]\n" + body)
        path.chmod(0o755)
    stub("ip", 'print(json.dumps([{"dev":"lo"}]))')
    stub("adb", '''if args==["devices","-l"]:
    print("List of devices attached\\nA1 device usb:1-4 model:phone\\n100.1.1.1:3333 device model:other")
''')
    for exe in ("moonlight", "scrcpy"):
        stub(exe, 'print(json.dumps(args))')
    env = dict(os.environ, PATH=d+":"+os.environ["PATH"], DISPLAY="", XDG_SESSION_TYPE="x11")
    def check(*args):
        return subprocess.run([binary,*args],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,timeout=10)
    r=check("pair","127.0.0.1","--iface","lo")
    assert json.loads(r.stdout)==["pair","127.0.0.1"],r
    r=check("desktop","127.0.0.1","--iface","lo","--usb-mbps","480","--size","1920x1080")
    args=json.loads(r.stdout)
    assert args[:3]==["stream","127.0.0.1","Desktop"] and "--absolute-mouse" in args
    assert args[args.index("--bitrate")+1]=="22000"
    r=check("android","--extend","--usb-mbps","5000","--app","com.example.viewer")
    args=json.loads(r.stdout)
    assert "--new-display=2560x1440" in args and "--start-app=com.example.viewer" in args
    assert args[args.index("--serial")+1]=="A1"
    assert check("android","--serial","100.1.1.1:3333").returncode != 0
    stub("ip", 'print(json.dumps([{"dev":"wlan0"}]))')
    assert check("desktop","127.0.0.1","--iface","lo").returncode != 0
    print("PASS desktop pairing/stream options, Android secondary display, USB-only selection, wrong-route rejection (stand-in backends).")
