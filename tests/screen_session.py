#!/usr/bin/env python3
"""Exercise the actual CLI against an isolated X server. Requires Tk, Pillow, Xvfb."""
import base64
from contextlib import ExitStack
from io import BytesIO
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tkinter as tk
from PIL import Image

binary = str(Path(sys.argv[1]).resolve())


def spawn(stack, args, **kw):
    p = subprocess.Popen(args, **kw)
    def stop():
        if p.poll() is None:
            p.terminate()
            try:
                p.wait(timeout=3)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
    stack.callback(stop)
    return p


with ExitStack() as stack:
    server = spawn(stack, [os.getenv("XVFB", "Xvfb"), "-displayfd", "1", "-screen", "0",
                           "640x480x24", "-nolisten", "tcp"], stdout=subprocess.PIPE, text=True)
    display = server.stdout.readline().strip()
    assert display.isdigit(), "Xvfb 启动失败"
    os.environ.update(DISPLAY=":" + display, XDG_SESSION_TYPE="x11", SDL_AUDIODRIVER="dummy",
                      LIBGL_ALWAYS_SOFTWARE="1")
    gui = tk.Tk()
    gui.overrideredirect(True)
    gui.geometry("640x480+0+0")
    gui.configure(bg="#113355")
    gui.bind("<ButtonRelease-1>", lambda _: gui.configure(bg="#226644"))
    gui.update()
    agent = spawn(stack, [binary, "agent", "serve"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                  text=True)

    def rpc(op, **fields):
        agent.stdin.write(json.dumps({"id": 8, "op": op, **fields}) + "\n")
        agent.stdin.flush()
        result = json.loads(agent.stdout.readline())
        assert result["id"] == 8
        return result

    def pixel():
        reply = rpc("frame")["result"]
        img = Image.open(BytesIO(base64.b64decode(reply["data"])))
        assert img.size == (640, 480)
        return img.getpixel((320, 240))

    assert (rpc("info")["result"]["height"], pixel()) == (480, (17, 51, 85))
    assert not rpc("click", x=640, y=480)["ok"]
    assert rpc("click", x=320, y=240)["ok"]
    for _ in range(10):
        gui.update()
        time.sleep(0.01)
    assert pixel() == (34, 102, 68)
    print("PASS X11 screen dimensions, PNG pixels, JSONL framing, coordinate rejection, "
          "and an actual press/release delivered to a second process.", flush=True)

    if "--srt" in sys.argv[2:]:
        import socket
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
            probe.bind(("127.0.0.1", 0))
            port = str(probe.getsockname()[1])
        with tempfile.NamedTemporaryFile("w") as key:
            key.write("test-only-srt-42")
            key.flush()
            player = spawn(stack, [binary, "ios", "--iface", "lo", "--port", port, "--key-file", key.name])
            for _ in range(100):
                sockets = Path("/proc/net/udp").read_text().splitlines()[1:]
                if any(line.split()[1] == f"0100007F:{int(port):04X}" for line in sockets):
                    break
                time.sleep(0.05)
            else:
                raise AssertionError(f"SRT 端口未就绪，接收进程状态 {player.poll()}")
            sender = spawn(stack, ["ffmpeg", "-nostdin", "-v", "error", "-re", "-f", "lavfi", "-i",
                "color=red:size=320x240:rate=25", "-t", "5", "-c:v", "libx264", "-threads", "1", "-preset",
                "ultrafast", "-tune", "zerolatency", "-g", "12", "-f", "mpegts",
                f"srt://127.0.0.1:{port}?mode=caller&passphrase=test-only-srt-42&pbkeylen=16&latency=60000"])
            deadline = time.monotonic() + 6
            while time.monotonic() < deadline:
                r,g,b = pixel()
                if r > 220 and g < 25 and b < 25:
                    break
                time.sleep(0.1)
            else:
                raise AssertionError("SRT 视频没有出现在 X11 桌面")
            print("PASS AES-encrypted MPEG-TS/SRT loopback, H.264 decode, presentation, and capture of the video pixel.")
