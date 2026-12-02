#!/usr/bin/python3
"""Check the portal adapter's frame conversion and scaled input with a GStreamer test source."""
import base64
import io
from pathlib import Path
import runpy
from PIL import Image
api = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts/wayland-agent"))
Portal, Gst = api["Portal"], api["Gst"]
Gst.init(None)
p = Portal.__new__(Portal)
p.pipeline = Gst.parse_launch("videotestsrc pattern=red is-live=true ! "
    "video/x-raw,format=RGB,width=321,height=240 ! appsink name=sink drop=true max-buffers=1 sync=false")
p.closed = False
p.sink = p.pipeline.get_by_name("sink")
p.node, p.logical_size = 7, (160,120)
events = []
p.pointer = lambda *args: events.append(args)
p.pipeline.set_state(Gst.State.PLAYING)
try:
    frame=p.dispatch({"op":"frame"})
    img=Image.open(io.BytesIO(base64.b64decode(frame["data"])))
    assert img.size==(321,240)
    assert img.getpixel((320,239))==(255,0,0)
    p.dispatch({"op":"click","x":160,"y":119})
    assert events[0][2:]==(7,80,59.75)
    assert [e[-1] for e in events[1:]]==[1,0]
    print("PASS GStreamer RGB row padding, PNG pixels and portal logical-coordinate conversion (mock pointer).")
finally:
    p.pipeline.set_state(Gst.State.NULL)
