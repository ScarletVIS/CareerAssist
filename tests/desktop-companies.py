#!/usr/bin/python3
"""Check company, vacancy, application and interview navigation in a built Linux app.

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
            INSERT INTO application(vacancy_id,status,next_action) VALUES (2,'interview','Обсудить оффер');
            INSERT INTO application_event(vacancy_id,status,next_action)
                SELECT vacancy_id,status,next_action FROM application;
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
        row = "Собеседование · Инженер платформы · Орбита · Обсудить оффер"
        locate(row)
        screenshot("applications")
        click(row)
        locate("Репетиция")
        screenshot("interview")
        click("Инженер платформы")
        locate("Действия с вакансией")
        locate("← К откликам")
        screenshot("vacancy")
        click("Орбита")
        locate("← К компаниям")
        locate("Аналитик данных")
        locate("Инженер платформы")
    print("PASS company grouping, vacancy actions, return to company, application to interview and title links")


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
