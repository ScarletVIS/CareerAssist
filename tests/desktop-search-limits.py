#!/usr/bin/python3
"""Exercise Settings → Performance and restart the same isolated Linux profile.

Run /usr/bin/python3 tests/desktop-search-limits.py [--binary PATH] with the
dependencies of desktop-scale.py and a build using the custom-protocol feature.
--mock-analysis additionally requires an unused loopback port 11434.
"""
import argparse
import ctypes
import importlib.util
import json
import os
import sqlite3
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import sys
import tempfile
from time import monotonic, sleep


LABELS = {
    "fetch": ("Одновременных загрузок", "Concurrent downloads"),
    "analysis": ("Одновременных ИИ-разборов", "Concurrent AI analyses"),
    "telegramDelayMs": ("Пауза между запусками", "Minimum time between Telegram"),
}


def click(*labels):
    if not scale.find(*labels, button=True).do_action(0):
        raise AssertionError(("Cannot activate", labels))


def fields_with_values(expected):
    deadline = monotonic() + 10
    while monotonic() < deadline:
        fields, values = {}, {}
        for node, name in scale.nodes(Atspi.get_desktop(0)):
            for key, labels in LABELS.items():
                if not (name or "").startswith(labels):
                    continue
                if not node.is_text() or node.get_role() not in (Atspi.Role.TEXT, Atspi.Role.ENTRY, Atspi.Role.SPIN_BUTTON):
                    continue
                values[key] = Atspi.Text.get_text(node, 0, -1)
                fields[key] = node
        if values == {key: str(value) for key, value in expected.items()}:
            return fields
        sleep(.05)
    raise AssertionError(("Unexpected values on the Performance tab", values, expected))


def replace_number(field, value):
    # Select the whole existing value before typing via XTest, including on
    # WebKit versions that do not expose AT-SPI EditableText for spin buttons.
    if not field.grab_focus():
        raise AssertionError(("Cannot focus", field.get_name()))
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    if not display:
        raise RuntimeError("Xvfb is unavailable")
    try:
        ctrl, a = 0xFFE3, ord("a")
        for key, pressed in [(ctrl, 1), (a, 1), (a, 0), (ctrl, 0)]:
            xtest.XTestFakeKeyEvent(display, x11.XKeysymToKeycode(display, key), pressed, 0)
    finally:
        x11.XCloseDisplay(display)
    scale.type_number(field, value)
    # WebKit applies XTest events asynchronously. Do not move focus until
    # the last digit has arrived in the intended field.
    deadline = monotonic() + 5
    while Atspi.Text.get_text(field, 0, -1) != str(value):
        if monotonic() >= deadline:
            raise AssertionError(("Input did not change", field.get_name(), value))
        sleep(.02)


def open_settings():
    scale.find("Перейти к вакансиям", "Go to jobs", "Недельная сводка", "Weekly summary")
    click("Настройки", "Settings")
    click("Производительность", "Performance")
    scale.find("Сохранить лимиты", "Save limits")


def run(binary, profile):
    initial = {"fetch": 3, "analysis": 1, "telegramDelayMs": 1000}
    edited = {"fetch": 5, "analysis": 2, "telegramDelayMs": 1500}
    with scale.launch(binary, profile):
        open_settings()
        fields = fields_with_values(initial)
        for key, value in edited.items():
            replace_number(fields[key], value)
        fields_with_values(edited)
        click("Сохранить лимиты", "Save limits")
        path = profile / "app.careerassist.desktop" / "search-limits.json"
        deadline = monotonic() + 5
        while not path.exists():
            if monotonic() >= deadline:
                raise AssertionError(("Limits were not saved", [Atspi.Text.get_text(node, 0, -1)
                    for node, _ in scale.nodes(Atspi.get_desktop(0)) if node.is_text()]))
            sleep(.05)
        persisted = json.loads(path.read_text())
        if persisted != edited:
            raise AssertionError(("Unexpected settings on disk", persisted, edited))
    with scale.launch(binary, profile):
        open_settings()
        fields_with_values(edited)
    print("PASS Performance defaults, edit, save and restart", edited)


def check_analysis(binary, profile):
    """Six independent saved searches, with networking limited to the mock model."""
    root = profile / "app.careerassist.desktop"
    db = root / "careerassist.sqlite3"
    with sqlite3.connect(db) as conn:
        for i in range(1, 7):
            url = f"https://jobs.example.org/post/{i}"
            posting = dict(url=url, title=f"Example job {i}", skills=[], company=f"Test {i}",
                           description=f"Job {i} involves writing Rust code for project {i}.")
            conn.execute("""INSERT INTO vacancy_search
                (id, provider, input, interval_minutes, result_limit, enabled, next_at)
                VALUES (?, 'greenhouse', ?, 60, 10, 1, unixepoch()+86400)""", (i, url))
            conn.execute("INSERT INTO vacancy_search_post(search_id,url,draft) VALUES(?,?,?)",
                         (i, url, json.dumps(posting)))
    lock = threading.Lock()
    active = peak = calls = 0

    class Model(BaseHTTPRequestHandler):
        def do_POST(self):
            nonlocal active, peak, calls
            req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path != "/api/chat" or not req["model"].startswith("queue-fixture:"):
                self.send_error(400)
                return
            with lock:
                calls += 1
                active += 1
                peak = max(peak, active)
            sleep(.4)
            with lock:
                active -= 1
            answer = json.dumps(dict(skills=["Rust"], analysis="Example engineering job."))
            data = json.dumps(dict(done=True, message=dict(role="assistant", content=answer),
                                   prompt_eval_count=17, eval_count=4)).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    # Bind before enabling Ollama. If this port is occupied, do not contact it.
    with ThreadingHTTPServer(("127.0.0.1", 11434), Model) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            (root / "ai-preferences.json").write_text(json.dumps(dict(
                provider="ollama", models=dict(ollama="queue-fixture", claude=""))))
            with scale.launch(binary, profile), sqlite3.connect(db) as conn:
                deadline = monotonic() + 25
                while conn.execute("SELECT COUNT(*) FROM vacancy").fetchone()[0] != 6:
                    if monotonic() > deadline:
                        raise AssertionError((calls, peak, conn.execute(
                            "SELECT id,last_error FROM vacancy_search").fetchall()))
                    sleep(.1)
                assert (calls, peak) == (6, 2), (calls, peak)
                print("PASS Six saved posts imported with peak AI concurrency", peak)
                usage = conn.execute("SELECT input_tokens,output_tokens,unreported FROM ai_token_day").fetchall()
                assert usage == [(102, 24, 0)], usage
                # Include yesterday in the week but exclude the same weekday last week.
                conn.execute("""INSERT INTO ai_token_day VALUES
                    (date('now','localtime','-1 day'),30,5,0),
                    (date('now','localtime','-7 days'),800,90,0)""")
                conn.commit()
                open_ai_settings()
                wait_for_totals(126, 161)
                click("Проверить подключение", "Test connection")
                wait_for_totals(147, 182)
            with scale.launch(binary, profile):
                open_ai_settings()
                wait_for_totals(147, 182)
                assert calls == 7, calls
                print("PASS Token totals after parallel analyses, connection test and restart")
        finally:
            server.shutdown()


def open_ai_settings():
    scale.find("Перейти к вакансиям", "Go to jobs", "Недельная сводка", "Weekly summary")
    click("Настройки", "Settings")
    click("ИИ и расшифровка", "AI and transcription")
    scale.find("Расход токенов", "Token usage")


def wait_for_totals(today, week):
    # WebKit exposes definition values through AT-SPI Text, without a name.
    deadline = monotonic() + 8
    while monotonic() < deadline:
        try:
            values = [Atspi.Text.get_text(node, 0, -1)
                      for node, _ in scale.nodes(Atspi.get_desktop(0)) if node.is_text()]
        except GLib.Error:
            continue
        if all(any(value.startswith(str(count)) for value in values) for count in (today, week)):
            return
        sleep(.05)
    raise AssertionError(("Unexpected usage totals", today, week, values))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--mock-analysis", action="store_true")
    args = parser.parse_args()
    if "CA_LIMITS_TEST_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-limits-session-") as runtime:
            env = dict(os.environ, CA_LIMITS_TEST_SESSION="1", XDG_RUNTIME_DIR=runtime, HOME=runtime)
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
    with tempfile.TemporaryDirectory(prefix="careerassist-limits-") as directory:
        run(args.binary.resolve(), Path(directory))
        if args.mock_analysis:
            check_analysis(args.binary.resolve(), Path(directory))
