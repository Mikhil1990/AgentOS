# Starts the service and the window with the made-up history, and takes the pictures.
import os, subprocess as sp, sys, time
LOOK = sys.argv[1]
sh = lambda c: sp.run(c, shell=True, capture_output=True, text=True).stdout.strip()
log = open("/tmp/err", "a+")
def service():
    p = sp.Popen(["/app/agentos-agentd"], stderr=log); time.sleep(.8); return p
def click(x, y): sh(f"xdotool mousemove {x} {y} sleep .1 click 1 sleep .1 mousemove 1199 5"); time.sleep(.9)
def size(w, h): sh(f"swaymsg output '*' resolution {w}x{h}"); time.sleep(.7)
def shot(name): sh(f"grim /out/{name}-{LOOK}.png")
s = service(); sh(f"busctl --user call org.agentos.Agent1 /org/agentos/Agent1 org.agentos.Agent1 SetLook s {LOOK}"); s.terminate(); s.wait(20)
sp.run([sys.executable, "/s/seed.py"], check=True); s = service()
w = sp.Popen(["/app/agentos"], stderr=log); time.sleep(3.5)
def text(t): sh(f"xdotool type --delay 20 '{t}'"); time.sleep(.5)
def down(): sh("xdotool mousemove 740 600 click --repeat 30 5 mousemove 1199 5"); time.sleep(.7)
size(1200, 1390); click(140, 160); click(505, 142); shot("process")
# The list; then the buttons of its first card, and the steps of its last one.
size(1200, 1800); click(80, 1639); shot("workflows")
click(498, 1641); size(1200, 1700); shot("steps")
click(80, 1539); click(571, 370); size(1200, 1300); shot("runs")
click(80, 1140); click(419, 370); click(600, 297); text("https://jobs.example/baker"); click(438, 490); shot("run")
click(80, 1140); click(498, 370); size(1200, 1420); shot("editor")
click(735, 220); size(1200, 1000); click(1045, 351); shot("versions")
size(1200, 1130); click(80, 1093); shot("settings")
# Last, because the model is awake by then.
size(1200, 1130); click(87, 76); shot("home")
# A request that is stuck now: a real one that waits, with the steps of the form in it.
size(1200, 1010); click(600, 309); text("Apply for the gardener job on jobs.example"); sh("xdotool key Return"); time.sleep(4)
sp.run([sys.executable, "/s/live.py"], check=True); click(505, 142); shot("stuck")
log.seek(0); print(log.read()[-600:]); w.kill(); s.terminate(); s.wait(20)
