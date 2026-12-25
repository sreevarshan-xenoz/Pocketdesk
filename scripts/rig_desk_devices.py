#!/usr/bin/env python3
"""A mouse and a keyboard for a throwaway headless GNOME Shell.

A headless Shell has neither, and makes a virtual one at the first event a
remote session sends: the windows hear of it too late for that event, so the
first click or key is lost to a cause no desk has. This holds a RemoteDesktop
session of its own open, with one move and one Shift, for as long as it runs.
For the rig of docs/development-setup.md section 3a-2 only: run it on the
rig's session bus, before the test, and end it with the rig.
"""

import os
import sys

from gi.repository import Gio, GLib

NAME = "org.gnome.Mutter.RemoteDesktop"
KEY_LEFTSHIFT = 42

if "PD_GNOME_RIG" not in os.environ:
    sys.exit("PD_GNOME_RIG is not set: this moves the pointer of the desktop it runs on")

bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def call(path, interface, method, args=None):
    return bus.call_sync(NAME, path, interface, method, args, None, 0, 5000, None)


(session,) = call("/org/gnome/Mutter/RemoteDesktop", NAME, "CreateSession").unpack()
SESSION = NAME + ".Session"
call(session, SESSION, "Start")
call(session, SESSION, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (1.0, 1.0)))
for down in (True, False):
    call(session, SESSION, "NotifyKeyboardKeycode", GLib.Variant("(ub)", (KEY_LEFTSHIFT, down)))
print("a mouse and a keyboard are there", flush=True)
GLib.MainLoop().run()
