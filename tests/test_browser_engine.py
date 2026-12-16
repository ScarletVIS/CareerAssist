"""Offline tests. Run with the optional Playwright environment and Chromium installed."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
sys.path.insert(0, str(SCRIPTS))
import browser_hh as hh
import browser_linkedin as linkedin

ENGINE = SCRIPTS / "browser-engine.py"
spec = importlib.util.spec_from_file_location("engine", ENGINE)
engine = importlib.util.module_from_spec(spec)
spec.loader.exec_module(engine)


def invoke(**options):
    proc = subprocess.run([sys.executable, "-I", str(ENGINE)], check=True, timeout=20,
                          capture_output=True, input=json.dumps(options).encode())
    assert not proc.stderr, proc.stderr
    return json.loads(proc.stdout)


def card(vacancy="47", status="Отклик отправлен", topic="", button=""):
    return f"""
        <div data-qa="negotiations-item" data-topic-id="{topic}">
          <a data-qa="negotiations-item-vacancy-link"
             href="/vacancy/{vacancy}?from=account">Инженер {vacancy}</a>
          <a href="/employer/27">Пример</a>
          <p>{status}</p>
          {button}
        </div>"""


def chat_card(vacancy, text):
    return card(vacancy, "Приглашение", vacancy + "6", f"""
        <button type="button" data-qa="negotiations-item-chat"
                onclick="document.querySelector('#m{vacancy}').hidden = false">Чат</button>
        <section hidden id="m{vacancy}">
          <div data-message-id="888">
            <span data-qa="chatik-message-author">Компания</span>
            <span data-qa="chatik-message-text">{text}</span>
            <time>13:12</time>
          </div>
          <div data-message-id="123" hidden><span data-qa="chatik-message-text">Скрыто</span></div>
        </section>""")


JOBS = "https://www.linkedin.com/jobs/"
MEMBER_NAV = '<nav id="global-nav"><a href="/jobs/">Jobs</a></nav>'


class EngineTests(unittest.TestCase):
    def test_linkedin_accepts_only_canonical_job_destinations(self):
        for target in (JOBS, JOBS + "view/426/", JOBS + "search/?keywords=Rust+developer&f_WT=2"):
            self.assertTrue(linkedin.jobs_url(target), target)
        for target in (None, "", "http://www.linkedin.com/jobs/", "https://www.linkedin.com:443/jobs/",
                       "https://www.linkedin.com.evil.example/jobs/", "https://www.linkedin.com@evil.example/jobs/",
                       "https://evil.example@www.linkedin.com/jobs/", "https://www.linkedin.com/feed/",
                       JOBS + "view/1/?next=x", JOBS + "view/1/../", JOBS + "view/abc/",
                       JOBS + "search/", JOBS + "search/?keywords=Rust#frag",
                       JOBS + "search/?keywords=Rust\n", JOBS + "%2e%2e/", "file:///jobs/"):
            self.assertFalse(linkedin.jobs_url(target), target)

    def test_linkedin_has_no_background_read_or_arbitrary_navigation_action(self):
        for request in (dict(provider="linkedin", action="sync"),
                        dict(provider="linkedin", action="connect", readMessages=True),
                        dict(provider="linkedin", action="connect", url=JOBS),
                        dict(provider="linkedin", action="browse", url="https://example.org/jobs/"),
                        dict(provider="hh", action="browse", url=JOBS)):
            self.assertEqual(invoke(**request), engine.reply("layout"))

    @unittest.skipUnless(importlib.util.find_spec("playwright") and os.environ.get("DISPLAY"),
                         "requires Playwright and Xvfb")
    def test_linkedin_sign_in_and_browse_are_visible_and_share_the_dedicated_profile(self):
        from playwright.sync_api import BrowserType, Page

        launch = BrowserType.launch_persistent_context
        wait = Page.wait_for_timeout
        modes = []
        requests = []

        def offline_launch(browser, path, **kwargs):
            modes.append((kwargs["headless"], kwargs["chromium_sandbox"]))
            context = launch(browser, path, **kwargs)

            def respond(route):
                requests.append(route.request.url)
                if route.request.url == linkedin.SIGN_IN:
                    html = MEMBER_NAV + """<script>
                        localStorage.setItem("synthetic","ok");
                        history.replaceState(null, "", "/feed/");
                    </script>"""
                elif route.request.url == JOBS:
                    html = """<script>
                        if (localStorage.getItem("synthetic") !== "ok")
                            history.replaceState(null, "", "/authwall");
                        else document.write("<h1>Synthetic jobs</h1>");
                    </script>"""
                else:
                    route.abort()
                    return
                route.fulfill(body=html, content_type="text/html; charset=utf-8")
            context.route("**/*", respond)
            return context

        def close_after_reading(page, delay):
            wait(page, delay)
            if page.url == JOBS:
                self.assertTrue(page.get_by_text("Synthetic jobs").is_visible())
                page.close()

        with (tempfile.TemporaryDirectory() as temp,
              patch.object(BrowserType, "launch_persistent_context", offline_launch),
              patch.object(linkedin, "SIGN_IN_SECONDS", 3),
              patch.object(Page, "wait_for_timeout", close_after_reading)):
            profile = Path(temp) / "linkedin"
            options = dict(provider="linkedin", profile=str(profile), readMessages=False)
            self.assertEqual(engine.run(dict(options, action="browse", url=JOBS)), engine.reply("login"))
            self.assertFalse(profile.exists())
            self.assertEqual(engine.run(dict(options, action="connect")), engine.reply("ok"))
            self.assertEqual(engine.run(dict(options, action="browse", url=JOBS)), engine.reply("ok"))
            self.assertEqual(modes, [(False, True), (False, True)])
            self.assertEqual(requests, [linkedin.SIGN_IN, JOBS])
            self.assertFalse((profile / "careerassist-progress.json").exists())

    def test_bad_provider_cannot_select_a_url(self):
        self.assertEqual(invoke(provider="https://example.com", action="sync"),
                         {"result": "layout", "items": [], "partial": False})

    def test_only_negotiations_urls(self):
        self.assertTrue(hh.list_page("https://spb.hh.ru/applicant/negotiations?page=1"))
        for target in ("http://hh.ru", "https://hh.ru.evil.example", "https://hh.ru@evil.example",
                       "https://not-hh.ru", "https://hh.ru:8443", "file:///tmp/"):
            self.assertFalse(hh.list_page(target + hh.LIST_PATH))

    def test_response_budget_keeps_status_and_latest_message(self):
        item = dict(status="Отказ", messages=[dict(text="x" * 500), dict(text="Последнее")])
        with patch.object(engine, "MAX_RESPONSE", 300):
            payload = engine.encode(engine.reply("ok", [item]))
        self.assertLess(len(payload), 300)
        self.assertEqual(json.loads(payload), {"result": "ok", "partial": True, "items": [
            {"status": "Отказ", "messages": [{"text": "Последнее"}]}]})

    def test_older_threads_rotate_even_with_unread_priority(self):
        state = {}
        chats = [(i >= 7, str(i), hh.LIST + "?page=" + str(i // 10)) for i in range(30)]
        seen = set()
        for _ in range(10):
            order = hh.chat_order(chats, state)
            batch = [next(order) for _ in range(hh.MAX_CHATS)]
            self.assertEqual(batch[:4], chats[:4])
            seen.update(batch)
        self.assertEqual(len(seen), len(chats))

    @unittest.skipUnless(importlib.util.find_spec("playwright") and os.environ.get("DISPLAY"),
                         "requires Playwright and Xvfb")
    def test_visible_login_and_headless_restart_share_only_a_dedicated_profile(self):
        from playwright.sync_api import BrowserType

        launch = BrowserType.launch_persistent_context
        modes = []

        def offline_launch(browser, path, **kwargs):
            modes.append(kwargs["headless"])
            context = launch(browser, path, **kwargs)
            first = """<input type="tel"><script>
              setTimeout(() => {
                localStorage.setItem("synthetic", "ok");
                history.replaceState(null, "", "/applicant/negotiations");
                document.body.innerHTML = %s;
              }, 550)
            </script>""" % json.dumps(card())
            second = """<script>
              if (localStorage.getItem("synthetic") === "ok") document.write(%s);
            </script>""" % json.dumps(card(status="Просмотрен"))
            page_html = second if kwargs["headless"] else first
            target = hh.LIST if kwargs["headless"] else hh.SIGN_IN
            context.route("**/*", lambda route: route.fulfill(
                status=200 if route.request.url == target else 404, body=page_html,
                content_type="text/html; charset=utf-8"))
            return context

        with tempfile.TemporaryDirectory() as temp, patch.object(BrowserType, "launch_persistent_context", offline_launch):
            options = dict(provider="hh", profile=str(Path(temp) / "isolated"))
            connected = engine.run(dict(options, action="connect"))
            self.assertEqual(connected["result"], "ok")
            self.assertEqual(connected["items"][0]["status"], "Отклик отправлен")
            synced = engine.run(dict(options, action="sync"))
            self.assertEqual(synced["result"], "ok")
            self.assertEqual(synced["items"][0]["status"], "Просмотрен")
            self.assertEqual(modes, [False, True])


@unittest.skipUnless(importlib.util.find_spec("playwright"), "optional Playwright environment")
class BrowserTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        from playwright.sync_api import sync_playwright
        cls.runtime = sync_playwright().start()
        cls.addClassCleanup(cls.runtime.stop)
        cls.browser = cls.runtime.chromium.launch(channel="chromium", chromium_sandbox=True)
        cls.addClassCleanup(cls.browser.close)

    def setUp(self):
        self.context = self.browser.new_context(service_workers="block")
        self.addCleanup(self.context.close)
        self.requests = []
        self.routes = {}
        self.context.route("**/*", self.handle)

    def handle(self, route):
        req = route.request
        self.requests.append((req.method, req.url))
        status, body = self.routes.get(req.url, (404, "Missing fixture"))
        route.fulfill(status=status, body=body, content_type="text/html; charset=utf-8")

    def read(self, html, chats=False, status=200):
        self.routes[hh.LIST] = status, html
        return hh.read(self.context, False, chats)

    def test_linkedin_waits_for_user_verification_and_visible_navigation(self):
        self.routes[linkedin.SIGN_IN] = 200, """<script>
           history.replaceState(null, "", "/checkpoint/challenge");
           setTimeout(() => history.replaceState(null, "", "/jobs/"), 450);
           setTimeout(() => document.body.innerHTML = %s, 1050);
        </script>""" % json.dumps(MEMBER_NAV)
        with patch.object(linkedin, "SIGN_IN_SECONDS", 4):
            linkedin.connect(self.context)
        self.assertTrue(self.context.pages[0].locator("#global-nav").is_visible())
        self.assertEqual(self.requests, [("GET", linkedin.SIGN_IN)])

    def test_linkedin_never_accepts_an_untrusted_or_public_landing_page(self):
        self.assertFalse(linkedin.trusted_path("https://www.linkedin.com.invalid/feed/"))
        public_nav = '<nav id="global-nav"><a href="/login?source=jobs">Sign in</a></nav>'
        for html in (MEMBER_NAV, '<script>history.replaceState(null, "", "/feed/")</script>',
                     public_nav + '<script>history.replaceState(null, "", "/jobs/search/")</script>',
                     MEMBER_NAV + '<script>history.replaceState(null, "", "/jobs-guest/")</script>',
                     '<nav class="guest-nav"><a href="/jobs/">Jobs</a></nav>'
                     '<script>history.replaceState(null, "", "/jobs/view/789/")</script>'):
            self.routes[linkedin.SIGN_IN] = 200, html
            with patch.object(linkedin, "SIGN_IN_SECONDS", .7), self.assertRaises(linkedin.Stop) as error:
                linkedin.connect(self.context)
            self.assertIn(error.exception.result, ("login", "cancelled"))

    def test_linkedin_signed_in_jobs_and_feed_landings_survive_navigation(self):
        from playwright.sync_api import Error, Locator

        count = Locator.count
        failures = ["Execution context was destroyed, most likely because of a navigation",
                    "Locator.count: Execution context destroyed"]

        def transient(locator):
            if failures:
                raise Error(failures.pop())
            return count(locator)

        paths = ["/feed", "/jobs", "/jobs/search/?keywords=QA", "/jobs/search-results/", "/jobs/view/789/", "/jobs/view/qa-789"]
        for path in paths:
            self.routes[linkedin.SIGN_IN] = 200, MEMBER_NAV + (
                '<script>history.replaceState(null, "", %s)</script>' % json.dumps(path))
            with (self.subTest(path=path), patch.object(linkedin, "SIGN_IN_SECONDS", 3),
                  patch.object(Locator, "count", transient)):
                linkedin.connect(self.context)
        self.assertFalse(failures)
        self.assertEqual(self.requests, [("GET", linkedin.SIGN_IN)] * len(paths))

    def test_linkedin_job_browser_stops_on_denials_and_sign_in_redirects(self):
        from playwright.sync_api import Page
        wait = Page.wait_for_timeout

        def guard(page, milliseconds):
            self.assertLess(len(delays), 3, "the browser stayed open after a redirect")
            delays.append(milliseconds)
            wait(page, milliseconds)

        for status, path, expected in (
                (401, "/jobs/", "login"), (403, "/jobs/", "challenge"), (429, "/jobs/", "challenge"),
                (500, "/jobs/", "network"), (200, "/authwall", "login"),
                (200, "/login", "login"), (200, "/checkpoint/challenge", "challenge")):
            delays = []
            with (self.subTest(status=status, path=path), patch.object(Page, "wait_for_timeout", guard),
                  self.assertRaises(linkedin.Stop) as stopped):
                self.routes[JOBS] = status, """<script>
                    setTimeout(() => history.replaceState(null, "", "%s"), 50);
                </script>""" % path
                linkedin.browse(self.context, JOBS)
            self.assertEqual(stopped.exception.result, expected)
        self.assertEqual(self.requests, [("GET", JOBS)] * 7)

    def test_linkedin_browse_recognizes_a_rendered_guest_listing_with_http_200(self):
        from playwright.sync_api import Error, Locator, Page

        url = JOBS + "view/123/"
        wait = Page.wait_for_timeout
        count = Locator.count

        def guard(page, delay):
            self.assertLess(len(polls), 4, "the worker missed the guest sign-in prompt")
            polls.append(delay)
            wait(page, delay)

        def interrupted(locator):
            if not polls:
                raise Error("Execution context was destroyed, most likely because of a navigation")
            return count(locator)

        for marker in ("guest-nav", "authwall", "contextual-sign-in-modal"):
            polls = []
            self.routes[url] = 200, """<main>Public job</main><script>
                setTimeout(() => document.body.innerHTML += '<div class="%s">Sign in</div>', 100);
            </script>""" % marker
            with (self.subTest(marker=marker), patch.object(Page, "wait_for_timeout", guard),
                  patch.object(Locator, "count", interrupted), self.assertRaises(linkedin.Stop) as stopped):
                linkedin.browse(self.context, url)
            self.assertEqual(stopped.exception.result, "login")
        self.assertEqual(self.requests, [("GET", url)] * 3)

    def test_linkedin_browse_ignores_transient_guest_navigation(self):
        from playwright.sync_api import Page

        self.routes[JOBS] = 200, '<nav class="guest-nav">Sign in</nav>'
        page = self.context.new_page()
        polls = []

        def finish_loading(tab, delay):
            if not polls:
                tab.set_content(MEMBER_NAV)
            else:
                tab.close()
            polls.append(delay)

        with patch.object(Page, "wait_for_timeout", finish_loading):
            linkedin.browse(self.context, JOBS)
        self.assertTrue(page.is_closed())
        self.assertEqual(len(polls), 2)

    def test_probe_and_missing_profile(self):
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory) / "missing"
            self.assertEqual(invoke(action="probe", provider="hh", profile=str(profile))["result"], "ok")
            self.assertEqual(invoke(action="sync", provider="hh", profile=str(profile))["result"], "login")
            self.assertFalse(profile.exists())

    def test_pages_and_fallback_status(self):
        self.routes[hh.LIST + "?page=1"] = 200, card("68", "Просмотрен", "700")
        html = card() + '<a href="?page=1" data-qa="pager-next">Дальше</a>'
        items, partial = self.read(html)
        self.assertFalse(partial)
        self.assertEqual([i["externalId"] for i in items], ["vacancy:47", "topic:700"])
        self.assertEqual([i["isApplication"] for i in items], [True, False])
        self.assertEqual(items[1]["status"], "Просмотрен")
        self.assertEqual(items[0]["company"], "Пример")

    def test_chat_previews_are_never_used_as_application_statuses(self):
        preview = '<span data-qa="negotiations-item-chat-preview"><span>Отклик отправлен</span></span>'
        message = '<div data-message-id="88"><span>Отклик доставлен</span></div>'
        html = (card("47", "Неизвестный статус", button=preview) +
                card("48", "Неизвестный статус", button=message) +
                card("49", preview + '<span>Приглашение</span>') +
                card("50", "Отклик отправлен"))
        items, partial = self.read(html, chats=False)
        self.assertTrue(partial)
        self.assertEqual([(i["vacancyId"], i["status"], i["isApplication"]) for i in items],
                         [("49", "Приглашение", False), ("50", "Отклик отправлен", True)])
        self.assertEqual(self.requests, [("GET", hh.LIST)])

    def test_newest_page_is_always_checked_and_older_pages_resume(self):
        state = {}
        for index in range(5):
            url = hh.LIST if not index else hh.LIST + f"?page={index}"
            next_link = f'<a rel="next" href="?page={index + 1}">Далее</a>' if index < 4 else ""
            self.routes[url] = 200, card(str(index + 1)) + next_link
        rows, partial = hh.read(self.context, False, False, state)
        self.assertTrue(partial)
        self.assertEqual([r["vacancyId"] for r in rows], ["1", "2", "3"])
        rows, partial = hh.read(self.context, False, False, state)
        self.assertFalse(partial)
        self.assertEqual([r["vacancyId"] for r in rows], ["1", "4", "5"])
        self.assertNotIn("page", state)

    def test_overlapping_titles_are_not_ids_and_unknown_cards_are_not_empty(self):
        html = card("51", "Отказ") + card("51", "Приглашение") + card("87")
        items, partial = self.read(html)
        self.assertTrue(partial)
        self.assertEqual([i["vacancyId"] for i in items], ["87"])
        with self.assertRaises(hh.Stop) as err:
            self.read(card(status="Изменённая разметка"))
        self.assertEqual(err.exception.result, "layout")

    def test_untrusted_next_link_is_not_followed(self):
        rows, partial = self.read(card() + '<a href="https://evil.example/" rel="next">Далее</a>')
        self.assertTrue(partial)
        self.assertEqual(len(rows), 1)
        self.assertEqual(self.requests, [("GET", hh.LIST)])

    def test_unknown_message_ui_does_not_submit_or_leave_the_site(self):
        items, partial = self.read(
            card("12", button='<form action="/send"><button type="submit">Чат</button></form>') +
            card("15", button='<form id="f" method="post" action="/send"></form>'
                              '<button form="f"><span>Чат</span></button>') +
            card("17", button='<a href="https://example.com/">Чат</a>'), chats=True)
        self.assertTrue(partial)
        self.assertEqual([i["messages"] for i in items], [[], [], []])
        self.assertEqual(set(self.requests), {("GET", hh.LIST)})

    def test_identical_messages_without_native_ids_survive_repeat_scan(self):
        page = self.context.new_page()
        def ids(*times):
            page.set_content("".join(
                f'<div data-qa="chatik-message"><span data-qa="chatik-message-text">Да</span>{t}</div>'
                for t in times))
            messages, partial = hh.read_messages(page)
            self.assertFalse(partial)
            return [m["id"] for m in messages]

        minute = "<time>сегодня, 09:20</time>"
        for t in ("", minute):
            pair = ids(t, t)
            self.assertEqual(len(set(pair)), 2)
            self.assertEqual(ids(t, t), pair)
        first = '<time datetime="2026-12-14T09:20:04Z">09:20</time>'
        last = '<time datetime="2026-12-14T09:20:56Z">09:20</time>'
        self.assertNotEqual(ids(first), ids(last))
        self.assertEqual(ids(first, last), ids(first) + ids(last))

    def test_expired_login_challenge_and_empty_list(self):
        for status, html, expected in [
                (200, '<input type="password">', "login"),
                (200, '<input data-qa="captcha">', "challenge"),
                (403, "Forbidden", "challenge"), (429, "Too many", "challenge"),
                (500, "Offline", "network")]:
            with self.assertRaises(hh.Stop) as err:
                self.read(html, status=status)
            self.assertEqual(err.exception.result, expected)
        self.assertEqual(self.read('<p data-qa="negotiations-empty">Пока нет</p>'), ([], False))

    def test_sign_in_waits_for_delayed_verification_on_list_page(self):
        self.routes[hh.SIGN_IN] = 200, '''<script>
            history.replaceState(null, "", "/applicant/negotiations");
            setTimeout(() => document.body.innerHTML = '<input data-qa="captcha">', 100);
            setTimeout(() => document.body.innerHTML = '<div data-qa="negotiations-empty">Empty</div>', 900);
        </script>'''
        self.assertEqual(hh.read(self.context, True, False), ([], False))
        self.assertEqual(self.requests, [("GET", hh.SIGN_IN)])

    def test_sign_in_waits_for_manual_verification_without_retrying(self):
        for status in (200, 403, 429):
            with self.subTest(status=status):
                self.requests.clear()
                self.routes[hh.SIGN_IN] = status, '''
                    <input data-qa="captcha">
                    <script>setTimeout(() => location.href="/applicant/negotiations", 650)</script>'''
                self.routes[hh.LIST] = 200, card()
                items, partial = hh.read(self.context, True, False)
                self.assertEqual(items[0]["vacancyId"], "47")
                self.assertFalse(partial)
                self.assertEqual(self.requests, [("GET", hh.SIGN_IN), ("GET", hh.LIST)])

    def test_chat_reading_is_opt_in_and_one_thread_per_page(self):
        html = chat_card("47", "Готовы к знакомству?") + chat_card("48", "Встреча в 11")
        rows, partial = self.read(html, chats=False)
        self.assertFalse(partial)
        self.assertEqual(self.requests, [("GET", hh.LIST)])
        self.assertEqual([r["messages"] for r in rows], [[], []])
        rows, partial = self.read(html, chats=True)
        self.assertFalse(partial)
        self.assertEqual([r["messages"] for r in rows], [
            [dict(id="888", author="Компания", text=text, time="13:12")]
            for text in ["Готовы к знакомству?", "Встреча в 11"]])
        self.assertFalse(any(r["isApplication"] for r in rows))
        self.assertEqual(set(self.requests), {("GET", hh.LIST)})

    def test_chat_iframe_uses_only_visible_text(self):
        self.routes["https://chatik.hh.ru/chat"] = (
            200, '<p data-qa="chatik-message-text">Ваша заявка получена</p>')
        html = card(button="""<button data-qa="negotiations-item-open-chat" onclick="
            document.querySelector('iframe').src='https://chatik.hh.ru/chat'">Чат</button><iframe></iframe>""")
        rows, partial = self.read(html, chats=True)
        self.assertFalse(partial)
        first = rows[0]["messages"][0]
        self.assertEqual(first["text"], "Ваша заявка получена")
        rows, _ = self.read(html, chats=True)
        self.assertEqual(first, rows[0]["messages"][0])

    def test_stale_conversation_is_not_associated_with_new_row(self):
        html = chat_card("47", "Сообщение") + '<p data-qa="chatik-message-text">Чужой чат</p>'
        rows, partial = self.read(html, chats=True)
        self.assertTrue(partial)
        self.assertEqual(rows[0]["messages"], [])


if __name__ == "__main__":
    unittest.main()
