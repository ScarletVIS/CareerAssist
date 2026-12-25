#!/usr/bin/python3
"""Check delivery measurements, explicit AI analysis and persistence in Linux/Xvfb.

Run /usr/bin/python3 tests/desktop-delivery.py --binary PATH [--screenshots DIR].
Uses desktop-rehearsal.py's dependencies and loopback-only Ollama on port 11434.
"""
import argparse
import importlib.util
import io
import json
import os
from pathlib import Path
import sqlite3
import struct
import subprocess
import sys
import tempfile
import wave


TRANSCRIPT = "Я, ну, как бы добавил индекс и ускорил поиск по каталогу заказов."
FEEDBACK = dict(
    pace="За пять секунд вы произнесли двенадцать слов.",
    pauses="Внутри ответа есть секундная пауза.",
    fillers="Слова «ну» и «как бы» здесь можно опустить.",
    recommendations=["Начните с фразы «Я добавил индекс».", "Перед результатом сделайте короткую паузу."],
)


def recording():
    burst = struct.pack("<hh", 3000, -3000) * 16000
    stream = io.BytesIO()
    with wave.open(stream, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(16000)
        wav.writeframes(burst + bytes(32000) + burst)
    return stream.getvalue()


def exercise(root, server):
    click, locate = smoke.click, smoke.locate
    bootstrap = root / "bootstrap"
    bootstrap.mkdir()
    with ui.launch(args.binary, bootstrap):
        locate("Перейти к вакансиям")
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    db = root / filename
    db.parent.mkdir()
    (bootstrap / filename).rename(db)
    editor.seed(db, smoke.install_doubles(root))
    clip = recording()
    with sqlite3.connect(db) as conn:
        conn.execute("PRAGMA foreign_keys=ON")
        conn.execute("""
            INSERT INTO interview_take(vacancy_id,question_index,path,transcript,wav)
            VALUES(1,0,'[]',?,?)
        """, (TRANSCRIPT, clip))

    for reopen in (False, True):
        with ui.launch(args.binary, root):
            locate("Недельная сводка")
            click("Вакансии 1")
            click(smoke.TITLE)
            click("Собеседование")
            locate(smoke.QUESTION)
            click("Подача речи")
            locate("слов/мин")
            locate("144")
            assert len(server.queries) == int(reopen), "Opening delivery must not send an AI request"
            if not reopen:
                smoke.screenshot("metrics")
                click("Оценить подачу с ИИ")
            for text in (FEEDBACK["pace"], FEEDBACK["pauses"], FEEDBACK["fillers"], *FEEDBACK["recommendations"]):
                locate(text)
            smoke.screenshot("reopened" if reopen else "delivery")
            if reopen and args.playback:
                click("Прослушать паузу 0:02")
                locate("Приостановить воспроизведение")
                locate("0:01 / 0:05")
                click("Приостановить воспроизведение")
                locate("Прослушать ответ")

        [query] = server.queries
        payload = json.dumps(query, ensure_ascii=False)
        assert TRANSCRIPT in payload and editor.ORIGINAL.splitlines()[0] not in payload
        assert "PrivateCandidate" not in payload and "UklGR" not in payload and len(payload) < 32000
        with sqlite3.connect(db) as conn:
            [(raw, transcript, audio)] = conn.execute("SELECT delivery, transcript, wav FROM interview_take")
        assert (transcript, audio) == (TRANSCRIPT, clip)
        delivery = json.loads(raw)
        assert delivery["feedback"] == FEEDBACK
        metrics = delivery["metrics"]
        assert metrics["reliable"] and metrics["wordsPerMinute"] == 144
        assert metrics["pauseCount"] == 1 and metrics["pauseMs"] == 1000
        assert {f["phrase"]: f["count"] for f in metrics["fillers"]} == {"ну": 1, "как бы": 1}
    print("PASS local delivery metrics, one text-only AI request, saved advice and audio after restart")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--screenshots", type=Path)
    parser.add_argument("--playback", action="store_true", help="Check seeking one second before a pause")
    args = parser.parse_args()
    if "CA_DELIVERY_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", CA_DELIVERY_SESSION="1",
                       XDG_RUNTIME_DIR=session, HOME=session, TMPDIR=session, NO_PROXY="127.0.0.1,localhost",
                       GST_AUDIO_SINK="fakesink")
            command = ["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, "-B", *sys.argv]
            sys.exit(subprocess.run(command, env=env).returncode)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    spec = importlib.util.spec_from_file_location("desktop_editor", Path(__file__).with_name("desktop-editor.py"))
    editor = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(editor)
    ui = editor.helpers("desktop-scale")
    smoke = editor.smoke = editor.helpers("desktop-rehearsal")
    smoke.ui, smoke.args = ui, args
    ui.Atspi = smoke.Atspi = Atspi
    ui.GLib = smoke.GLib = GLib
    if args.screenshots:
        gi.require_version("Gdk", "3.0")
        from gi.repository import Gdk
        smoke.Gdk = Gdk
        args.screenshots.mkdir(parents=True, exist_ok=True)
    # Reuse the isolated profile and loopback server lifecycle with a single expected reply.
    smoke.REPLIES = [FEEDBACK]
    smoke.exercise = exercise
    smoke.run()
