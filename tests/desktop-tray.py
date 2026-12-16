#!/usr/bin/python3
"""Check the Linux tray via a private StatusNotifierWatcher and a clean profile.

Run /usr/bin/python3 tests/desktop-tray.py [--binary PATH] with python3-dbus
and the dependencies of desktop-scale.py.
"""
import argparse
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from time import monotonic, sleep


def check_menu(menu, expected, *, language_changed=False):
    deadline = monotonic() + 5
    while True:
        # GNOME first requests only the item types. The labels must already be
        # usable if its subsequent GetGroupProperties request is cancelled.
        _, (_, _, children) = menu.GetLayout(0, -1, ["type", "children-display"])
        ids = [item[0] for item in children]
        labels = [str(item[1].get("label", "")) for item in children]
        if labels == expected:
            break
        # Only the language change is asynchronous. Never retry the first layout.
        if not language_changed or monotonic() >= deadline:
            raise AssertionError(("GNOME initial layout", expected, labels))
        sleep(.05)
    _, (_, _, full) = menu.GetLayout(0, -1, [])
    properties = dict(menu.GetGroupProperties(ids, []))
    if [item[1].get("label") for item in full] != expected or [
        properties.get(key, {}).get("label") for key in ids
    ] != expected:
        raise AssertionError(("Inconsistent menu labels", full, properties))
    print("OK", *labels, flush=True)
    return ids


def run(binary, profile):
    bus = dbus.SessionBus()
    watcher_name = "org.kde.StatusNotifierWatcher"

    class Watcher(dbus.service.Object):
        registered = None

        @dbus.service.method(watcher_name, in_signature="s", out_signature="", sender_keyword="sender")
        def RegisterStatusNotifierItem(self, path, sender):
            self.registered = sender, path

    watcher = Watcher(dbus.service.BusName(watcher_name, bus), "/StatusNotifierWatcher")
    with ui["launch"](binary, profile) as app:
        deadline = monotonic() + 25
        while watcher.registered is None and monotonic() < deadline:
            GLib.MainContext.default().iteration(False)
            sleep(.01)
        if not watcher.registered:
            raise AssertionError("No tray icon registered")
        sender, path = watcher.registered
        item = bus.get_object(sender, path)
        menu_path = item.Get("org.kde.StatusNotifierItem", "Menu", dbus_interface=dbus.PROPERTIES_IFACE)
        menu = dbus.Interface(bus.get_object(sender, menu_path), "com.canonical.dbusmenu")
        check_menu(menu, ["Открыть", "Закрыть"])
        ui["find"]("Перейти к вакансиям")
        ui["find"]("Настройки", button=True).do_action(0)
        # WebKit exposes the collapsed selector with its current language.
        language = ui["find"]("Язык интерфейса Русский")
        ui["type_number"](language, "e")
        ui["find"]("Settings")
        open_id, close_id = check_menu(menu, ["Open", "Close"], language_changed=True)
        menu.Event(open_id, "clicked", 0, 0)
        ui["find"]("Settings")
        menu.Event(close_id, "clicked", 0, 0)
        if app.wait(timeout=10) != 0:
            raise AssertionError("Tray exit failed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    args = parser.parse_args()
    if "CA_TRAY_TEST_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory() as runtime:
            env = dict(os.environ, CA_TRAY_TEST_SESSION="1", XDG_RUNTIME_DIR=runtime, HOME=runtime)
            for key in ("AT_SPI_BUS_ADDRESS", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
                env.pop(key, None)
            command = ["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, *sys.argv]
            sys.exit(subprocess.run(command, env=env).returncode)
    import dbus.service
    from dbus.mainloop.glib import DBusGMainLoop
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    DBusGMainLoop(set_as_default=True)
    ui = runpy.run_path(str(Path(__file__).with_name("desktop-scale.py")), {"Atspi": Atspi, "GLib": GLib})
    with tempfile.TemporaryDirectory() as directory:
        run(args.binary.resolve(), Path(directory))
