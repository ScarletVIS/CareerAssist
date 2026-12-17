#!/usr/bin/python3
"""Exercise actual wheel events and scheduled-source polling in a Linux build.

Run /usr/bin/python3 tests/desktop-scroll.py [--binary PATH] with the dependencies
of desktop-scale.py. All searches use a temporary profile and a future deadline.
"""
import argparse
import ctypes
import importlib.util
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
from time import sleep


def wheel(*steps):
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    if not display:
        raise RuntimeError("Xvfb is unavailable")
    try:
        xtest.XTestFakeMotionEvent(display, -1, 600, 420, 0)
        for count in steps:
            button = 5 if count > 0 else 4
            for _ in range(abs(count)):
                xtest.XTestFakeButtonEvent(display, button, 1, 40)
                xtest.XTestFakeButtonEvent(display, button, 0, 0)
        x11.XSync(display, 0)
    finally:
        x11.XCloseDisplay(display)
    sleep(.4)  # Allow the web process to finish handling input before measuring.


def position(name="Source 16"):
    return scale.find(name).get_extents(Atspi.CoordType.WINDOW).y


def run(binary, profile):
    with scale.launch(binary, profile):
        scale.find("Перейти к вакансиям", "Go to vacancies", "Go to jobs")
    db = profile / "app.careerassist.desktop/careerassist.sqlite3"
    with sqlite3.connect(db) as conn:
        conn.executemany("""INSERT INTO vacancy_search
            (id,provider,input,interval_minutes,result_limit,enabled,next_at,name)
            VALUES (?,'talanto',?,60,10,1,unixepoch()+86400,?)""",
            [(i, f"query {i}", f"Source {i}") for i in range(1, 241)])

    with scale.launch(binary, profile):
        scale.find("Перейти к вакансиям", "Go to vacancies", "Go to jobs", "Недельная сводка", "Weekly summary")
        assert scale.find("Поиск по расписанию", "Scheduled search", button=True).do_action(0)
        scale.find("Source 20")
        wheel(30)
        bottom = position()
        wheel(-3)
        reading = position()
        assert 0 < bottom < reading < 780, (bottom, reading)

        for revision, message in enumerate(["Example error", None, "Another error"]):
            if revision == 2:
                wheel(10)
            expected = bottom if revision == 2 else reading
            # Wait for the same poll that changes the height of six rows above the viewport.
            marker = f"Updated {revision}"
            with sqlite3.connect(db) as conn:
                conn.execute("UPDATE vacancy_search SET last_error=? WHERE id<=6", (message,))
                conn.execute("UPDATE vacancy_search SET name=? WHERE id=1", (marker,))
            scale.find(marker)
            actual = position()
            assert abs(actual - expected) <= 1, (marker, expected, actual)
            print("PASS", marker, "row displacement", actual - expected, "px")

        # Compare two wheel steps with a rapid reversal of the same net distance.
        wheel(-5)
        start = position()
        wheel(2)
        expected = position()
        wheel(-2)
        assert abs(position() - start) <= 1
        wheel(4, -2)
        actual = position()
        assert expected < start and abs(actual - expected) <= 1, (start, expected, actual)
        print("PASS wheel reversal", start - actual, "px")
        assert scale.find("Дальше", "Next", button=True).do_action(0)
        assert 0 <= position("Source 21") < 250
        print("PASS explicit page change")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    args = parser.parse_args()
    if "CA_SCROLL_TEST_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-scroll-session-") as runtime:
            env = dict(os.environ, CA_SCROLL_TEST_SESSION="1", XDG_RUNTIME_DIR=runtime, HOME=runtime)
            for key in ("AT_SPI_BUS_ADDRESS", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
                env.pop(key, None)
            command = ["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, "-B", *sys.argv]
            sys.exit(subprocess.run(command, env=env).returncode)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    spec = importlib.util.spec_from_file_location("scale", Path(__file__).with_name("desktop-scale.py"))
    scale = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(scale)
    scale.Atspi, scale.GLib = Atspi, GLib
    with tempfile.TemporaryDirectory(prefix="careerassist-scroll-") as directory:
        run(args.binary.resolve(), Path(directory))
