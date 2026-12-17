#!/usr/bin/python3
"""Exercise Tauri → bundled Playwright → SQLite with synthetic hh.ru and LinkedIn pages.

On Linux use /usr/bin/python3 tests/desktop-hh.py --python /abs/venv/bin/python
with the test dependencies of desktop-scale.py and Chromium for this Playwright.
"""
import argparse
import ctypes
import importlib.util
import json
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
import_jobs = browser_linkedin.import_jobs
scheduled = Path(__file__).with_name("scheduled")
if scheduled.exists():
    import os
    assert not os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY")
    from playwright.sync_api import BrowserType
    launch = BrowserType.launch_persistent_context
    def background_only(browser, profile, **kwargs):
        # Fail before opening a window if the scheduler ever uses visible mode.
        assert kwargs["headless"] is True
        return launch(browser, profile, **kwargs)
    BrowserType.launch_persistent_context = background_only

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
    if Path(__file__).with_name("hh-captcha").exists():
        body = '<input name="captchaText">'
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
        body = """<nav id="global-nav">Member</nav><input name="captchaText"><script>
          setTimeout(() => document.querySelector('input').remove(), 1400);
          localStorage.setItem("test-profile", "linkedin");
          history.replaceState(null, "", "/feed/");
        </script>"""
    elif route.request.url in ("https://www.linkedin.com/jobs/",
                               "https://www.linkedin.com/jobs/search/?keywords=123",
                               "https://www.linkedin.com/jobs/search/?keywords=123&sortBy=DD",
                               "https://www.linkedin.com/jobs/collections/recommended/",
                               "https://www.linkedin.com/jobs/view/901/",
                               "https://www.linkedin.com/jobs/view/902/"):
        if Path(__file__).with_name("expired-session").exists():
            return route.fulfill(body='<nav class="guest-nav">Sign in</nav>', content_type="text/html")
        body = """<body><nav id="global-nav">Member</nav><h1>Offline jobs</h1>"""
        if route.request.url.endswith("/view/902/"):
            body = """<body><nav id="global-nav">Member</nav><h1>QA Lead</h1>
              <div id="job-details">Lead the QA team.</div>"""
        elif route.request.url.endswith("/view/901/"):
            body = """<body><nav id="global-nav">Member</nav><h1>Platform Developer</h1>
              <div id="job-details">Develop Rust services using SQL.</div>"""
        elif not route.request.url.endswith("/jobs/"):
            recommended = "/collections/" in route.request.url
            job, title = ("902", "QA Lead") if recommended else ("901", "Platform Developer")
            description = ""
            if recommended and not scheduled.exists():
                description = '<div class="show-more-less-html__markup">Lead the QA team.</div>'
            body += f"""<main><ul class="jobs-search__results-list">
              <li class="job-card-container" data-job-id="{job}">
                <a class="job-card-list__title" href="/jobs/view/{job}/?trk=test">{title}</a>
                <span class="job-card-container__primary-description">Example Labs</span>
                <span class="job-card-container__metadata-item">Berlin</span>
                {description}
              </li></ul></main>"""
        body += """<script>
          if (localStorage.getItem("test-profile") !== "linkedin")
            document.body.innerHTML = '<nav class="guest-nav">Sign in</nav>';
        </script></body>"""
    else:
        return route.abort()
    route.fulfill(body=body, content_type="text/html; charset=utf-8")

def offline_connect(context, **kwargs):
    context.route("**/*", linkedin_offline)
    browser_linkedin.SIGN_IN_SECONDS = 5
    return connect(context, **kwargs)

def offline_browse(context, url):
    from playwright.sync_api import Page
    from unittest.mock import patch
    context.route("**/*", linkedin_offline)
    wait = Page.wait_for_timeout

    def close_after_reading(page, delay):
        wait(page, delay)
        if page.url == "about:blank":
            return
        assert page.url == url
        assert page.get_by_text("Offline jobs").is_visible()
        marker = "search" if "/jobs/search/" in url else "jobs"
        page.close()
        Path(__file__).with_name("visited-" + marker).touch()

    with patch.object(Page, "wait_for_timeout", close_after_reading):
        return browse(context, url)

def offline_import(context, url, limit):
    context.route("**/*", linkedin_offline)
    if scheduled.exists():
        with scheduled.open("a") as log:
            print(url, file=log)
    return import_jobs(context, url, limit)

browser_hh.read = offline
browser_linkedin.connect = offline_connect
browser_linkedin.browse = offline_browse
browser_linkedin.import_jobs = offline_import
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
    for node, _ in scale.nodes(Atspi.get_desktop(0)):
        if "Text" in node.get_interfaces():
            text = Atspi.Text.get_text(node, 0, -1)
            if text and ("LinkedIn" in text or "Chromium" in text or "браузер" in text):
                print("Diagnostic:", text[:250], flush=True)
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


def linkedin_posts(db):
    with sqlite3.connect(db) as conn:
        return conn.execute("""SELECT url,title,company,COALESCE(reviewed_description,description) FROM vacancy_intake
            WHERE url LIKE 'https://www.linkedin.com/%' ORDER BY url""").fetchall()


def import_linkedin(db):
    click("Загрузить из аккаунта")
    wait_for("Platform Developer", contains=True)
    assert linkedin_posts(db) == []
    click("Загрузить описание")
    end = monotonic() + 24
    while monotonic() < end:
        if not any(name == "Загрузить описание" for _, name in scale.nodes(Atspi.get_desktop(0))):
            break
        sleep(.15)
    click("Сохранить выбранные")
    expected = []
    for number, title, text in [(901, "Platform Developer", "Develop Rust services using SQL."),
                                (902, "QA Lead", "Lead the QA team.")]:
        if number == 902:
            click("Загрузить рекомендации")
            wait_for(title, contains=True)
            assert linkedin_posts(db) == expected
            click("Сохранить выбранные")
        expected.append((f"https://www.linkedin.com/jobs/view/{number}", title, "Example Labs", text))
        end = monotonic() + 10
        while linkedin_posts(db) != expected and monotonic() < end:
            sleep(.1)
        assert linkedin_posts(db) == expected, linkedin_posts(db)
    print("OK LinkedIn search, member description, recommendations and explicit saves", flush=True)
    return expected


def prepare_profile(root, binary, python):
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
    return db


def scheduled_posts(db):
    with sqlite3.connect(db) as conn:
        posts = conn.execute("""
            SELECT s.linkedin_mode,p.url,p.has_description,p.draft FROM linkedin_search_post p
            JOIN linkedin_search s ON s.id=p.search_id ORDER BY s.id,p.id""").fetchall()
    result = []
    for mode, url, has_description, encoded in posts:
        draft = json.loads(encoded)
        assert draft["url"] == url and bool(draft["description"]) == bool(has_description)
        result.append((mode, url, draft["title"], draft["description"]))
    return result


def add_schedule(binary, root, db, mode, query):
    # Keep the clock paused while editing. Only a subsequent launch may run the source.
    with sqlite3.connect(db) as conn:
        conn.execute("UPDATE linkedin_cooldown SET blocked_until=unixepoch()+3600")
    with scale.launch(binary, root):
        wait_for("Недельная сводка")
        click("Настройки")
        click("Подключения", Atspi.Role.PAGE_TAB)
        click("Настроить поиск")
        wait_for("Включить автопоиск", Atspi.Role.PUSH_BUTTON)
        select = wait_for("Режим LinkedIn", Atspi.Role.COMBO_BOX, contains=True)
        assert select.grab_focus()
        x11, xtest = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXtst.so.6")
        x11.XOpenDisplay.restype = ctypes.c_void_p
        display = ctypes.c_void_p(x11.XOpenDisplay(None))
        assert display
        try:
            down = 0xFF54
            for key in [down] * (1 if query else 2):
                for pressed in (1, 0):
                    xtest.XTestFakeKeyEvent(display, x11.XKeysymToKeycode(display, key), pressed, 0)
        finally:
            x11.XCloseDisplay(display)
        wait_for("Поиск через аккаунт" if query else "Рекомендации LinkedIn", Atspi.Role.COMBO_BOX, contains=True)
        if query:
            field = scale.find("Запрос или ссылка на поиск", field=True)
            scale.type_number(field, query)
        click("Включить автопоиск")
        end = monotonic() + 8
        while monotonic() < end:
            with sqlite3.connect(db) as conn:
                saved = conn.execute("SELECT linkedin_mode,input,enabled FROM linkedin_search ORDER BY id DESC LIMIT 1").fetchone()
            if saved == (mode, query, 1):
                break
            sleep(.1)
        else:
            raise AssertionError((mode, query, saved))
    with sqlite3.connect(db) as conn:
        conn.execute("UPDATE linkedin_cooldown SET blocked_until=0")


def run_scheduled(root, binary, python):
    """Each launch has one due source or one queued description, with the original browser profile."""
    db = prepare_profile(root, binary, python)
    with scale.launch(binary, root):
        wait_for("Недельная сводка")
        click("Настройки")
        click("Подключения", Atspi.Role.PAGE_TAB)
        click("Подключить LinkedIn")
        wait_for("Смотреть вакансии", Atspi.Role.PUSH_BUTTON)
        assert linkedin_connected(db)
    log = root / "scheduled"
    log.touch()
    expected = []
    visits = []

    def automatic_run(mode, target, description=False, expired=False):
        visits.append(target)
        with scale.launch(binary, root):
            wait_for("Недельная сводка")
            end = monotonic() + 45
            while monotonic() < end:
                with sqlite3.connect(db) as conn:
                    last_run, error, enabled = conn.execute(
                        "SELECT last_run,last_error,enabled FROM linkedin_search WHERE linkedin_mode=?", (mode,)
                    ).fetchone()
                    needs_login, = conn.execute("SELECT needs_login FROM linkedin_connection").fetchone()
                if expired:
                    if needs_login and error:
                        assert "Sign in to LinkedIn" in error and not enabled, (mode, error, enabled)
                        break
                else:
                    assert not needs_login and not error and enabled, (mode, error, needs_login)
                    if last_run is not None and scheduled_posts(db) == expected and log.read_text().splitlines() == visits:
                        break
                sleep(.15)
            else:
                raise AssertionError((mode, target, last_run, error, scheduled_posts(db), log.read_text()))
        assert log.read_text().splitlines() == visits
        assert scheduled_posts(db) == expected
        assert linkedin_posts(db) == []  # No AI provider or manual save in this profile.
        print("OK LinkedIn headless", mode, "description" if description else "search",
              "login required" if expired else "persisted", flush=True)

    jobs = "https://www.linkedin.com/jobs/"
    search = jobs + "search/?keywords=123&sortBy=DD"
    recommendations = jobs + "collections/recommended/"
    for mode, query, target, number, title, body in (
            ("account", "123", search, 901, "Platform Developer", "Develop Rust services using SQL."),
            ("recommendations", "", recommendations, 902, "QA Lead", "Lead the QA team.")):
        add_schedule(binary, root, db, mode, query)
        url = jobs + "view/" + str(number)
        expected.append((mode, url, title, ""))
        automatic_run(mode, target)
        expected[-1] = (mode, url, title, body)
        automatic_run(mode, url + "/", description=True)
        # Trigger another scan after restart. Existing descriptions must not be lost or fetched twice.
        with sqlite3.connect(db) as conn:
            conn.execute("UPDATE linkedin_search SET next_at=0,last_run=NULL WHERE linkedin_mode=?", (mode,))
        automatic_run(mode, target)

    (root / "expired-session").touch()
    with sqlite3.connect(db) as conn:
        conn.execute("UPDATE linkedin_search SET next_at=0,last_run=NULL WHERE linkedin_mode='account'")
    automatic_run("account", search, expired=True)
    print("PASS LinkedIn headless search, recommendations, descriptions, deduplication, restart and expired login")


def run(root, binary, python):
    db = prepare_profile(root, binary, python)
    with scale.launch(binary, root):
        wait_for("Недельная сводка")
        click("Настройки")
        click("Подключения", Atspi.Role.PAGE_TAB)
        wait_for("Площадки")
        click("Подключить LinkedIn")
        wait_for("Смотреть вакансии", Atspi.Role.PUSH_BUTTON)
        assert linkedin_connected(db)
        log = db.parent / "site-alerts.jsonl"
        assert json.loads(log.read_text())["action"] == "connect"
        wait_for("Уведомления, новых 1", action=True)
        wait_for("LinkedIn запрашивает CAPTCHA")
        click("Закрыть уведомления")
        click("Поиск вакансий")
        # Only the LinkedIn source has this input and a browser action.
        field = scale.find("Запрос, ссылка на вакансию или поиск LinkedIn", field=True)
        scale.type_number(field, 123)
        click("Смотреть в LinkedIn")
        verify_visit(root, "search")
        # The test browser writes the visit marker before the native command
        # releases its profile lock. Wait for the UI to accept the next request.
        end = monotonic() + 10
        while monotonic() < end:
            view = wait_for("Смотреть в LinkedIn", Atspi.Role.PUSH_BUTTON)
            if view.get_state_set().contains(Atspi.StateType.ENABLED):
                break
            sleep(.1)
        saved = import_linkedin(db)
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
        click("Проверять каждые 10 минут, пока приложение запущено", Atspi.Role.CHECK_BOX)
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
        assert linkedin_posts(db) == saved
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
        assert linkedin_posts(db) == saved
        assert not list(db.parent.glob("linkedin-profile-*"))
        assert snapshot(db) == [2, 1, 2, 3, 1], snapshot(db)
        assert len(list(db.parent.glob("hh-profile-*"))) == 1
        (root / "hh-captcha").touch()
        click("Проверить сейчас")
        wait_for("Войти снова", Atspi.Role.PUSH_BUTTON)
        with sqlite3.connect(db) as conn:
            assert conn.execute("SELECT automatic,needs_login FROM hh_connection").fetchone() == (0, 1)
        assert snapshot(db) == [2, 1, 2, 3, 1]
        events = [json.loads(line) for line in log.read_text().splitlines()]
        assert [(event["provider"], event["action"], event["event"]) for event in events] == [
            ("linkedin", "connect", "captcha"), ("hh", "sync", "captcha")]
        assert all(set(event) == {"provider", "action", "event", "timestamp"} for event in events)
        wait_for("Уведомления, новых 1", action=True)
        wait_for("hh.ru запрашивает CAPTCHA")
        click("Закрыть уведомления")
        click("Отключить hh.ru")
        click("Отключить")
        wait_for("Подключить hh.ru", Atspi.Role.PUSH_BUTTON)
        assert snapshot(db) == [2, 0, 0, 0, 0], snapshot(db)
        assert not list(db.parent.glob("hh-profile-*"))
        click("Отклики")
        wait_for("Engineer 3 · Компания 3", contains=True)
        assert not any("Remote QA" in (name or "") for _, name in scale.nodes(Atspi.get_desktop(0)))
    print("PASS CAPTCHA alerts and log, LinkedIn login, search and Jobs, hh.ru login, unified tracker, unmatched job, chat, restart, isolated disconnects")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--python", required=True)
    parser.add_argument("--binary", type=Path, default=Path("target/debug/careerassist-desktop"))
    parser.add_argument("--scheduled-only", action="store_true", help="Run only the scheduled LinkedIn scenario")
    args = parser.parse_args()
    if not Path(args.python).is_absolute():
        parser.error("Pass the absolute path to Python in a Playwright environment")
    if "CA_HH_TEST_SESSION" not in os.environ:
        with tempfile.TemporaryDirectory() as runtime:
            env = dict(os.environ, CA_HH_TEST_SESSION="1", XDG_RUNTIME_DIR=runtime, HOME=runtime,
                       XDG_SESSION_TYPE="x11", GDK_BACKEND="x11")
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
    if not args.scheduled_only:
        with tempfile.TemporaryDirectory() as directory:
            run(Path(directory), args.binary.resolve(), args.python)
    with tempfile.TemporaryDirectory() as directory:
        run_scheduled(Path(directory), args.binary.resolve(), args.python)
