#!/usr/bin/python3
"""Exercise a built Linux app in Xvfb, with synthetic speech and loopback-only Ollama.

Run /usr/bin/python3 tests/desktop-rehearsal.py --binary PATH [--screenshots DIR].
Uses desktop-scale.py's Xvfb/AT-SPI dependencies, plus gir1.2-gtk-3.0 for screenshots.
Port 11434 must be free. No microphone, model, or existing user profile is used.
"""
import argparse
import errno
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
from threading import Thread
from time import monotonic, sleep
from http.server import BaseHTTPRequestHandler, HTTPServer


TITLE = "Инженер платформы"
QUESTION = "Как вы ускорили работу каталога?"
ANSWER = "Я добавил индекс по статусу заказа."
CARD = dict(topic="Индексы", question=QUESTION, brief="Я ускорил запрос индексом.",
            full="Я изучил план запроса и добавил индекс по статусу заказа.",
            followUp="Что изменилось в плане запроса?", verify="Уточнить показатели до и после.")
REPLIES = [
    dict(question=QUESTION),
    dict(feedback="Хороший пример, добавьте измерения.", question=CARD["followUp"], card=CARD),
]


class Ollama(BaseHTTPRequestHandler):
    def do_POST(self):
        query = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path != "/api/chat" or query.get("model") != "rehearsal-smoke:latest:local":
            self.send_error(400)
            return
        index = len(self.server.queries)
        self.server.queries.append(query)
        if index >= len(REPLIES):
            self.send_error(409)
            return
        body = json.dumps(dict(message=dict(role="assistant", content=json.dumps(REPLIES[index])),
                               done=True, done_reason="stop")).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def install_doubles(root):
    tools = root / "tools"
    tools.mkdir()
    for name, body in {
        "pactl": """
if args == ["get-default-source"]:
    print("synthetic-mic")
elif args == ["list", "short", "sources"]:
    print("1 synthetic-mic PipeWire")
elif args == ["--version"]:
    print("pactl test")
else:
    sys.exit(1)
""",
        "ffmpeg": """
if "-devices" in args:
    print("D pulse")
    sys.exit(0)
assert args.count("-i") == 1 and args[args.index("-i") + 1] == "synthetic-mic"
assert "s16le" in args and args[-1] == "pipe:1"
sys.stdout.buffer.write(b"\\x01\\x00" * 16000)
sys.stdout.buffer.flush()
assert sys.stdin.readline().strip() == "q"
""",
        "whisper-cli": f"""
audio = Path(args[args.index("-f") + 1]).read_bytes()
assert audio[:4] == b"RIFF" and audio[44:] == b"\\x01\\x00" * 32000
Path(args[args.index("-of") + 1] + ".txt").write_text({ANSWER!r})
""",
    }.items():
        script = tools / name
        script.write_text("#!/usr/bin/python3\nimport sys\nfrom pathlib import Path\nargs=sys.argv[1:]\n" + body)
        script.chmod(0o700)
    (tools / "model.bin").write_bytes(b"test")
    os.environ["PATH"] = str(tools) + os.pathsep + os.environ["PATH"]
    return tools


def seed(db, tools):
    with sqlite3.connect(db) as conn:
        conn.execute("PRAGMA foreign_keys=ON")
        conn.execute("INSERT INTO vacancy(id,title,company) VALUES(1,?, 'Пример')", (TITLE,))
        conn.executescript("""
            UPDATE profile SET name='PrivateCandidate',role='Engineer';
            INSERT INTO skill(id,name,normalized) VALUES (1,'SQL','sql');
            INSERT INTO vacancy_skill VALUES (1,1);
            INSERT INTO fit_vacancy(vacancy_id,description,conditions,employment_type)
                VALUES (1,'SQL, индексы, каталог заказов.','{}','fullTime');
        """)
    (db.parent / "ai-preferences.json").write_text(json.dumps({
        "provider": "ollama", "models": {"ollama": "rehearsal-smoke", "claude": ""}
    }))
    (db.parent / "interview-whisper.json").write_text(json.dumps({
        "executablePath": str(tools / "whisper-cli"), "modelPath": str(tools / "model.bin")
    }))


def screenshot(name):
    if not args.screenshots:
        return
    sleep(.25)
    window = Gdk.get_default_root_window()
    image = Gdk.pixbuf_get_from_window(window, 0, 0, min(window.get_width(), 1120), min(window.get_height(), 780))
    image.savev(str(args.screenshots / f"{name}.png"), "png", [], [])


def locate(prefix, click=False):
    deadline = monotonic() + 12
    while monotonic() < deadline:
        names = []
        for node, name in ui.nodes(Atspi.get_desktop(0)):
            try:
                if not name and not click and "Text" in node.get_interfaces():
                    name = Atspi.Text.get_text(node, 0, -1)
                if not name:
                    continue
                names.append(name)
                if not (name.strip().startswith(prefix) if click else prefix in name):
                    continue
                if click and (not node.get_n_actions() or not node.get_state_set().contains(Atspi.StateType.ENABLED)
                              or not node.do_action(0)):
                    continue
            except GLib.Error:
                # WebKit may have replaced this node while rendering the next turn.
                continue
            print("click" if click else "found", prefix, flush=True)
            return
        sleep(.06)
    screenshot("failure")
    raise TimeoutError((prefix, names[-80:]))


def click(label):
    locate(label, click=True)


def check_saved(db):
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT vacancy_id,mode FROM rehearsal_session").fetchall() == [(1, "hr")]
        assert conn.execute("SELECT body,saved FROM rehearsal_turn ORDER BY position").fetchall() == [
            ("", 0), (ANSWER, 1)]
        [(seconds, wav)] = conn.execute("SELECT seconds,wav FROM rehearsal_audio").fetchall()
        assert seconds == 2 and wav[:4] == b"RIFF" and wav[44:] == b"\x01\x00" * 32000
        assert conn.execute("SELECT count(*) FROM application").fetchone() == (0,)


def exercise(root, server):
    tools = install_doubles(root)
    bootstrap = root / "bootstrap"
    bootstrap.mkdir()
    with ui.launch(args.binary, bootstrap):
        locate("Перейти к вакансиям")
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    db = root / filename
    db.parent.mkdir()
    (bootstrap / filename).rename(db)
    seed(db, tools)
    for reopen in (False, True):
        with ui.launch(args.binary, root):
            locate("Недельная сводка")
            click("Вакансии 1")
            click(TITLE)
            click("Собеседование")
            click("Репетиция")
            if not reopen:
                assert not server.queries
                click("Начать репетицию")
                locate(QUESTION)
                click("Записать")
                click("Пауза")
                click("Продолжить")
                locate("Пауза")
                click("Готово")
                locate("0:02 · Проверьте текст")
                click("Отправить")
                click("В карту ответов")
            locate("В карте")
            locate(ANSWER)
            locate("Слушать")
            if reopen and args.playback:
                click("Слушать")
                locate("Стоп")
                sleep(.6)
                click("Стоп")
                locate("Слушать")
            screenshot("reopened" if reopen else "saved")
            click("Карта ответов")
            click("Развёрнуто")
            locate(CARD["full"])
            locate(CARD["verify"])
            if reopen:
                screenshot("map")
        check_saved(db)
        assert len(server.queries) == 2
    queries = json.dumps(server.queries, ensure_ascii=False)
    assert "PrivateCandidate" not in queries and "UklGR" not in queries and len(queries) < 32000
    assert ANSWER in server.queries[1]["messages"][0]["content"]
    print("PASS microphone-only draft, pause/resume, local transcript, two text requests, saved audio and map after restart")


def run():
    try:
        server = HTTPServer(("127.0.0.1", 11434), Ollama)
    except OSError as error:
        if error.errno == errno.EADDRINUSE:
            raise SystemExit("Port 11434 busy. No requests made.") from error
        raise
    with server, tempfile.TemporaryDirectory(prefix="careerassist-rehearsal-") as directory:
        server.queries = []
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            exercise(Path(directory), server)
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--screenshots", type=Path)
    parser.add_argument("--playback", action="store_true", help="Check WAV playback in the webview")
    args = parser.parse_args()
    if "CAREERASSIST_REHEARSAL_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", CAREERASSIST_REHEARSAL_SESSION="1",
                       XDG_RUNTIME_DIR=session, HOME=session, TMPDIR=session, NO_PROXY="127.0.0.1,localhost")
            command = ["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, "-B", *sys.argv]
            sys.exit(subprocess.run(command, env=env).returncode)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    if args.screenshots:
        gi.require_version("Gdk", "3.0")
        from gi.repository import Gdk
        args.screenshots.mkdir(parents=True, exist_ok=True)
    spec = importlib.util.spec_from_file_location("desktop_scale", Path(__file__).with_name("desktop-scale.py"))
    ui = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ui)
    ui.Atspi, ui.GLib = Atspi, GLib
    run()
