"""Synthetic native input and real compositor screenshots in private namespaces."""
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import time

from PIL import Image, ImageChops

host = os.environ | {"WAYLAND_DISPLAY": "bd-host"}
nested = os.environ | {"WAYLAND_DISPLAY": "bd-dragon-1"}
logs = Path(os.environ["LOGS"])
target = Path(os.environ["TARGET"])
comp = os.environ["COMPPID"]
assert Path(os.environ["WORK"]).name.startswith("bd-player-smoke.")
assert os.environ["BD_PLAYER_TEST"] == "private"


def wait(check, label):
    for _ in range(100):
        try:
            result = check()
            if result:
                return result
        except (ValueError, OSError, KeyError):
            pass
        time.sleep(.1)
    raise RuntimeError(label)


def snapshot():
    for pid in Path(f"/proc/{comp}/task/{comp}/children").read_text().split():
        env = dict(x.split(b"=",1) for x in Path(f"/proc/{pid}/environ").read_bytes().split(b"\0") if b"=" in x)
        path, token = env.get(b"BD_CONTROL_SOCKET"), env.get(b"BD_CONTROL_TOKEN")
        if not path or not token:
            continue
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(1)
            s.connect(path)
            s.sendall((json.dumps({"version":1,"token":token.decode(),"action":{"kind":"snapshot"}})+"\n").encode())
            return json.loads(s.makefile("rb").readline())
    return None


def capture(name):
    path=logs/(name+".png")
    subprocess.run([target/"debug/examples/appearance-capture",path],env=nested,check=True,timeout=5)
    return path


def command(name,*args):
    subprocess.run([target/"debug/examples/overview-input",name,*map(str,args)],env=host,check=True,timeout=4)
    time.sleep(.25)


def input_click(x,y):
    command("click",x,y)


state=wait(lambda: (s if (s:=snapshot()) and len(s.get("windows",[]))==1 else None),"music player mapped")
assert state["windows"][0].get("geometry")
time.sleep(1)
first=capture("folder-initial")
# Query only the synthetic nested compositor window in the private KWin.
query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
time.sleep(.3)
input_click(720,835)
info=query.communicate(timeout=3)[0].decode()
assert '"caption" s "Baby Dragon nested compositor"' in info
g={k:float(re.search(rf'"{k}" d (-?[0-9.]+)',info)[1]) for k in ("x","y","width","height")}
assert g["width"]==state["output_width"]
offset=(g["x"],g["y"]+g["height"]-state["output_height"])
geom=state["windows"][0]["geometry"]
command("motion",offset[0]+geom["x"]+geom["width"]//2,offset[1]+geom["y"]+300)
first=capture("folder")
# The inline header menu opens File/Queue/Playback without a second bar.
input_click(offset[0]+geom["x"]+24,offset[1]+geom["y"]+21)
input_click(offset[0]+geom["x"]+62,offset[1]+geom["y"]+21)
opened=capture("folder-more")
input_click(offset[0]+geom["x"]+geom["width"]//2,offset[1]+geom["y"]+300)
dismissed=capture("folder-dismissed")
with Image.open(first) as a, Image.open(opened) as b, Image.open(dismissed) as c:
    a,b,c=[x.convert("RGB") for x in (a,b,c)]
    box=(geom["x"]+40,geom["y"]+45,geom["x"]+260,geom["y"]+115)
    assert ImageChops.difference(a.crop(box),b.crop(box)).getbbox(), "inline header menu did not open"
    assert not ImageChops.difference(a.crop(box),c.crop(box)).getbbox(), "inline header menu did not dismiss"

# Select the first regular queue tab in the unified header and inspect Queue actions.
input_click(offset[0]+geom["x"]+150,offset[1]+geom["y"]+21)
queue=capture("queue")
input_click(offset[0]+geom["x"]+24,offset[1]+geom["y"]+21)
input_click(offset[0]+geom["x"]+112,offset[1]+geom["y"]+21)
queue_menu=capture("queue-more")
with Image.open(first) as a, Image.open(queue) as b, Image.open(queue_menu) as c:
    a,b,c=[x.convert("RGB") for x in (a,b,c)]
    tracks=(300,50,850,230)
    menu=(geom["x"]+85,geom["y"]+45,geom["x"]+310,geom["y"]+180)
    assert ImageChops.difference(a.crop(tracks),b.crop(tracks)).getbbox(), "queue tab did not switch"
    assert ImageChops.difference(b.crop(menu),c.crop(menu)).getbbox(), "contextual Queue menu did not open"
input_click(offset[0]+geom["x"]+150,offset[1]+geom["y"]+96)
rename=capture("queue-rename")
with Image.open(queue) as a, Image.open(rename) as b:
    a,b=[x.convert("RGB") for x in (a,b)]
    assert ImageChops.difference(a.crop((265,45,680,95)),b.crop((265,45,680,95))).getbbox(), "inline queue rename did not open"
command("escape")
cancelled=capture("queue-cancelled")
with Image.open(queue) as a, Image.open(cancelled) as b:
    a,b=[x.convert("RGB") for x in (a,b)]
    assert not ImageChops.difference(a.crop((280,100,680,160)),b.crop((280,100,680,160))).getbbox(), "Escape did not cancel queue rename"
assert json.loads((Path(os.environ["WORK"])/"config/bd-player/session.json").read_text())["queues"][0]["name"] == "Favorites"
# Search and folders are contextual in the unified header; both return the same library layout.
input_click(offset[0]+geom["x"]+geom["width"]-132,offset[1]+geom["y"]+21)
time.sleep(.35)
search=capture("search-revealed")
command("escape")
time.sleep(.35)
search_closed=capture("search-closed")
with Image.open(search) as a, Image.open(search_closed) as b:
    assert ImageChops.difference(a.convert("RGB").crop((geom["x"]+geom["width"]-360,geom["y"]+4,geom["x"]+geom["width"]-110,geom["y"]+40)),b.convert("RGB").crop((geom["x"]+geom["width"]-360,geom["y"]+4,geom["x"]+geom["width"]-110,geom["y"]+40))).getbbox(), "search did not reveal"
input_click(offset[0]+geom["x"]+20,offset[1]+geom["y"]+62)
time.sleep(.45)
collapsed=capture("folders-collapsed")
with Image.open(search_closed) as a, Image.open(collapsed) as b:
    assert ImageChops.difference(a.convert("RGB").crop((45,50,240,260)),b.convert("RGB").crop((45,50,240,260))).getbbox(), "folders did not collapse"
print("PASS native music player, unified header, inline menus, cancelled queue rename, contextual search and folder toggle")
