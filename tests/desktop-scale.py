#!/usr/bin/python3
"""Run the Linux release in a private Xvfb/D-Bus session using synthetic data.

Build with cargo build --release --locked -p careerassist-desktop --features custom-protocol
Run with /usr/bin/python3 tests/desktop-scale.py [--binary PATH] [--count 50000]
Needs xvfb, xauth, dbus-run-session, python3-gi, libxtst6 and gir1.2-atspi-2.0.
Times include WebKit, IPC and AT-SPI polling until the expected UI is accessible.
Memory is a snapshot of proportional set size, not a peak or a fixed test budget.
"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from time import monotonic, sleep


def seed(db, count):
    """Insert synthetic data after the executable creates its own schema."""
    with sqlite3.connect(db) as conn:
        conn.execute("PRAGMA foreign_keys = ON")
        conn.executescript("""
            BEGIN;
            INSERT INTO skill(id,name,normalized) VALUES
              (1,'Rust','rust'),(2,'SQL','sql'),(3,'Git','git'),(4,'Linux','linux'),(5,'Docker','docker');
            INSERT INTO story(id,title,action,result) VALUES (1,'Test service','Optimized queries','Reduced latency');
            INSERT INTO story_skill VALUES (1,1);
            INSERT INTO profile_skill VALUES (1,2);
            UPDATE profile SET name='Test Candidate',role='Engineer',location='Москва',work_format='remote';
        """)
        conn.execute("""
            WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?)
            INSERT INTO vacancy(id,title,company)
            SELECT n,'Engineer '||n,'Компания '||(n%1000) FROM seq
        """, (count,))
        conn.commit()
        conn.executescript("""
            BEGIN;
            INSERT INTO vacancy_skill SELECT v.id,s.id FROM vacancy v CROSS JOIN skill s;
            INSERT INTO fit_vacancy(vacancy_id,conditions,employment_type)
              SELECT id,json_object('workFormat',CASE WHEN id%2=0 THEN 'remote' ELSE 'hybrid' END,
                'location','Москва','salaryMin',140000,'salary',180000+id,
                'currency','RUB','period','month','months',36,'seniority','middle'),'fullTime'
              FROM vacancy;
            INSERT INTO vacancy_intake(vacancy_id,title,company,skills,description,url)
              SELECT id,title,company,'["Rust","SQL","Git","Linux","Docker"]',
                replace(hex(zeroblob(6)),'0','Разработка и поддержка внутренних сервисов обработки данных. ')||id,
                'https://hh.ru/vacancy/'||id FROM vacancy;
            INSERT INTO vacancy_exchange_key SELECT 'url',url,vacancy_id FROM vacancy_intake;
            INSERT INTO vacancy_inbox(vacancy_id,provider) SELECT id,'hh' FROM vacancy;
            INSERT INTO application SELECT id,'applied','' FROM vacancy
              WHERE id%500=1 AND id < (SELECT max(id) FROM vacancy);
            INSERT INTO application_event(vacancy_id,status,next_action)
              SELECT vacancy_id,status,next_action FROM application;
            COMMIT;
        """)
        return conn.execute('PRAGMA user_version').fetchone()[0]


@contextmanager
def launch(binary, profile):
    env = dict(os.environ, XDG_DATA_HOME=str(profile), XDG_CACHE_HOME=str(profile / "cache"),
               XDG_CONFIG_HOME=str(profile / "config"), HOME=str(profile),
               NO_AT_BRIDGE="0", GTK_MODULES="gail:atk-bridge", GDK_BACKEND="x11",
               WEBKIT_DISABLE_DMABUF_RENDERER="1", LANG="C.UTF-8")
    env.pop("WAYLAND_DISPLAY", None)
    app = subprocess.Popen([binary], env=env, stdout=subprocess.DEVNULL)
    try:
        yield app
    finally:
        if app.poll() is None:
            app.terminate()
        app.wait(timeout=10)


def nodes(root, depth=0):
    if root is None or depth > 35:
        return
    try:
        yield root, root.get_name()
        for i in range(root.get_child_count()):
            yield from nodes(root.get_child_at_index(i), depth + 1)
    except GLib.Error:
        # WebKit discards old accessible nodes as navigation replaces a page.
        return


def find(*labels, button=False, field=False):
    deadline = monotonic() + 35
    while monotonic() < deadline:
        names = []
        for node, name in nodes(Atspi.get_desktop(0)):
            if field and node.get_role() not in (Atspi.Role.ENTRY, Atspi.Role.TEXT):
                continue
            matches = (name or "").startswith(labels) if field else name in labels
            if matches and (not button or node.get_n_actions()):
                return node
            if name and len(names) < 60:
                names.append(name)
        sleep(0.015)
    raise TimeoutError((labels, names))


def type_number(field, number):
    # WebKitGTK exposes search fields without the AT-SPI EditableText interface.
    if not field.grab_focus():
        raise RuntimeError("Could not focus the vacancy search field")
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    if not display:
        raise RuntimeError("Xvfb is unavailable")
    try:
        for digit in str(number):
            code = x11.XKeysymToKeycode(display, ord(digit))
            xtest.XTestFakeKeyEvent(display, code, 1, 0)
            xtest.XTestFakeKeyEvent(display, code, 0, 0)
    finally:
        x11.XCloseDisplay(display)


def measure(results, key, trigger, *labels, refill=None):
    started = monotonic()
    if not trigger.do_action(0):
        raise RuntimeError(f"Could not activate {trigger.get_name()}")
    find(*labels)
    if refill:
        find(refill)
    results[key] = round((monotonic() - started) * 1000)
    print(key, results[key], "ms", flush=True)


def memory_mib(pid):
    # Count WebKit subprocesses too. PSS prorates shared pages across users.
    def pss(pid):
        process = Path(f"/proc/{pid}")
        rows = (process / "smaps_rollup").read_text().splitlines()
        own = next(int(row.split()[1]) for row in rows if row.startswith("Pss:"))
        children = {child for file in process.glob("task/*/children") for child in file.read_text().split()}
        return own + sum(pss(child) for child in children)

    try:
        return round(pss(pid) / 1024, 1)
    except OSError:
        return None  # Some kernels restrict smaps, or a child may have just exited.


def run(args, root):
    count = args.count
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    schema_profile = root / "bootstrap"
    schema_profile.mkdir()
    db = root / filename
    db.parent.mkdir()
    # Do not reuse the first launch's onboarding state in the populated profile.
    with launch(args.binary, schema_profile):
        find("Перейти к вакансиям", "Go to vacancies")
    (schema_profile / filename).rename(db)
    version = seed(db, count)
    print(f"Schema {version}, {count} vacancies, {db.stat().st_size // 1024**2} MiB", flush=True)
    if version < 29 and count > 100 and not args.baseline:
        raise RuntimeError("Use --baseline with builds that render the entire inbox")
    results = {}
    memory = {}
    for turn in range(1 if args.baseline else 2):
        prefix = "restart_" if turn else ""
        started = monotonic()
        with launch(args.binary, root) as app:
            find("Недельная сводка", "Weekly summary")
            results[prefix + "home"] = round((monotonic() - started) * 1000)
            print(prefix + "home", results[prefix + "home"], "ms", flush=True)
            memory[prefix + "home"] = memory_mib(app.pid)
            jobs = find(f"Вакансии {count}", f"Vacancies {count}", button=True)
            measure(results, prefix + "collection", jobs, f"Engineer {count}")
            memory[prefix + "collection"] = memory_mib(app.pid)
            if not turn:
                measure(results, "next_page", find("Дальше", "Next", button=True), f"Engineer {count - 20}")
                if count > 40:
                    measure(results, "last_page", find("Последняя", "Last", button=True), "Engineer 1")
                search = find("Поиск", "Search", field=True)
                start = monotonic()
                type_number(search, count)
                find(f"Engineer {count}", button=True)
                results["search"] = round((monotonic() - start) * 1000)
                measure(results, "clear_search", find("Сбросить фильтры", "Clear filters", button=True),
                        f"Engineer {count - 1}")
                measure(results, "return_home", find("Главная", "Home", button=True),
                        "Недельная сводка", "Weekly summary")
                measure(results, "return_collection", find(f"Вакансии {count}", f"Vacancies {count}", button=True),
                        f"Engineer {count}")
            if args.baseline:
                break
            inbox = find("Новые вакансии", "New vacancies", button=True)
            measure(results, prefix + "inbox", inbox, "В избранное", "Favorite")
            memory[prefix + "inbox"] = memory_mib(app.pid)
            if not turn:
                measure(results, "favorite", find("В избранное", "Favorite", button=True),
                        "Избранное · 1", "Favorites · 1", refill=f"Engineer {count - 20}")
            else:
                measure(results, "reopen_favorites", find("Избранное · 1", "Favorites · 1", button=True),
                        "Убрать из избранного", "Remove favorite")
                find(f"Engineer {count}")
                # Open the selected draft only. Never activate the submission button.
                prepare = find("Подготовить отклик", "Prepare application", button=True)
                measure(results, "prepared", prepare, "Открыть вакансию", "View job")
                find(f"Engineer {count}")
        with sqlite3.connect(db) as conn:
            rows = conn.execute("SELECT vacancy_id FROM vacancy_inbox WHERE status='favorite'").fetchall()
            if rows != [(count,)] or conn.execute("SELECT COUNT(*) FROM vacancy").fetchone()[0] != count:
                raise AssertionError(rows)
            if conn.execute("SELECT COUNT(*) FROM application").fetchone()[0] != len(range(1, count, 500)):
                raise AssertionError("Opening a draft must leave the tracker unchanged")
    print(json.dumps({"count": count, "schema": version, "milliseconds": results, "pssMiB": memory}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/careerassist-desktop"))
    parser.add_argument("--count", type=int, default=50_000)
    parser.add_argument("--baseline", action="store_true", help="Skip the unbounded inbox on older builds")
    args = parser.parse_args()
    if args.count <= 20:
        parser.error("use at least 21 vacancies to check the second page")
    if "CAREERASSIST_SCALE_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory(prefix="careerassist-session-") as session:
            env = dict(os.environ, CAREERASSIST_SCALE_SESSION="1", XDG_RUNTIME_DIR=session, HOME=session)
            for key in ("AT_SPI_BUS_ADDRESS", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
                env.pop(key, None)
            command = ["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, *sys.argv]
            sys.exit(subprocess.run(command, env=env).returncode)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    with tempfile.TemporaryDirectory(prefix="careerassist-scale-") as directory:
        run(args, Path(directory))
