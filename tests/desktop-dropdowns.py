#!/usr/bin/python3
"""Check dropdown navigation and search across restarts in a built Linux app.

Run /usr/bin/python3 tests/desktop-dropdowns.py --binary PATH [--screenshots DIR].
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


def combo(label):
    deadline = monotonic() + 6
    while monotonic() < deadline:
        for node, name in ui.nodes(Atspi.get_desktop(0)):
            if node.get_role() == Atspi.Role.COMBO_BOX and name == label:
                return node
        sleep(.03)
    raise AssertionError(f"Combobox missing: {label}")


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
    ui.seed(db, 120)
    with sqlite3.connect(db) as conn:
        conn.executescript("""
            INSERT INTO skill SELECT id+100,'Tool '||id,'tool '||id FROM vacancy;
            INSERT INTO experience_entry(id,kind,title,company,description,role,employment,work_format,start_month,end_month,ongoing)
              SELECT id,'workplace','Role '||id,company,'','','','','','',0 FROM vacancy;
            INSERT INTO experience_entry(id,kind,title,company,description,role,employment,work_format,start_month,end_month,ongoing,workplace_id)
              SELECT id+120,'project','Project '||id,'','','','','','','',0,id FROM vacancy;
        """)
    enter, end, escape, down = map(chr, (0xFF0D, 0xFF57, 0xFF1B, 0xFF54))
    with ui.launch(args.binary, root):
        locate("Недельная сводка")
        click("Вакансии 120")
        locate("Engineer 120")
        source = combo("Источник")
        ui.type_number(source, enter)
        screenshot("source")
        ui.send_keys(escape)
        company = combo("Компания")
        ui.type_number(company, enter)
        screenshot("company")
        ui.send_keys("87")
        locate("Компания 87")
        screenshot("filtered")
        ui.send_keys(enter)
        screenshot("filtered-result")
        locate("Engineer 87")
        click("Сбросить фильтры")
        locate("Engineer 120")
        click("Опыт")
        click("Добавить кейс")
        ui.type_number(combo("Проект"), "87")
        locate("Project 87")
        ui.send_keys(enter)
        owner = combo("Место работы")
        deadline = monotonic() + 4
        while Atspi.Text.get_text(owner, 0, -1) != "Role 87 · Компания 87":
            if monotonic() > deadline:
                raise AssertionError("A project on a later page should populate its workplace")
            sleep(.03)
        screenshot("linked-project")
        click("Отмена")
        click("Достижения")
        click("Добавить достижение")
        ui.type_number(ui.find("Навыки", field=True), "87")
        locate("Tool 87")
        screenshot("skill-search")
        click("Отмена")
        click("Отклики")
        click("Добавить отклик")
        vacancy = combo("Вакансия")
        ui.type_number(vacancy, enter)
        screenshot("vacancy")
        ui.send_keys(end)
        locate("Engineer 100 · Компания 100")
        ui.send_keys(down)
        screenshot("second-page")
        ui.send_keys(enter)
        status = combo("Статус")
        ui.type_number(status, enter)
        screenshot("status")
        ui.send_keys(down + enter)
        click("Сохранить")
        locate("Engineer 100")
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT status FROM application WHERE vacancy_id=100").fetchone() == ("applied",)
    with ui.launch(args.binary, root):
        locate("Недельная сводка")
        click("Настройки")
        ui.type_number(combo("Тема"), enter + chr(0xFF52) + enter)
        screenshot("settings-light")
        click("Отклики")
        locate("Engineer 100")
        click("Добавить отклик")
        vacancy = combo("Вакансия")
        ui.type_number(vacancy, "87")
        locate("Engineer 87 · Компания 87")
        screenshot("search")
        ui.send_keys(enter)
        click("Сохранить")
        locate("Engineer 87")
    with sqlite3.connect(db) as conn:
        assert conn.execute("SELECT status FROM application WHERE vacancy_id=87").fetchone() == ("planned",)
    print("PASS themed filters, second vacancy page, status, restart and remote search")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if "CA_DROPDOWNS_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(PATH=os.environ["PATH"], LANG="C.UTF-8", CA_DROPDOWNS_SESSION="1",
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
    with tempfile.TemporaryDirectory(prefix="careerassist-dropdowns-") as directory:
        exercise(Path(directory))
