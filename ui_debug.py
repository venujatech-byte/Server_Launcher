
import pyautogui as gui
import argparse
import time
from pathlib import Path

gui.FAILSAFE = True
gui.PAUSE = 0.3

parser = argparse.ArgumentParser()
parser.add_argument("action")
parser.add_argument("args", nargs="*")
cmd = parser.parse_args()

if cmd.action == "screenshot":
    Path("screenshots").mkdir(exist_ok=True)
    time.sleep(0.5)
    gui.screenshot().save("screenshots/current.png")
    print("Saved: screenshots/current.png")

elif cmd.action == "click":
    gui.click(int(cmd.args[0]), int(cmd.args[1]))

elif cmd.action == "type":
    gui.write(" ".join(cmd.args), interval=0.05)

elif cmd.action == "press":
    gui.press(cmd.args[0])

elif cmd.action == "hotkey":
    gui.hotkey(*cmd.args)

elif cmd.action == "scroll":
    gui.scroll(int(cmd.args[0]))

elif cmd.action == "move":
    gui.moveTo(int(cmd.args[0]), int(cmd.args[1]))

elif cmd.action == "size":
    print(gui.size())

else:
    parser.error("Unknown action")
