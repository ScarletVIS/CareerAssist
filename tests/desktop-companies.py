#!/usr/bin/python3
"""Check company navigation and an employer reply across restarts in a built Linux app.

Run /usr/bin/python3 tests/desktop-companies.py --binary PATH [--screenshots DIR].
Uses desktop-rehearsal.py's Xvfb and AT-SPI helpers with an isolated synthetic profile.
"""
import argparse
import importlib.util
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


def seed(db):
    with sqlite3.connect(db) as conn:
        conn.executescript("""
            PRAGMA foreign_keys=ON;
            BEGIN;
            UPDATE profile SET name='Test Candidate',role='Engineer';
            INSERT INTO vacancy(id,title,company) VALUES
                (1,'Аналитик данных',' орбита '),(2,'Инженер платформы','Орбита');
            INSERT INTO skill(id,name,normalized) VALUES (1,'SQL','sql');
            INSERT INTO vacancy_skill VALUES (1,1),(2,1);
            INSERT INTO fit_vacancy(vacancy_id,description,conditions,employment_type)
                SELECT id,'Оптимизация запросов SQL.','{}','fullTime' FROM vacancy;
            INSERT INTO application(vacancy_id,status,next_action) VALUES
                (1,'planned','Проверить почту'),(2,'planned','Обсудить оффер');
            INSERT INTO application_reply(vacancy_id,received_at,details)
                VALUES (1,42,'{"kind":"received","note":"Ответ по почте"}');
            INSERT INTO application_deadline(vacancy_id,due_date) VALUES (1,'2035-01-15');
            INSERT INTO application_event(vacancy_id,status,next_action,due_date)
                SELECT vacancy_id,status,next_action,due_date
                FROM application LEFT JOIN application_deadline USING(vacancy_id);
            COMMIT;
        """)


def exercise(root):
    click, locate, screenshot = smoke.click, smoke.locate, smoke.screenshot
    bootstrap = root / "bootstrap"
    bootstrap.mkdir()
    with ui.launch(args.binary, bootstrap):
        locate("Перейти к вакансиям")
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    db = root / filename
    db.parent.mkdir()
    (bootstrap / filename).rename(db)
    seed(db)
    with ui.launch(args.binary, root):
        locate("Недельная сводка")
        click("Компании")
        locate("1 компания")
        locate("2 вакансии")
        screenshot("companies")
        click("Орбита")
        locate("Аналитик данных")
        screenshot("company")
        click("Инженер платформы")
        click("Действия с вакансией")
        locate("Изменить")
        locate("Удалить вакансию")
        screenshot("vacancy-actions")
        click("Действия с вакансией")
        click("← К компании")
        locate("Аналитик данных")
        click("Отклики")
        locate("Есть ответ")
        click("Сменить статус")
        locate("Отказ")
        locate("Отправлен")
        screenshot("status-menu")
        click("Отказ")
        locate("Закрытые отклики")
        locate("Ответ по почте")
        row = "Детали отклика · Инженер платформы · Орбита · Обсудить оффер"
        click(row)
        click("Сменить статус")
        click("Техническое интервью")
        invitation = "Приглашение на собеседование · Техническое интервью"
        locate(invitation)
        screenshot("applications")
        ui.type_number(ui.find("Следующее действие"), chr(0xFF0D))
        comment = ui.find("Комментарий", field=True)
        ui.type_number(comment, 12345)
        deadline = monotonic() + 5
        while Atspi.Text.get_text(comment, 0, -1) != "12345":
            if monotonic() >= deadline:
                raise AssertionError("Could not enter a reply comment")
            sleep(.03)
        click("Сохранить")
        locate("Сменить статус")
        click("Инженер платформы")
        locate("Действия с вакансией")
        locate("← К откликам")
        screenshot("vacancy")
        click("Орбита")
        locate("← К компаниям")
        locate("Аналитик данных")
        locate("Инженер платформы")
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT vacancy_id,status,next_action FROM application ORDER BY vacancy_id").fetchall() == [
            (1, "closed", "Проверить почту"), (2, "interview", "Обсудить оффер")]
        assert conn.execute("""
            SELECT received_at,json_extract(details,'$.kind'),json_extract(details,'$.note')
            FROM application_reply WHERE vacancy_id=1
        """).fetchone() == (42, "rejection", "Ответ по почте")
        assert conn.execute("SELECT vacancy_id,due_date FROM application_deadline").fetchall() == [(1, "2035-01-15")]
    with ui.launch(args.binary, root):
        locate("Недельная сводка")
        click("Отклики")
        click(row)
        locate(invitation)
        locate("12345")
        # WebKit exposes the summary as a focusable node without a click action.
        ui.type_number(ui.find("История отклика"), chr(0xFF0D))  # Enter
        locate(f"Собеседование · {invitation} · Обсудить оффер")
        screenshot("reply-history")
    print("PASS company and vacancy navigation, status menu, employer reply, stage and history after restart")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if "CA_COMPANIES_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", CA_COMPANIES_SESSION="1",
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
    with tempfile.TemporaryDirectory(prefix="careerassist-companies-") as directory:
        exercise(Path(directory))
