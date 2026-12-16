"""A visible LinkedIn window. The user alone handles sign-in and reads jobs."""
import re
from time import monotonic
from urllib.parse import urlsplit

SIGN_IN = "https://www.linkedin.com/login"
SIGN_IN_SECONDS = 300
LANDING = re.compile(r"/(?:feed|jobs(?:/search(?:-results)?|/view/(?:[^/]+-)?[0-9]{1,20})?)/?")
# Only a navigation landmark is needed. Never inspect account details or form values.
NAV = ('#global-nav:visible, nav.global-nav__nav:visible, '
       'nav a[href^="/mynetwork/"]:visible, '
       'nav a[href^="https://www.linkedin.com/mynetwork/"]:visible')
GUEST = ('.guest-nav:visible, .authwall:visible, .contextual-sign-in-modal:visible, '
         ':is(header, nav) a:is([href^="/login"], [href^="https://www.linkedin.com/login"], '
         '[href^="/uas/login"], [href^="https://www.linkedin.com/uas/login"]):visible')


class Stop(Exception):
    def __init__(self, result):
        self.result = result


def jobs_url(url):
    # Rust builds a canonical target. Check it again before opening any window.
    return isinstance(url, str) and bool(re.fullmatch(
        r"https://www\.linkedin\.com/jobs/(?:view/[0-9]{1,20}/|search/\?[^#\s\\\x00-\x1f\x7f]+)?", url))


def trusted_path(url):
    parsed = urlsplit(url)
    if parsed.scheme == "https" and parsed.netloc == "www.linkedin.com":
        return parsed.path
    return ""


def access_error(path, status):
    if status in (403, 429, 999) or path.startswith(("/checkpoint/challenge", "/challenge", "/captcha")):
        return "challenge"
    if status == 401 or path.startswith(("/login", "/uas/login", "/authwall", "/signup", "/checkpoint/lg/")):
        return "login"
    if path.startswith("/checkpoint/"):
        return "challenge"
    if status >= 400:
        return "network"
    return None


def navigating(error):
    return bool(re.search(r"execution context (?:was )?destroyed", str(error), re.I))


def job_page(path):
    return path == "/jobs" or path.startswith("/jobs/")


def connect(context):
    from playwright.sync_api import Error

    page = context.pages[0] if context.pages else context.new_page()
    status = 0

    def document(response):
        nonlocal status
        if response.request.is_navigation_request() and response.frame == page.main_frame:
            status = response.status

    page.on("response", document)
    try:
        page.goto(SIGN_IN, wait_until="commit", timeout=30000)
        deadline = monotonic() + SIGN_IN_SECONDS
        while monotonic() < deadline:
            if page.is_closed():
                raise Stop("cancelled")
            # Leave sign-in, SSO and verification entirely to the user.
            current = page.url
            if status < 400 and LANDING.fullmatch(trusted_path(current)):
                try:
                    if (page.locator(NAV).count() and not page.locator(GUEST).count()
                            and current == page.url and status < 400):
                        return
                except Error as error:
                    # A redirect may replace the document between checking its
                    # URL and checking the nav. Wait for the new page, never reload.
                    if not navigating(error):
                        raise
            page.wait_for_timeout(350)
        raise Stop(access_error(trusted_path(page.url), status) or "cancelled")
    finally:
        page.remove_listener("response", document)


def browse(context, url):
    if not jobs_url(url):
        raise Stop("layout")
    page = context.pages[0] if context.pages else context.new_page()
    response = page.goto(url, wait_until="commit", timeout=30000)
    path = trusted_path(page.url)
    issue = access_error(path, response.status if response else 0)
    if issue:
        raise Stop(issue)
    if not job_page(path):
        raise Stop("layout")

    # Do not fetch or parse the listings. Keep the profile in use until the
    # user closes the last tab, including tabs opened manually from Jobs.
    from playwright.sync_api import Error
    previous_guests = set()
    while context.pages:
        page = context.pages[0]
        guests = set()
        for tab in context.pages:
            current = tab.url
            path = trusted_path(current)
            issue = access_error(path, 0)
            if issue:
                raise Stop(issue)
            if not job_page(path):
                continue
            # A public listing can return HTTP 200 after the session expires.
            # Confirm a visible sign-in prompt on the same rendered page twice,
            # since an intermediate document can briefly show guest navigation.
            try:
                if tab.locator(GUEST).count() and current == tab.url:
                    if (tab, current) in previous_guests:
                        raise Stop("login")
                    guests.add((tab, current))
            except Error as error:
                if not tab.is_closed() and not navigating(error):
                    raise
        previous_guests = guests
        try:
            page.wait_for_timeout(500)
        except Error:
            if not page.is_closed():
                raise
