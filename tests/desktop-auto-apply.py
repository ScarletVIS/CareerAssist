#!/usr/bin/python3
"""Test automatic application routing without sending anything in a built Linux app.

Run /usr/bin/python3 tests/desktop-auto-apply.py --binary PATH [--screenshots DIR].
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



def exercise(root):
    click, locate = smoke.click, smoke.locate
    bootstrap = root / "bootstrap"
    bootstrap.mkdir()
    with ui.launch(args.binary, bootstrap):
        locate("Перейти к вакансиям")
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    db = root / filename
    db.parent.mkdir()
    (bootstrap / filename).rename(db)
    with sqlite3.connect(db) as conn:
        conn.executescript("""
            UPDATE profile SET name='Test Candidate', role='Engineer';
            INSERT INTO vacancy(id,title,company) VALUES(1,'Инженер','Орбита');
            INSERT INTO vacancy_search(id,provider,input,interval_minutes,result_limit,enabled,next_at)
                VALUES(1,'getmatch','Rust',60,10,1,unixepoch()+86400);
        """)
    with ui.launch(args.binary, root):
        locate("Недельная сводка")
        click("Отклики")
        click("Автоотклики")
        click("Включить тестовый режим")
        locate("Тестовый режим включён")
        click("Gmail и сайты")
        click("Письмо через Gmail")
        click("Тестировать правило")
        locate("Приостановить тест · Gmail и сайты")
        smoke.screenshot("test-rule")
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT dry_run,enabled,json_extract(config,'$.gmail') FROM unified_apply_rule").fetchone() == (1,1,1)
        conn.execute("""INSERT INTO vacancy_search_post(search_id,url,draft)
            VALUES(1,'https://getmatch.ru/vacancies/42',json_object('title','Rust QA','company','Example',
                'skills',json_array(),'description','Apply: careers@example.org','url','https://getmatch.ru/vacancies/42'))""")
    with ui.launch(args.binary, root):
        locate("Недельная сводка")
        click("Отклики")
        click("Автоотклики")
        locate("Тестовый режим включён")
        locate("careers@example.org")
        locate("Gmail и сайты · Адресов 1")
        smoke.screenshot("test-result")
        click("Завершить тест")
        locate("Включить тестовый режим")
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT dry_run,enabled FROM unified_apply_rule").fetchone() == (0,0)
        assert conn.execute("SELECT status FROM unified_apply_job").fetchall() == [("tested",)]
        for table in ("application", "document_version", "apply_claim"):
            assert not conn.execute(f"SELECT 1 FROM {table}").fetchall()
    print("PASS dry-run Gmail routing without credentials, restart and pause")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if "CA_APPLY_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", CA_APPLY_SESSION="1",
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
    with tempfile.TemporaryDirectory(prefix="careerassist-apply-") as directory:
        exercise(Path(directory))
