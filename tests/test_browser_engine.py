"""Offline tests. Run with the optional Playwright environment and Chromium installed."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, Mock, call, patch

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
SEARCH = JOBS + "search/?keywords=Rust&f_WT=2"
RESULT = """<li data-occludable-job-id="123"><div class="job-card-container" data-job-id="123">
    <a href="/jobs/view/rust-123/?trackingId=secret" class="job-card-list__title--link">
       <strong>Rust developer</strong><span>Verified</span></a>
    <span class="artdeco-entity-lockup__subtitle">Test company</span>
    <span class="artdeco-entity-lockup__caption">Test city</span></div></li>"""
SECOND = """<li data-entity-urn="urn:li:jobPosting:456"><span class="artdeco-entity-lockup__title">
    Data engineer</span><div class="show-more-less-html__markup">Inspect data</div></li>"""
NEXT_PAGE = '<button class="jobs-search-pagination__button--next">Next</button>'
MEMBER_NAV = '<nav id="global-nav"><a href="/jobs/">Jobs</a></nav>'


class EngineTests(unittest.TestCase):
    def test_launch_diagnostics_only_return_codes_and_loader_names(self):
        for message, code in (
                ("BrowserType.launch: Chromium sandboxing failed!", "sandbox"),
                ("No usable sandbox! Ubuntu AppArmor", "sandbox"),
                ("Failed to move to new namespace: Operation not permitted", "sandbox"),
                ("Executable doesn't exist at /home/example", "missing_executable"),
                ("Chromium distribution 'chrome' is not found at /opt", "missing_executable"),
                ("Timeout 15000ms exceeded.", "timeout"),
                ("setsockopt: Operation not permitted (1) signal=SIGTRAP", "permission"),
                ("process did exit: signal=SIGTRAP", "crash"),
                ("error while loading shared libraries: /home/example/libbad.so: secret", "missing_library"),
                ("error while loading shared libraries: lib" + "x" * 200 + ".so: secret", "missing_library"),
                ("--user-data-dir=/tmp/sandbox", "unknown")):
            with self.subTest(message=message):
                error = RuntimeError(message + " https://user:token@example.org/?secret=1")
                self.assertEqual(engine.launch_diagnostic(error), {"code": code})
        error = RuntimeError("chrome: error while loading shared libraries: libX11.so.6: cannot open file")
        self.assertEqual(engine.launch_diagnostic(error), {"code": "missing_library", "library": "libX11.so.6"})

    def test_probe_errors_never_expose_private_data_or_change_normal_replies(self):
        for error, code, result in ((ImportError("secret"), "dependency", "dependency"),
                                    (PermissionError("secret"), "permission", "dependency"),
                                    (ValueError("secret"), "unknown", "layout")):
            with patch.object(engine, "run", side_effect=error):
                self.assertEqual(engine.handle_request(b'{"action":"probe","provider":"hh"}'),
                                 dict(engine.reply(result), diagnostic={"code": code}))
                self.assertEqual(engine.handle_request(b'{"action":"sync","provider":"hh"}'), engine.reply(result))
        self.assertEqual(engine.handle_request(b'{'), engine.reply("layout"))

    def test_only_explicit_linux_chrome_may_skip_managed_executable(self):
        api = MagicMock(Error=RuntimeError)
        chromium = api.sync_playwright.return_value.__enter__.return_value.chromium
        probe = dict(action="probe", provider="hh")
        with (patch.dict(sys.modules, {"playwright.sync_api": api}),
              tempfile.TemporaryDirectory() as temp):
            chromium.executable_path = str(Path(temp) / "missing")
            for platform, channel in (("linux", "chrome-beta"), ("linux", "/tmp/chrome"), ("darwin", "chrome")):
                with (patch.object(sys, "platform", platform),
                      patch.dict(os.environ, CAREERASSIST_BROWSER_CHANNEL=channel)):
                    self.assertEqual(engine.run(probe),
                                     dict(engine.reply("dependency"), diagnostic={"code": "missing_executable"}))
            chromium.launch.assert_not_called()
            with (patch.object(sys, "platform", "linux"),
                  patch.dict(os.environ, CAREERASSIST_BROWSER_CHANNEL="chrome")):
                self.assertEqual(engine.run(probe), engine.reply("ok"))
                chromium.launch.assert_called_once_with(
                    channel="chrome", headless=True, chromium_sandbox=True, timeout=15000)
                launch = chromium.launch_persistent_context
                launch.side_effect = RuntimeError("Chromium sandboxing failed! /home/secret")
                connect = dict(action="connect", provider="hh", profile=temp)
                self.assertEqual(engine.run(connect), dict(engine.reply("dependency"), diagnostic={"code": "sandbox"}))
                self.assertEqual(launch.call_args.kwargs["channel"], "chrome")
                self.assertIs(launch.call_args.kwargs["chromium_sandbox"], True)
                self.assertEqual(launch.call_args.args, (Path(temp),))
                launch.side_effect = RuntimeError("SingletonLock /home/secret")
                self.assertEqual(engine.run(connect), engine.reply("busy"))
            with patch.dict(os.environ, CAREERASSIST_BROWSER_CHANNEL=""):
                chromium.executable_path = str(ENGINE)
                chromium.launch.side_effect = RuntimeError("Chromium sandboxing failed! /home/secret")
                self.assertEqual(json.loads(engine.encode(engine.run(probe))),
                                 dict(engine.reply("dependency"), diagnostic={"code": "sandbox"}))
                self.assertEqual(chromium.launch.call_args.kwargs["channel"], "chromium")

    def test_action_pause_respects_deadline_and_rechecks_page(self):
        page = Mock(url=hh.LIST)
        with (patch.object(hh, "monotonic", return_value=100),
              patch.object(hh, "randint", side_effect=[3000, 1000, 2345, 3000]) as sample,
              patch.object(hh, "check_page") as check):
            self.assertFalse(hh.allow_next_action(page, 103))
            page.wait_for_timeout.assert_not_called()
            check.assert_not_called()
            for _ in range(3):
                self.assertTrue(hh.allow_next_action(page, 104))
            self.assertEqual(sample.call_args_list, [call(1000, 3000)] * 4)
            self.assertEqual(page.wait_for_timeout.call_args_list, [call(1000), call(2345), call(3000)])
            self.assertEqual(check.call_args_list, [call(page)] * 3)

    def test_hh_initial_sync_waits_before_opening_the_list(self):
        page = Mock()
        with (patch.object(hh, "randint", return_value=2100) as sample,
              patch.object(hh, "goto") as navigate, patch.object(hh, "wait_list", return_value=False)):
            page.attach_mock(navigate, "navigate")
            hh.read(Mock(pages=[page]), False, False)
            sample.assert_called_once_with(1000, 3000)
            self.assertEqual(page.method_calls, [call.wait_for_timeout(2100), call.navigate(page, hh.LIST)])

    def test_linkedin_job_navigation_is_paced_before_request(self):
        page = Mock(url=JOBS)
        page.goto.return_value.status = 429
        page.locator.return_value.count.return_value = 0
        with (patch.object(linkedin, "randint", return_value=2765) as sample,
              self.assertRaises(linkedin.Stop) as stopped):
            linkedin.browse(Mock(pages=[page]), JOBS)
        sample.assert_called_once_with(1000, 3000)
        self.assertEqual(stopped.exception.result, "challenge")
        self.assertEqual(page.method_calls[0][0:2], ("wait_for_timeout", (2765,)))
        self.assertEqual(page.method_calls[1][0], "goto")

    def test_linkedin_accepts_only_canonical_job_destinations(self):
        for target in (JOBS, linkedin.RECOMMENDED, JOBS + "view/426/", JOBS + "search/?keywords=Rust+developer&f_WT=2"):
            self.assertTrue(linkedin.jobs_url(target), target)
        for target in (None, "", "http://www.linkedin.com/jobs/", "https://www.linkedin.com:443/jobs/",
                       "https://www.linkedin.com.evil.example/jobs/", "https://www.linkedin.com@evil.example/jobs/",
                       "https://evil.example@www.linkedin.com/jobs/", "https://www.linkedin.com/feed/",
                       JOBS + "view/1/?next=x", JOBS + "view/1/../", JOBS + "view/abc/",
                       JOBS + "search/", JOBS + "search/?keywords=Rust#frag",
                       JOBS + "search/?keywords=Rust\n", JOBS + "%2e%2e/", "file:///jobs/"):
            self.assertFalse(linkedin.jobs_url(target), target)

    def test_linkedin_import_requires_an_explicit_destination_and_bounded_limit(self):
        for action in ("import", "scheduled"):
            for url, limit in ((JOBS, 1), (JOBS + "collections/other/", 2), (JOBS + "search/?location=Paris", 1),
                               (SEARCH, True), (SEARCH, 0), (SEARCH, 101), (SEARCH, None), ("https://example.com/", 1)):
                self.assertEqual(engine.run(dict(provider="linkedin", action=action, url=url, limit=limit)),
                                 engine.reply("layout"))
            self.assertEqual(engine.run(dict(provider="hh", action=action, url=SEARCH, limit=1)),
                             engine.reply("layout"))
        item = dict(id="1", title="Rust", company="", location="", description="")
        with patch.object(engine, "MAX_RESPONSE", 245):
            self.assertEqual(json.loads(engine.encode(engine.reply("ok", [item, dict(item, id="2")]))),
                             engine.reply("ok", [item], True))

    def test_linkedin_rejects_message_sync_and_arbitrary_navigation(self):
        for request in (dict(provider="linkedin", action="sync"),
                        dict(provider="linkedin", action="connect", readMessages=True),
                        dict(provider="linkedin", action="connect", url=JOBS),
                        dict(provider="linkedin", action="browse", url="https://example.org/jobs/"),
                        dict(provider="hh", action="browse", url=JOBS)):
            self.assertEqual(invoke(**request), engine.reply("layout"))

    @unittest.skipUnless(importlib.util.find_spec("playwright") and os.environ.get("DISPLAY"),
                         "requires Playwright and Xvfb")
    def test_linkedin_scheduled_jobs_use_the_same_profile_only_in_headless_mode(self):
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
                    html = MEMBER_NAV + """<input name="captchaText"><script>
                        localStorage.setItem("synthetic","ok");
                        history.replaceState(null, "", "/feed/");
                        setTimeout(() => document.querySelector("input").remove(), 650);
                    </script>"""
                elif route.request.url in (linkedin.RECOMMENDED, SEARCH, JOBS + "view/123/"):
                    body = '<h1>Rust developer</h1><div id="job-details">Build tools</div>' if (
                        "/view/" in route.request.url) else RESULT
                    html = MEMBER_NAV + body + """<script>
                        if (localStorage.getItem("synthetic") !== "ok")
                            history.replaceState(null, "", "/authwall");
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
            self.assertEqual(engine.run(dict(options, action="scheduled", url=SEARCH, limit=1)), engine.reply("login"))
            self.assertEqual(engine.run(dict(options, action="browse", url=JOBS)), engine.reply("login"))
            self.assertFalse(profile.exists())
            notify = Mock()
            self.assertEqual(engine.run(dict(options, action="connect"), on_captcha=notify), engine.reply("ok"))
            notify.assert_called_once_with()
            self.assertEqual(engine.run(dict(options, action="browse", url=JOBS)), engine.reply("ok"))
            imported = engine.run(dict(options, action="import", url=linkedin.RECOMMENDED, limit=1))
            self.assertEqual(imported, engine.reply("ok", [
                dict(id="123", title="Rust developer", company="Test company", location="Test city", description="")]))
            self.assertEqual(modes, [(False, True)] * 3)
            self.assertEqual(requests, [linkedin.SIGN_IN, JOBS, linkedin.RECOMMENDED])
            for target in (SEARCH, linkedin.RECOMMENDED, JOBS + "view/123/"):
                scheduled = engine.run(dict(options, action="scheduled", url=target, limit=1))
                self.assertEqual(scheduled, imported if target != JOBS + "view/123/" else engine.reply("ok", [
                    dict(id="123", title="Rust developer", company="", location="", description="Build tools")]))
            self.assertEqual(modes[3:], [(True, True)] * 3)
            self.assertEqual(requests[3:], [SEARCH, linkedin.RECOMMENDED, JOBS + "view/123/"])
            self.assertFalse((profile / "careerassist-progress.json").exists())

    @unittest.skipUnless(importlib.util.find_spec("playwright"), "requires Playwright")
    def test_linkedin_scheduled_failure_never_retries_visibly(self):
        from playwright.sync_api import BrowserType, Error

        with tempfile.TemporaryDirectory() as profile, patch.object(
                BrowserType, "launch_persistent_context", side_effect=Error("Unavailable")) as launch:
            result = engine.run(dict(provider="linkedin", action="scheduled", profile=profile, url=SEARCH, limit=1))
            self.assertEqual(result, dict(engine.reply("dependency"), diagnostic={"code": "unknown"}))
            launch.assert_called_once()
            self.assertIs(launch.call_args.kwargs["headless"], True)

    @unittest.skipUnless(importlib.util.find_spec("playwright"), "requires Playwright")
    def test_linkedin_scheduled_rate_limit_with_captcha_preserves_cards_and_retry_after(self):
        from playwright.sync_api import BrowserType

        launch = BrowserType.launch_persistent_context
        requests = []

        def offline_launch(browser, path, **kwargs):
            self.assertIs(kwargs["headless"], True)
            context = launch(browser, path, **kwargs)

            def respond(route):
                requests.append(route.request.url)
                if route.request.url == SEARCH:
                    return route.fulfill(body=MEMBER_NAV + RESULT + NEXT_PAGE, content_type="text/html")
                if route.request.url == SEARCH + "&start=25":
                    return route.fulfill(status=429, headers={"Retry-After": "180"},
                                         body='<input name="captchaText">', content_type="text/html")
                return route.abort()

            context.route("**/*", respond)
            return context

        with (tempfile.TemporaryDirectory() as profile,
              patch.object(BrowserType, "launch_persistent_context", offline_launch),
              patch.object(linkedin, "randint", return_value=0)):
            result = engine.run(dict(provider="linkedin", action="scheduled", profile=profile, url=SEARCH, limit=2))
        self.assertEqual(requests, [SEARCH, SEARCH + "&start=25"])
        self.assertEqual(json.loads(engine.encode(result)), dict(
            result="captcha", partial=True, rateLimited=True, retryAfter="180",
            items=[dict(id="123", title="Rust developer", company="Test company", location="Test city", description="")]))

    @unittest.skipUnless(importlib.util.find_spec("playwright"), "requires Playwright")
    def test_linkedin_rate_limit_metadata_is_bounded_and_only_for_scheduled_429(self):
        from playwright.sync_api import BrowserType

        # No real window is needed to exercise the manual error envelope.
        with (tempfile.TemporaryDirectory() as profile,
              patch.object(BrowserType, "launch_persistent_context", return_value=Mock()),
              patch.object(linkedin, "import_jobs") as read):
            request = dict(provider="linkedin", action="scheduled", profile=profile, url=SEARCH, limit=2)
            read.side_effect = linkedin.Stop("captcha")
            self.assertEqual(engine.run(request), engine.reply("captcha"))
            read.side_effect = linkedin.Stop("rate_limit", rate_limited=True)
            self.assertEqual(engine.run(request), dict(engine.reply("rate_limit"), rateLimited=True))
            read.side_effect = linkedin.Stop("rate_limit", rate_limited=True, retry_after="a" * 200)
            self.assertEqual(engine.run(request), dict(engine.reply("rate_limit"), rateLimited=True,
                                                       retryAfter="a" * 128))
            self.assertEqual(engine.run(dict(request, action="import")), engine.reply("rate_limit"))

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
            first = """<input type="tel"><input name="captchaText"><script>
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
            notify = Mock()
            connected = engine.run(dict(options, action="connect"), on_captcha=notify)
            notify.assert_called_once_with()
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
        for provider in (hh, linkedin):
            interval = patch.object(provider, "randint", return_value=0)
            interval.start()
            self.addCleanup(interval.stop)

    def handle(self, route):
        req = route.request
        self.requests.append((req.method, req.url))
        status, body = self.routes.get(req.url, (404, "Missing fixture"))
        route.fulfill(status=status, body=body, content_type="text/html; charset=utf-8")

    def read(self, html, chats=False, status=200):
        self.routes[hh.LIST] = status, html
        return hh.read(self.context, False, chats)

    def test_linkedin_member_search_reads_only_the_matching_panel_and_results(self):
        self.routes[SEARCH] = 200, MEMBER_NAV + """
            <script>history.replaceState(null, "", "/jobs/search-results/?keywords=Rust")</script>
            <ul class="jobs-search__results-list">""" + RESULT * 2 + SECOND + """</ul>
            <aside><div data-job-id="987"><h3>Wrong job</h3></div></aside>
            <div class="jobs-details"><h1><a href="/jobs/view/123">Rust developer</a></h1>
              <div id="job-details">Build tools</div></div>"""
        expected = [dict(id="123", title="Rust developer", company="Test company", location="Test city",
                         description="Build tools"),
                    dict(id="456", title="Data engineer", company="", location="", description="Inspect data")]
        self.assertEqual(linkedin.import_jobs(self.context, SEARCH, 5), (expected, False))
        self.assertEqual(self.requests, [("GET", SEARCH)])
        self.routes[SEARCH] = 200, self.routes[SEARCH][1].replace('view/123"', 'view/444"')
        self.assertEqual(linkedin.import_jobs(self.context, SEARCH, 1), ([dict(expected[0], description="")], False))

    def test_linkedin_component_search_preserves_id_location_and_matching_description(self):
        self.routes[SEARCH] = 200, MEMBER_NAV + """
          <main><div componentkey="SearchResultsMainContent">
            <div role="button" componentkey="job-card-component-ref-123">
              <div componentkey="job-card-component-ref-123">
                <div><p><span>Rust Developer verified</span><span aria-hidden="true">Rust Developer</span></p></div>
                <div><p>Example</p></div><p>Berlin</p>
              </div>
            </div>
          </div>
          <div data-sdui-screen="com.linkedin.sdui.flagshipnav.jobs.SemanticJobDetails">
            <p><a href="/jobs/view/123/?trk=test">Rust Developer</a></p>
            <div><div><h2>Об этой вакансии</h2></div><div><span data-testid="expandable-text-box">Build tools</span></div></div>
            <div><h2>Company</h2><span data-testid="expandable-text-box">Unrelated</span></div>
          </div></main>"""
        self.assertEqual(linkedin.import_jobs(self.context, SEARCH, 1), ([
            dict(id="123", title="Rust Developer", company="Example", location="Berlin", description="Build tools")
        ], False))

    def test_linkedin_delayed_second_panel_does_not_mix_or_exceed_the_limit(self):
        self.routes[SEARCH] = 200, MEMBER_NAV + """
        <main>
          <div componentkey="SearchResultsMainContent">
            <div role="button" componentkey="job-card-component-ref-123"><p>First</p></div>
            <div role="button" componentkey="job-card-component-ref-456"><p>Second</p></div>
          </div>
          <script>setTimeout(() => {
            document.querySelector('main').insertAdjacentHTML("beforeend",
              '<div data-sdui-screen="x.SemanticJobDetails"><a href="/jobs/view/456/">Second</a>' +
              '<div><h2>Company</h2><span data-testid="expandable-text-box">Wrong</span></div>' +
              '<div><h2>About the job</h2><span data-testid="expandable-text-box">Correct</span></div></div>');
          }, 400)</script>
        </main>"""
        rows, partial = linkedin.import_jobs(self.context, SEARCH, 2)
        self.assertFalse(partial)
        self.assertEqual([(r["id"], r["company"], r["description"]) for r in rows],
                         [("123", "", ""), ("456", "", "Correct")])

    def test_linkedin_component_posting_reads_only_the_job_body(self):
        url = JOBS + "view/123/"
        self.routes[url] = 200, MEMBER_NAV + """
          <main><div><div><div><a href="/company/test/">Example</a></div>
          <div><p>Rust Developer</p></div><p>Berlin · Today</p></div>
          <div><a href="/jobs/view/123/">Share</a></div></div>
          <div><div><h2>About the job</h2></div><div><span data-testid="expandable-text-box">Build tools</span></div></div>
          <div><h2>Company</h2><span data-testid="expandable-text-box">Other text</span></div></main>"""
        self.assertEqual(linkedin.import_jobs(self.context, url, 1), ([
            dict(id="123", title="Rust Developer", company="Example", location="Berlin", description="Build tools")
        ], False))

    def test_linkedin_empty_collection_uses_only_personal_picks_on_jobs_home(self):
        self.routes[linkedin.RECOMMENDED] = 200, MEMBER_NAV + '<div class="jobs-search-no-results-banner">Empty</div>'
        self.routes[JOBS] = 200, MEMBER_NAV + """
          <div componentkey="JobsHomeFeedModuleListLazyColumnContainer">
            <div><h2>Recent searches</h2><a href="/jobs/search-results/?currentJobId=45"><p>Unrelated</p></a></div>
            <div><h2>Рекомендуемые вакансии для вас</h2>
              <a href="https://example.org/jobs/search-results/?currentJobId=8"><p>Untrusted</p></a>
              <a href="/jobs/search-results/?keywords=QA&amp;currentJobId=101&amp;trk=example">
                <div><div><p><span>QA</span><span aria-hidden="true">QA</span></p></div>
                <div><p>Company</p><p> · </p><p>London</p></div></div>
              </a>
            </div>
          </div>"""
        self.assertEqual(linkedin.import_jobs(self.context, linkedin.RECOMMENDED, 1), ([
            dict(id="101", title="QA", company="Company", location="London", description="")
        ], False))
        self.assertEqual(self.requests, [("GET", linkedin.RECOMMENDED), ("GET", JOBS)])
        self.routes[linkedin.RECOMMENDED] = 429, "Wait"
        self.requests.clear()
        with self.assertRaises(linkedin.Stop) as error:
            linkedin.import_jobs(self.context, linkedin.RECOMMENDED, 1)
        self.assertEqual(error.exception.result, "rate_limit")
        self.assertEqual(self.requests, [("GET", linkedin.RECOMMENDED)])

    def test_linkedin_import_rechecks_keywords_after_navigation(self):
        for keywords in ("++rUsT++", "QA", "Rust&keywords=QA", ""):
            self.routes[SEARCH] = 200, MEMBER_NAV + RESULT + (
                '<script>history.replaceState(null,"","/jobs/search-results/?keywords=%s")</script>' % keywords)
            if keywords == "++rUsT++":
                self.assertEqual(linkedin.import_jobs(self.context, SEARCH, 1)[0][0]["id"], "123")
            else:
                with self.subTest(keywords=keywords), self.assertRaises(linkedin.Stop) as error:
                    linkedin.import_jobs(self.context, SEARCH, 1)
                self.assertEqual(error.exception.result, "layout")
                self.assertFalse(error.exception.items)

    def test_linkedin_import_rejects_contradictory_links_and_panel_identifiers(self):
        conflict = RESULT.replace("</li>", '<a href="/jobs/view/777">Other</a></li>')
        self.routes[SEARCH] = 200, MEMBER_NAV + conflict + SECOND
        rows, _ = linkedin.import_jobs(self.context, SEARCH, 1)
        self.assertEqual([row["id"] for row in rows], ["456"])
        url = JOBS + "view/123/"
        for header, wrapper, query in (
                ('data-job-id="991"', '', ''),
                ('', 'data-entity-urn="urn:li:jobPosting:999"', ''),
                ('', '', '?currentJobId=456')):
            panel = f"""<div class="jobs-details"><h1 {header}><a href="/jobs/view/123">Rust</a></h1>
                        <div {wrapper}><p id="job-details">Different job</p></div></div>
                        <script>history.replaceState(null, "", location.pathname + "{query}");</script>"""
            self.routes[SEARCH] = 200, MEMBER_NAV + RESULT + panel
            rows, _ = linkedin.import_jobs(self.context, SEARCH, 1)
            self.assertEqual(rows[0]["description"], "")
            self.routes[url] = 200, MEMBER_NAV + panel
            with patch.object(linkedin, "RENDER_SECONDS", .4), self.assertRaises(linkedin.Stop) as error:
                linkedin.import_jobs(self.context, url, 1)
            self.assertEqual(error.exception.result, "layout")

    def test_linkedin_member_navigation_accepts_only_member_links_inside_navigation(self):
        page = self.context.new_page()
        for href in ("/mynetwork", "/messaging/?x", "https://www.linkedin.com/notifications?x"):
            page.set_content(f'<div role="navigation"><a href="{href}">Member</a></div>')
            self.assertEqual(page.locator(linkedin.NAV).count(), 1)
        page.set_content('<a href="/mynetwork">Not a nav</a><nav><a href="/messaging-fake">Bad</a></nav>')
        self.assertFalse(page.locator(linkedin.NAV).count())

    def test_linkedin_member_import_waits_for_late_cards_and_loading_placeholders(self):
        for delay in (1500, 2600):
            loading = '<div class="skeleton">Loading</div>' if delay > 2000 else ""
            self.routes[SEARCH] = 200, MEMBER_NAV + RESULT + loading + """
                <script>setTimeout(() => {
                    document.querySelector(".skeleton")?.remove();
                    document.body.insertAdjacentHTML("beforeend", %s);
                }, %s);</script>""" % (json.dumps(SECOND), delay)
            rows, _ = linkedin.import_jobs(self.context, SEARCH, 2)
            self.assertEqual([row["id"] for row in rows], ["123", "456"])

    def test_linkedin_recommendations_scroll_and_skip_duplicate_and_untrusted_cards(self):
        html = MEMBER_NAV + '<ul class="jobs-search__results-list" style="height:32px;overflow:auto">' + (
            RESULT.replace('data-job-id="123"', 'data-job-id="456"') +
            RESULT.replace('href="/jobs/', 'href="https://example.org/jobs/') +
            RESULT.replace('data-occludable-job-id="123"', 'hidden') + RESULT + '</ul>')
        self.routes[linkedin.RECOMMENDED] = 200, html + """
            <script>
                const list = document.querySelector("ul");
                list.onscroll = () => { list.onscroll = null; list.insertAdjacentHTML("beforeend", %s); };
            </script>""" % json.dumps(SECOND)
        rows, partial = linkedin.import_jobs(self.context, linkedin.RECOMMENDED, 2)
        self.assertFalse(partial)
        self.assertEqual([row["id"] for row in rows], ["123", "456"])
        self.assertEqual(self.requests, [("GET", linkedin.RECOMMENDED)])

    def test_linkedin_import_keeps_previous_pages_on_captcha_and_stops(self):
        self.routes[SEARCH] = 200, MEMBER_NAV + RESULT + NEXT_PAGE
        self.routes[SEARCH + "&start=25"] = 403, '<input name="captchaText">'
        with self.assertRaises(linkedin.Stop) as error:
            linkedin.import_jobs(self.context, SEARCH, 10)
        self.assertEqual(error.exception.result, "captcha")
        self.assertEqual([row["id"] for row in error.exception.items], ["123"])
        self.assertEqual(self.requests, [("GET", SEARCH), ("GET", SEARCH + "&start=25")])

    def test_linkedin_captcha_during_page_pause_blocks_the_next_request(self):
        from playwright.sync_api import Page

        self.routes[SEARCH] = 200, MEMBER_NAV + RESULT + NEXT_PAGE
        wait = Page.wait_for_timeout

        def interrupt(page, delay):
            if delay == 2468:
                page.evaluate("""document.body.insertAdjacentHTML("afterbegin", '<input name="captchaText">')""")
            else:
                wait(page, delay)

        with (patch.object(Page, "wait_for_timeout", interrupt),
              patch.object(linkedin, "randint", side_effect=[0, 2468]),
              self.assertRaises(linkedin.Stop) as error):
            linkedin.import_jobs(self.context, SEARCH, 2)
        self.assertEqual(error.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", SEARCH)])
        self.routes[linkedin.RECOMMENDED] = 200, MEMBER_NAV + '<div class="no-results">Empty</div>'
        self.requests.clear()
        with (patch.object(Page, "wait_for_timeout", interrupt),
              patch.object(linkedin, "randint", side_effect=[0, 2468]),
              self.assertRaises(linkedin.Stop) as error):
            linkedin.import_jobs(self.context, linkedin.RECOMMENDED, 2)
        self.assertEqual(error.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", linkedin.RECOMMENDED)])

    def test_linkedin_pagination_preserves_filters_and_deduplicates(self):
        self.routes[SEARCH] = 200, MEMBER_NAV + RESULT + '<button aria-label="View next page">Next</button>'
        self.routes[SEARCH + "&start=25"] = 200, MEMBER_NAV + RESULT + SECOND + NEXT_PAGE
        rows, partial = linkedin.import_jobs(self.context, SEARCH, 2)
        self.assertFalse(partial)
        self.assertEqual([row["id"] for row in rows], ["123", "456"])
        self.assertEqual(self.requests, [("GET", SEARCH), ("GET", SEARCH + "&start=25")])

    def test_linkedin_member_import_handles_partial_render_and_empty_search(self):
        self.routes[SEARCH] = 200, MEMBER_NAV + """
            <script>setTimeout(() => document.body.insertAdjacentHTML("beforeend", %s), 80)</script>
            """ % json.dumps(RESULT)
        self.assertEqual(linkedin.import_jobs(self.context, SEARCH, 1)[0][0]["id"], "123")
        self.routes[SEARCH] = 200, MEMBER_NAV + '<p class="jobs-search-no-results-banner">No results</p>' + RESULT
        self.assertEqual(linkedin.import_jobs(self.context, SEARCH, 1), ([], False))

    def test_linkedin_import_rejects_guest_challenge_unknown_layout_and_different_job(self):
        with patch.object(linkedin, "RENDER_SECONDS", .45):
            for status, html, reason in (
                    (200, '<nav class="guest-nav">Sign in</nav>' + RESULT, "login"),
                    (200, RESULT, "layout"), (200, MEMBER_NAV + "<h1>Other page</h1>", "layout"),
                    (200, MEMBER_NAV + '<script>history.replaceState(null, "", "/feed/")</script>' + RESULT, "layout"),
                    (200, MEMBER_NAV + '<input name="captchaText">' + RESULT, "captcha"),
                    (429, MEMBER_NAV + RESULT, "rate_limit"), (403, RESULT, "challenge")):
                self.routes[SEARCH] = status, html
                with self.subTest(reason=reason, status=status), self.assertRaises(linkedin.Stop) as error:
                    linkedin.import_jobs(self.context, SEARCH, 1)
                self.assertEqual(error.exception.result, reason)
                self.assertFalse(error.exception.items)

            url = JOBS + "view/123/"
            self.routes[url] = 200, MEMBER_NAV + '<h1><a href="/jobs/view/12/">Other</a></h1><div id="job-details">Wrong</div>'
            with self.assertRaises(linkedin.Stop) as error:
                linkedin.import_jobs(self.context, url, 1)
            self.assertEqual(error.exception.result, "layout")
            self.routes[url] = 200, MEMBER_NAV + '<h1>QA</h1><div id="job-details">Full text</div>'
            self.assertEqual(linkedin.import_jobs(self.context, url, 1), (
                [dict(id="123", title="QA", description="Full text", company="", location="")], False))

    def test_linkedin_waits_for_user_verification_and_visible_navigation(self):
        self.routes[linkedin.SIGN_IN] = 200, """<input name="captchaText"><script>
           history.replaceState(null, "", "/checkpoint/challenge");
           setTimeout(() => history.replaceState(null, "", "/jobs/"), 450);
           setTimeout(() => document.body.innerHTML = %s, 1050);
        </script>""" % json.dumps(MEMBER_NAV)
        prompts = []
        with patch.object(linkedin, "SIGN_IN_SECONDS", 4):
            linkedin.connect(self.context, on_captcha=lambda: prompts.append(self.context.pages[0].url))
        self.assertEqual(prompts, ["https://www.linkedin.com/checkpoint/challenge"])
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

        paths = ["/feed", "/feed/foryou/", "/feed/following/", "/jobs/collections/recommended/",
                 "/jobs", "/jobs/search/?keywords=QA", "/jobs/search-results/", "/jobs/view/789/", "/jobs/view/qa-789"]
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
            if not delay:
                return
            if not polls:
                tab.set_content(MEMBER_NAV)
            else:
                tab.close()
            polls.append(delay)

        with patch.object(Page, "wait_for_timeout", finish_loading):
            linkedin.browse(self.context, JOBS)
        self.assertTrue(page.is_closed())
        self.assertEqual(len(polls), 2)

    def test_linkedin_stops_on_captcha_in_a_rendered_job(self):
        self.routes[JOBS] = 200, MEMBER_NAV + """<input hidden name="captchaText">
            <script>setTimeout(() => document.querySelector("input").hidden = false, 100);
            setTimeout(() => history.replaceState(null, "", "/login"), 2500);</script>"""
        with self.assertRaises(linkedin.Stop) as stopped:
            linkedin.browse(self.context, JOBS)
        self.assertEqual(stopped.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", JOBS)])

    def test_linkedin_captcha_on_checkpoint_has_priority_over_generic_denial(self):
        self.routes[JOBS] = 403, """<input name="captchaText">
            <script>history.replaceState(null, "", "/checkpoint/challenge");</script>"""
        with self.assertRaises(linkedin.Stop) as stopped:
            linkedin.browse(self.context, JOBS)
        self.assertEqual(stopped.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", JOBS)])

    def test_unresolved_manual_verification_is_reported_at_timeout(self):
        for provider in (hh, linkedin):
            self.routes[provider.SIGN_IN] = 200, '<input name="captchaText">'
            with (self.subTest(provider=provider), patch.object(provider, "SIGN_IN_SECONDS", .5),
                  self.assertRaises(provider.Stop) as stopped):
                if provider is hh:
                    hh.read(self.context, True, False)
                else:
                    linkedin.connect(self.context)
            self.assertEqual(stopped.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", hh.SIGN_IN), ("GET", linkedin.SIGN_IN)])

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
                (200, '<input data-qa="captcha">', "captcha"),
                (403, '<input name="captchaText">', "captcha"),
                (403, "Forbidden", "challenge"), (429, "Too many", "challenge"),
                (500, "Offline", "network")]:
            with self.assertRaises(hh.Stop) as err:
                self.read(html, status=status)
            self.assertEqual(err.exception.result, expected)
        self.assertEqual(self.read('<p data-qa="negotiations-empty">Пока нет</p>'), ([], False))

    def test_hh_captcha_during_pause_stops_before_next_page(self):
        from playwright.sync_api import Page
        html = card() + '<input name="captchaText" hidden><a href="?page=1" rel="next">Далее</a>'

        def reveal(page, delay):
            if page.url == hh.LIST:
                page.locator("input").evaluate("node => node.hidden = false")

        with patch.object(Page, "wait_for_timeout", reveal), self.assertRaises(hh.Stop) as stopped:
            self.read(html)
        self.assertEqual(stopped.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", hh.LIST)])

    def test_chat_cursor_stays_on_the_deferred_chat_if_the_pause_exceeds_the_budget(self):
        self.routes[hh.LIST] = 200, chat_card("47", "First") + chat_card("48", "Second")
        state = {"chat0": 1}
        # The list and the chat page loaded, but the next pause needs three
        # seconds and only two remain before the scan deadline.
        with (patch.object(hh, "randint", side_effect=[0, 0, 3000]),
              patch.object(hh, "monotonic", side_effect=lambda: 53 if len(self.requests) >= 2 else 0)):
            items, partial = hh.read(self.context, False, True, state)
        self.assertTrue(partial)
        self.assertFalse(any(item["messages"] for item in items))
        self.assertEqual(state["chat0"], 1)
        with patch.object(hh, "MAX_CHATS", 1):
            items, _ = hh.read(self.context, False, True, state)
        self.assertEqual(items[1]["messages"][0]["text"], "Second")
        self.assertEqual(state["chat0"], 0)

    def test_chat_captcha_stops_before_another_thread_is_requested(self):
        self.routes["https://chatik.hh.ru/chat"] = 200, '<input name="captchaText">'
        html = card(button="""<button onclick="
            document.querySelector('iframe').src='https://chatik.hh.ru/chat'">Чат</button><iframe></iframe>""")
        with self.assertRaises(hh.Stop) as stopped:
            self.read(html + chat_card("48", "Не читать"), chats=True)
        self.assertEqual(stopped.exception.result, "captcha")
        self.assertEqual(self.requests, [("GET", hh.LIST), ("GET", hh.LIST),
                                         ("GET", "https://chatik.hh.ru/chat")])

    def test_sign_in_waits_for_delayed_verification_on_list_page(self):
        self.routes[hh.SIGN_IN] = 200, '''<script>
            history.replaceState(null, "", "/applicant/negotiations");
            setTimeout(() => document.body.innerHTML = '<input data-qa="captcha">', 100);
            setTimeout(() => document.body.innerHTML = '<div data-qa="negotiations-empty">Empty</div>', 900);
        </script>'''
        notify = Mock()
        self.assertEqual(hh.read(self.context, True, False, on_captcha=notify), ([], False))
        notify.assert_called_once_with()
        self.assertEqual(self.requests, [("GET", hh.SIGN_IN)])

    def test_sign_in_waits_for_manual_verification_without_retrying(self):
        for status in (200, 403, 429):
            with self.subTest(status=status):
                self.requests.clear()
                self.routes[hh.SIGN_IN] = status, '''
                    <input data-qa="captcha">
                    <script>setTimeout(() => location.href="/applicant/negotiations", 650)</script>'''
                self.routes[hh.LIST] = 200, card()
                notify = Mock()
                items, partial = hh.read(self.context, True, False, on_captcha=notify)
                notify.assert_called_once_with()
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
