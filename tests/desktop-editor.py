#!/usr/bin/python3
"""Exercise interview editing and dictation in a Linux build, using an isolated Xvfb profile.

Run /usr/bin/python3 tests/desktop-editor.py --binary PATH [--screenshots DIR].
Uses the AT-SPI helpers and synthetic microphone and Whisper from desktop-rehearsal.py.
No model, microphone, external server or existing profile is required.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
from time import monotonic, sleep


def helpers(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ORIGINAL = ("При росте числа заказов каталог стал открываться медленнее. "
            "Я собрал статистику запросов и нашёл медленный фильтр.\n\n"
            "План запроса показал, что база каждый раз читала таблицу целиком.")
OMISSION = "Сравните время запроса до и после оптимизации."
SECOND = "Как вы организовали асинхронную обработку заказов?"
TECHNICAL = "Как выбрать порядок полей в составном индексе?"


def seed(db, tools):
    smoke.seed(db, tools)
    questions = [
        dict(question=smoke.QUESTION, caseIds=[], answer=ORIGINAL, review=dict(
            mistakes=[], omissions=[OMISSION], followUps=["Как изменился план запроса?"])),
        dict(question=SECOND, caseIds=[], answer=""),
        dict(question=TECHNICAL, kind="technical", topic="Индексы", caseIds=[], answer="",
             referenceAnswer="Сначала проверьте условия равенства, затем диапазон."),
    ]
    with sqlite3.connect(db) as conn:
        conn.execute("PRAGMA foreign_keys=ON")
        conn.execute("INSERT INTO application VALUES (1,'interview','')")
        conn.execute("INSERT INTO application_event(vacancy_id,status,next_action) VALUES (1,'interview','')")
        conn.execute("INSERT INTO interview_preparation(vacancy_id,questions) VALUES (1,?)",
                     (json.dumps(questions, ensure_ascii=False),))


def expect_answer(expected):
    deadline = monotonic() + 12
    while monotonic() < deadline:
        for node, _ in ui.nodes(Atspi.get_desktop(0)):
            try:
                if node.get_role() in (Atspi.Role.TEXT, Atspi.Role.ENTRY) and "Text" in node.get_interfaces():
                    if Atspi.Text.get_text(node, 0, -1) == expected:
                        return
            except GLib.Error:
                continue
        sleep(.08)
    smoke.screenshot("failure")
    raise AssertionError("Expected the complete interview answer in the editor")


def exercise(root):
    click, locate, screenshot = smoke.click, smoke.locate, smoke.screenshot
    tools = smoke.install_doubles(root)
    # A one-second sample waits long enough to exercise cancellation inside Whisper.
    # A longer single take goes through normal synthetic transcription.
    ffmpeg = tools / "ffmpeg"
    ffmpeg.write_text(ffmpeg.read_text().replace("* 16000", '* (32000 if Path(__file__).with_name("long").exists() else 16000)'))
    whisper = tools / "whisper-cli"
    whisper.write_text(whisper.read_text().replace("assert audio[:4]", """if len(audio) == 32044:
    import time
    started = Path(__file__).with_name("started")
    if started.exists():
        failed = started.with_name("failed")
        if not failed.exists():
            failed.touch()
            sys.exit(1)
        started = started.with_name("retried")
    started.touch()
    time.sleep(30)
assert audio[:4]"""))
    bootstrap = root / "bootstrap"
    bootstrap.mkdir()
    with ui.launch(args.binary, bootstrap):
        locate("Перейти к вакансиям")
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    db = root / filename
    db.parent.mkdir()
    (bootstrap / filename).rename(db)
    seed(db, tools)
    expected = ORIGINAL + "\n\n" + smoke.ANSWER
    for reopen in (False, True):
        with ui.launch(args.binary, root):
            locate("Недельная сводка")
            click("Вакансии 1")
            click(smoke.TITLE)
            click("Собеседование")
            locate(smoke.QUESTION)
            expect_answer(expected if reopen else ORIGINAL)
            if reopen:
                locate("Прослушать ответ")
                click("Расшифровка")
                locate(smoke.ANSWER)
                if args.playback:
                    click("Прослушать ответ")
                    locate("Приостановить воспроизведение")
                    sleep(.4)
                    screenshot("playing")
                    click("Приостановить воспроизведение")
                    locate("Прослушать ответ")
                screenshot("reopened")
                click("Удалить запись ответа")
                click("Отмена")
                locate("Прослушать ответ")
                click("Стек и архитектура")
                locate(TECHNICAL)
                locate("Записать ответ")
                # The sidebar has another "Опыт" button. Scope the click to the interview tabs.
                tabs = next(node for node, name in ui.nodes(Atspi.get_desktop(0))
                            if name == "Репетиция" and node.get_n_actions()).get_parent()
                experience = next(node for node, name in ui.nodes(tabs) if name == "Опыт" and node.get_n_actions())
                assert experience.do_action(0)
                expect_answer(expected)
                locate("Прослушать ответ")
                click("Записать ответ")
                click("Остановить запись ответа")
                locate("Запись сохранена")
                expect_answer(expected + "\n\n" + smoke.ANSWER)
                with sqlite3.connect(db) as conn:
                    ids = conn.execute("SELECT id FROM interview_take ORDER BY id").fetchall()
                    assert len(ids) == 2
                screenshot("attempts")
                click("Удалить запись ответа")
                click("Удалить запись")
                for _ in range(100):
                    with sqlite3.connect(db) as conn:
                        if conn.execute("SELECT id FROM interview_take").fetchall() == ids[:1]:
                            break
                    sleep(.05)
                else:
                    raise AssertionError("Expected only the first take to remain")
                expect_answer(expected + "\n\n" + smoke.ANSWER)
                continue
            screenshot("questions")
            click("Режим фокуса")
            locate("Выйти из фокуса")
            screenshot("focus")
            click("Выйти из фокуса")
            click("Показать разбор")
            locate(OMISSION)
            screenshot("review")
            click("Скрыть разбор")
            for attempt in ("started", "retried"):
                click("Записать ответ")
                click("Остановить запись ответа")
                if attempt == "retried":
                    locate("Прослушать запись")
                    click("Повторить расшифровку")
                for _ in range(100):
                    if (tools / attempt).exists():
                        break
                    sleep(.05)
                else:
                    raise AssertionError("Whisper did not start")
                click("Отменить расшифровку")
                locate("Записать ответ")
                expect_answer(ORIGINAL)
            (tools / "long").touch()
            click("Записать ответ")
            locate("Остановить запись ответа")
            screenshot("recording")
            click("Остановить запись ответа")
            locate("Прослушать ответ")
            expect_answer(expected)
            with sqlite3.connect(db) as conn:
                [(index, path, transcript, seconds, wav)] = conn.execute(
                    "SELECT question_index,path,transcript,seconds,wav FROM interview_take WHERE vacancy_id=1")
                assert (index, path, transcript, seconds) == (0, "[]", smoke.ANSWER, 2)
                assert wav[:4] == b"RIFF" and wav[44:] == b"\x01\x00" * 32000
            screenshot("dictated")
            click("Сохранить ответы")
            locate("Вопросы и ответы сохранены в отклике.")
    with sqlite3.connect(db) as conn:
        [(raw,)] = conn.execute("SELECT questions FROM interview_preparation WHERE vacancy_id=1")
        questions = json.loads(raw)
        assert [q["answer"] for q in questions] == [expected, "", ""]
        assert "review" not in questions[0]
        assert conn.execute("SELECT count(*) FROM rehearsal_session").fetchone() == (0,)
        assert conn.execute("SELECT count(*) FROM interview_take").fetchone() == (1,)
    print("PASS interview modes, cancel, single-toggle dictation, take and transcript, save and reopen")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--screenshots", type=Path)
    parser.add_argument("--playback", action="store_true", help="Check WAV playback in the webview")
    args = parser.parse_args()
    if "CA_EDITOR_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", CA_EDITOR_SESSION="1",
                       XDG_RUNTIME_DIR=session, HOME=session, TMPDIR=session)
            command = ["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, "-B", *sys.argv]
            sys.exit(subprocess.run(command, env=env).returncode)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    ui = helpers("desktop-scale")
    smoke = helpers("desktop-rehearsal")
    smoke.ui, smoke.args = ui, args
    ui.Atspi = smoke.Atspi = Atspi
    ui.GLib = smoke.GLib = GLib
    if args.screenshots:
        gi.require_version("Gdk", "3.0")
        from gi.repository import Gdk
        smoke.Gdk = Gdk
        args.screenshots.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="careerassist-editor-") as directory:
        exercise(Path(directory))
