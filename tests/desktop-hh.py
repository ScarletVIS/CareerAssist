#!/usr/bin/python3
"""Exercise Tauri → bundled Playwright → SQLite with synthetic hh.ru and LinkedIn pages.

On Linux use /usr/bin/python3 tests/desktop-hh.py --python /abs/venv/bin/python
with the test dependencies of desktop-scale.py and Chromium for this Playwright.
"""
import argparse
import importlib.util
import os
from pathlib import Path
import shlex
import sqlite3
import subprocess
import sys
import tempfile
from time import monotonic, sleep

# Installed only in the private test profile as the test interpreter. Route
# all requests before the adapter runs, without a test switch in production.
DRIVER = '''
import runpy, sys
from pathlib import Path
script = Path(sys.argv[-1])
sys.path.insert(0, str(script.parent))
import browser_hh
import browser_linkedin
read = browser_hh.read
connect = browser_linkedin.connect
browse = browser_linkedin.browse

def offline(context, interactive, *args, **kwargs):
    status = "Отклик отправлен" if interactive else "Приглашение"
    body = f"""<html><body>
      <article data-qa="negotiations-item" data-topic-id="55">
        <a href="/vacancy/3">Engineer 3</a><a href="/employer/2">Компания 3</a>
        <div data-qa="negotiations-item-status">{status}</div>
        <button type="button" data-qa="negotiations-item-chat"
          onclick="document.getElementById('chat').hidden=false">Чат</button>
        <div id="chat" hidden><div data-message-id="77">
          <span data-qa="chatik-message-author">HR</span>
          <span data-qa="chatik-message-text">Test meeting</span><time>11:10</time>
        </div></div>
      </article>
      <article data-qa="negotiations-item" data-topic-id="56">
        <a href="/vacancy/777">Remote QA</a><a href="/employer/9">Remote Inc</a>
        <div data-qa="negotiations-item-status">Отказ</div>
        <button type="button" data-qa="negotiations-item-chat"
          onclick="document.getElementById('empty').hidden=false">Чат</button>
        <div id="empty" hidden data-qa="chatik-empty">Нет сообщений</div>
      </article></body></html>"""
    def respond(route):
        if route.request.url == browser_hh.SIGN_IN and interactive:
            route.fulfill(body='<script>history.replaceState(null,"","/applicant/negotiations")</script>' + body,
                          content_type="text/html; charset=utf-8")
        elif route.request.url == browser_hh.LIST and route.request.method == 'GET':
            route.fulfill(body=body, content_type="text/html; charset=utf-8")
        else:
            route.abort()
    context.route("**/*", respond)
    return read(context, interactive, *args, **kwargs)

def linkedin_offline(route):
    if route.request.method != "GET":
        return route.abort()
    if route.request.url == browser_linkedin.SIGN_IN:
        body = """<nav id="global-nav">Member</nav><script>
          localStorage.setItem("test-profile", "linkedin");
          history.replaceState(null, "", "/feed/");
        </script>"""
    elif route.request.url in ("https://www.linkedin.com/jobs/",
                                "https://www.linkedin.com/jobs/search/?keywords=123"):
        body = """<script>
          if (localStorage.getItem("test-profile") === "linkedin")
            document.write("<h1>Offline jobs</h1>");
        </script>"""
    else:
        return route.abort()
    route.fulfill(body=body, content_type="text/html; charset=utf-8")

def offline_connect(context):
    context.route("**/*", linkedin_offline)
    browser_linkedin.SIGN_IN_SECONDS = 5
    return connect(context)

def offline_browse(context, url):
    from playwright.sync_api import Page
    from unittest.mock import patch
    context.route("**/*", linkedin_offline)
    wait = Page.wait_for_timeout

    def close_after_reading(page, delay):
        wait(page, delay)
        assert page.url == url
        assert page.get_by_text("Offline jobs").is_visible()
        marker = "search" if "/jobs/search/" in url else "jobs"
        page.close()
        Path(__file__).with_name("visited-" + marker).touch()

    with patch.object(Page, "wait_for_timeout", close_after_reading):
        return browse(context, url)

browser_hh.read = offline
browser_linkedin.connect = offline_connect
browser_linkedin.browse = offline_browse
runpy.run_path(str(script), run_name="__main__")
'''


def wait_for(label, role=None, action=False, contains=False):
    end = monotonic() + 24
    while monotonic() < end:
        names = []
        for node, name in scale.nodes(Atspi.get_desktop(0)):
            if name:
                names.append(name)
            matches = label in (name or "") if contains else name == label
            if not matches or role is not None and node.get_role() != role:
                continue
            if not action or node.do_action(0):
                return node
        sleep(.1)
    raise AssertionError((label, names[-45:]))


def click(label, role=None):
    wait_for(label, role or Atspi.Role.PUSH_BUTTON, True)
    print("OK", label, flush=True)


def snapshot(db):
    with sqlite3.connect(db) as conn:
        return [conn.execute("SELECT count(*) FROM " + table).fetchone()[0]
                for table in ("application", "hh_connection", "hh_thread", "hh_status_event", "hh_message")]


def linkedin_connected(db):
    with sqlite3.connect(db) as conn:
        profiles = conn.execute("SELECT profile,needs_login FROM linkedin_connection").fetchall()
    if not profiles:
        return False
    assert len(profiles) == 1 and profiles[0][1] == 0
    profile = db.parent / profiles[0][0]
    assert profile.name.startswith("linkedin-profile-") and profile.is_dir()
    return True


def verify_visit(root, marker):
    end = monotonic() + 20
    while monotonic() < end:
        if (root / ("visited-" + marker)).exists():
            print("OK LinkedIn profile", marker, flush=True)
            return
        sleep(.1)
    raise AssertionError(("Missing LinkedIn session marker", marker))


def run(root, binary, python):
    worker = root / "offline.py"
    worker.write_text(DRIVER)
    interpreter = root / "test-python"
    interpreter.write_text(f'#!/bin/sh\nexec {shlex.quote(python)} -I -B -X utf8 {shlex.quote(str(worker))} "$@"\n')
    interpreter.chmod(0o700)
    os.environ["CAREERASSIST_BROWSER_PYTHON"] = str(interpreter)
    filename = Path("app.careerassist.desktop/careerassist.sqlite3")
    bootstrap = root / "bootstrap"
    bootstrap.mkdir()
    db = root / filename
    db.parent.mkdir()
    with scale.launch(binary, bootstrap):
        wait_for("Перейти к вакансиям")
    (bootstrap / filename).rename(db)
    scale.seed(db, 5)
    with scale.launch(binary, root):
        wait_for("Недельная сводка")
        click("Настройки")
        click("Подключения", Atspi.Role.PAGE_TAB)
        wait_for("Площадки")
        click("Подключить LinkedIn")
        wait_for("Смотреть вакансии", Atspi.Role.PUSH_BUTTON)
        assert linkedin_connected(db)
        click("Поиск вакансий")
        # Only the LinkedIn source has this input and a browser action.
        field = scale.find("Запрос, ссылка на вакансию или поиск LinkedIn", field=True)
        scale.type_number(field, 123)
        click("Смотреть в LinkedIn")
        verify_visit(root, "search")
        click("К настройкам")
        wait_for("Смотреть вакансии", Atspi.Role.PUSH_BUTTON)
        click("Настроить поиск")
        wait_for("Включить автопоиск", Atspi.Role.PUSH_BUTTON)
        click("Источники")
        click("Отклики")
        wait_for("Добавить отклик", Atspi.Role.PUSH_BUTTON)
        assert not any(name == "Подключить hh.ru" for _, name in scale.nodes(Atspi.get_desktop(0)))
        click("Настройки")
        click("Подключения", Atspi.Role.PAGE_TAB)
        wait_for("Площадки")
        click("Загружать переписку на это устройство", Atspi.Role.CHECK_BOX)
        click("Подключить hh.ru")
        wait_for("Проверить сейчас", Atspi.Role.PUSH_BUTTON)
        assert snapshot(db) == [2, 1, 2, 2, 1], snapshot(db)
        assert linkedin_connected(db)
        click("Открыть трекер")
        wait_for("Remote QA", action=True, contains=True)
        wait_for("Вакансия на hh.ru")
        click("Обновить hh.ru")
        end = monotonic() + 20
        while snapshot(db)[3] != 3 and monotonic() < end:
            sleep(.15)
        assert snapshot(db) == [2, 1, 2, 3, 1], snapshot(db)
        with sqlite3.connect(db) as conn:
            assert conn.execute("SELECT body FROM hh_message").fetchall() == [("Test meeting",)]
            assert conn.execute("SELECT vacancy_id,status FROM hh_thread ORDER BY external_id").fetchall() == [
                (3, "Приглашение"), (None, "Отказ")]
    with scale.launch(binary, root):
        wait_for("Недельная сводка")
        click("Отклики")
        wait_for("Engineer 3 · Компания 3 hh.ru · Приглашение",
                 action=True, contains=True)
        wait_for("Вакансия на hh.ru")
        wait_for("HR · 11:10 Test meeting")
        assert not any(name == "Настроить hh.ru" for _, name in scale.nodes(Atspi.get_desktop(0)))
        click("Настройки")
        click("Подключения", Atspi.Role.PAGE_TAB)
        wait_for("Площадки")
        assert linkedin_connected(db)
        click("Смотреть вакансии")
        verify_visit(root, "jobs")
        click("Отключить LinkedIn")
        click("Отключить")
        wait_for("Подключить LinkedIn", Atspi.Role.PUSH_BUTTON)
        assert not linkedin_connected(db)
        assert not list(db.parent.glob("linkedin-profile-*"))
        assert snapshot(db) == [2, 1, 2, 3, 1], snapshot(db)
        assert len(list(db.parent.glob("hh-profile-*"))) == 1
        click("Отключить hh.ru")
        click("Отключить")
        wait_for("Подключить hh.ru", Atspi.Role.PUSH_BUTTON)
        assert snapshot(db) == [2, 0, 0, 0, 0], snapshot(db)
        assert not list(db.parent.glob("hh-profile-*"))
        click("Отклики")
        wait_for("Engineer 3 · Компания 3", contains=True)
        assert not any("Remote QA" in (name or "") for _, name in scale.nodes(Atspi.get_desktop(0)))
    print("PASS LinkedIn login, search and Jobs, hh.ru login, unified tracker, unmatched job, chat, restart, isolated disconnects")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--python", required=True)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/careerassist-desktop"))
    args = parser.parse_args()
    if not Path(args.python).is_absolute():
        parser.error("Pass the absolute path to Python in a Playwright environment")
    if "CA_HH_TEST_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory() as runtime:
            env = dict(os.environ, CA_HH_TEST_SESSION="1", XDG_RUNTIME_DIR=runtime, HOME=runtime)
            env.setdefault("PLAYWRIGHT_BROWSERS_PATH", str(Path.home() / ".cache/ms-playwright"))
            for key in ("AT_SPI_BUS_ADDRESS", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
                env.pop(key, None)
            sys.exit(subprocess.run(["xvfb-run", "-a", "dbus-run-session", "--", sys.executable, *sys.argv], env=env).returncode)
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    spec = importlib.util.spec_from_file_location("scale", Path(__file__).with_name("desktop-scale.py"))
    scale = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(scale)
    scale.Atspi, scale.GLib = Atspi, GLib
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory), args.binary.resolve(), args.python)
