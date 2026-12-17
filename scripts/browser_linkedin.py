"""LinkedIn sign-in, manual imports and user-configured scheduled searches."""
from random import randint
import re
from time import monotonic
from unicodedata import normalize
from urllib.parse import parse_qs, urlsplit

SIGN_IN = "https://www.linkedin.com/login"
SIGN_IN_SECONDS = 300
CAPTCHA = ('iframe[src*="captcha" i]:visible, iframe[title*="captcha" i]:visible, '
           'input[name*="captcha" i]:visible, form[action*="captcha" i]:visible, '
           '#captcha-internal:visible')
LANDING = re.compile(r"/(?:feed(?:/foryou|/following)?|jobs(?:/search(?:-results)?|"
                     r"/collections/recommended|/view/(?:[^/]+-)?[0-9]{1,20})?)/?")
# Only a navigation landmark is needed. Never inspect account details or form values.
NAV_REGION = ':is(header, nav, [role="navigation"], [role="banner"])'
MEMBER_LINKS = ', '.join(
    f'[href="{base}{path}"], [href^="{base}{path}/"], [href^="{base}{path}?"]'
    for base in ("", "https://www.linkedin.com")
    for path in ("/mynetwork", "/messaging", "/notifications")
)
NAV = ('#global-nav:visible, .global-nav__nav:visible, '
       f'{NAV_REGION} a:is({MEMBER_LINKS}):visible')
GUEST = ('.guest-nav:visible, .authwall:visible, .contextual-sign-in-modal:visible, '
         f'{NAV_REGION} a:is([href^="/login"], [href^="https://www.linkedin.com/login"], '
         '[href^="/uas/login"], [href^="https://www.linkedin.com/uas/login"]):visible')


class Stop(Exception):
    def __init__(self, result, *, rate_limited=False, retry_after=None):
        self.result = result
        self.items = []
        self.rate_limited = rate_limited
        self.retry_after = retry_after


def jobs_url(url):
    # Rust builds a canonical target. Check it again before opening any window.
    return isinstance(url, str) and bool(re.fullmatch(
        r"https://www\.linkedin\.com/jobs/(?:collections/recommended/|view/[0-9]{1,20}/|search/\?[^#\s\\\x00-\x1f\x7f]+)?", url))


def trusted_path(url):
    parsed = urlsplit(url)
    if parsed.scheme == "https" and parsed.netloc == "www.linkedin.com":
        return parsed.path
    return ""


def access_error(path, status):
    if path.startswith("/captcha"):
        return "captcha"
    if status in (403, 429, 999) or path.startswith(("/checkpoint/challenge", "/challenge")):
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


def connect(context, on_captcha=None):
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
            path = trusted_path(current)
            if path:
                try:
                    if path.startswith("/captcha") or page.locator(CAPTCHA).count():
                        if on_captcha and current == page.url:
                            on_captcha()
                            on_captcha = None
                    elif (status < 400 and LANDING.fullmatch(path)
                          and page.locator(NAV).count() and not page.locator(GUEST).count()
                          and current == page.url and status < 400):
                        return
                except Error as error:
                    # A redirect may replace the document between checking its
                    # URL and checking the nav. Wait for the new page, never reload.
                    if not navigating(error):
                        raise
            page.wait_for_timeout(350)
        path = trusted_path(page.url)
        if path and page.locator(CAPTCHA).count():
            raise Stop("captcha")
        raise Stop(access_error(path, status) or "cancelled")
    finally:
        page.remove_listener("response", document)


def browse(context, url):
    if not jobs_url(url):
        raise Stop("layout")
    page = context.pages[0] if context.pages else context.new_page()
    page.wait_for_timeout(randint(1000, 3000))
    response = page.goto(url, wait_until="domcontentloaded", timeout=30000)
    path = trusted_path(page.url)
    issue = access_error(path, response.status if response else 0)
    if issue:
        if path and page.locator(CAPTCHA).count():
            raise Stop("captcha")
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
            if not issue and not job_page(path):
                continue
            # A public listing can return HTTP 200 after the session expires.
            # Confirm a visible sign-in prompt on the same rendered page twice,
            # since an intermediate document can briefly show guest navigation.
            try:
                if tab.locator(CAPTCHA).count() and current == tab.url:
                    raise Stop("captcha")
                if issue:
                    raise Stop(issue)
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


RECOMMENDED = "https://www.linkedin.com/jobs/collections/recommended/"
JOBS_HOME = "https://www.linkedin.com/jobs/"
IMPORT_SECONDS = 110
RENDER_SECONDS = 10


def valid_import(url, limit):
    if type(limit) is not int or not 1 <= limit <= 100:
        return False
    if url == RECOMMENDED:
        return True
    if not jobs_url(url):
        return False
    parsed = urlsplit(url)
    if parsed.path.startswith("/jobs/view/"):
        return True
    keywords = parse_qs(parsed.query).get("keywords", [])
    return len(keywords) == 1 and bool(keywords[0].strip())


# Take one snapshot of a potentially virtualized list. Never return the page,
# links, tracking parameters, navigation, form fields or account-specific badges.
SNAPSHOT = r"""({url, job, limit}) => {
    if (location.href !== url || location.origin !== 'https://www.linkedin.com') return null;
    const visible = el => el && el.getClientRects().length > 0 && getComputedStyle(el).visibility === 'visible';
    const first = (root, selectors) => [...root.querySelectorAll(selectors)].find(visible);
    const text = (root, ...selectors) => {
        for (const css of selectors) {
            const value = first(root, css)?.innerText?.trim();
            if (value) return value.replace(/\s+/g, ' ').slice(0, 500);
        }
        return '';
    };
    const description = root => first(root, '#job-details') || first(root,
        '.jobs-description__content, .jobs-box__html-content, .show-more-less-html__markup');
    const bodyText = node => node?.innerText.trim().slice(0, 50000) || '';
    const addIds = (ids, node) => {
        const key = node.getAttribute('componentkey')?.match(/^job-card-component-ref-([0-9]{1,20})$/);
        if (key) ids.add(key[1]);
        if (node.dataset.jobId) ids.add(node.dataset.jobId);
        if (node.dataset.occludableJobId) ids.add(node.dataset.occludableJobId);
        const urn = node.dataset.entityUrn?.match(/^urn:li:(?:fsd_)?jobPosting:(.*)$/);
        if (urn) ids.add(urn[1]);
    };
    const jobLink = 'a[href*="/jobs/view/"]';
    const idFrom = link => {
        if (!link) return '';
        try {
            const target = new URL(link.href);
            if (target.origin !== location.origin || target.username || target.password) return '';
            return target.pathname.match(/^\/jobs\/view\/(?:[^/]+-)?([0-9]{1,20})\/?$/)?.[1] || '';
        } catch { return ''; }
    };
    // The newer Jobs UI uses component keys, without the legacy CSS classes.
    const semantic = document.querySelector('[data-sdui-screen$=".SemanticJobDetails"]');
    const details = semantic || first(document, '.jobs-search__job-details--container, .jobs-details, ' +
        '.jobs-search__job-details, .job-view-layout') || first(document, 'main') || document;
    const about = (semantic || job) && [...details.querySelectorAll('h2')].find(el =>
        visible(el) && /^(?:об этой вакансии|описание вакансии|about the job|job description)$/i.test(el.innerText.trim()));
    // On the standalone page the heading is a paragraph between the company
    // and the location, above the job-specific links. Ignore unrelated panels.
    const companyLink = job && about && first(details, 'a[href*="/company/"]');
    const top = companyLink && companyLink.closest('div:has(> div > p):has(> p)');
    const standaloneTitle = top && first(top, ':scope > div > p:not(:has(a))');
    const header = semantic ? first(details, jobLink) : standaloneTitle || first(details, '.job-details-jobs-unified-top-card__job-title, ' +
        '.jobs-unified-top-card__job-title, h1');
    // The site may replace the title before the description. Require all
    // available job IDs on both paths through the panel to agree.
    let bodyNode = description(details);
    if (!bodyNode && about) {
        for (const block of [about.parentElement, about.parentElement.parentElement]) {
            if (!details.contains(block) || block.querySelectorAll('h2').length !== 1) break;
            const box = first(block, '[data-testid="expandable-text-box"]');
            if (box && (about.compareDocumentPosition(box) & Node.DOCUMENT_POSITION_FOLLOWING)) {
                bodyNode = box;
                break;
            }
        }
    }
    const panelIds = new Set();
    for (const field of [header, bodyNode]) {
        for (let node = field; node; node = node.parentElement) {
            addIds(panelIds, node);
            if (node.matches(jobLink)) panelIds.add(idFrom(node));
            if (node === details) break;
        }
    }
    for (const link of header?.querySelectorAll(jobLink) || []) panelIds.add(idFrom(link));
    const [panelId] = panelIds;
    for (const selected of new URL(url).searchParams.getAll('currentJobId')) panelIds.add(selected);
    const panelText = panelId && panelIds.size === 1 && details !== document ? bodyText(bodyNode) : '';
    if (job) {
        if (standaloneTitle) {
            for (const link of top.parentElement.querySelectorAll(jobLink)) panelIds.add(idFrom(link));
        }
        panelIds.add(job);
        if (panelIds.size !== 1) return {rows: []};
        const title = header?.innerText.trim().slice(0, 500) || '';
        const body = bodyText(bodyNode);
        const company = text(details, '.job-details-jobs-unified-top-card__company-name',
                             '.jobs-unified-top-card__company-name', 'a[href*="/company/"]');
        const place = (standaloneTitle ? text(top, ':scope > p') :
            text(details, '.job-details-jobs-unified-top-card__primary-description-container',
                 '.jobs-unified-top-card__bullet')).split('·')[0].trim();
        return {rows: title && body ? [{id: job, title, company, location: place, description: body}] : []};
    }
    const home = /^\/jobs\/?$/.test(location.pathname);
    const recommendations = home || location.pathname.startsWith('/jobs/collections/recommended');
    const feed = document.querySelector('[componentkey="JobsHomeFeedModuleListLazyColumnContainer"], ' +
        '[data-testid="JobsHomeFeedModuleListCollection"]');
    // A home feed mixes suggested searches, recent searches and personal picks.
    // Only accept the named picks module, never all links in the feed.
    const picks = home && feed && [...feed.children].find(section => {
        const heading = section.querySelector('h2')?.innerText || '';
        return /вакансии для вас|рекомендуемые вакансии|подборка вакансий для вас|top job picks for you|recommended jobs for you|jobs recommended for you/i.test(heading);
    });
    if (home && !picks) return {rows: []};
    const modern = document.querySelector('[componentkey="SearchResultsMainContent"]');
    const list = picks || modern || first(document, '.jobs-search__results-list, .jobs-search-results-list, ' +
        '.scaffold-layout__list, .jobs-search-results__list, .jobs-search-results-list__list, ' +
        '.jobs-collection__list, .jobs-collections__list') || first(document, 'main') || document;
    const empty = !home && (!!first(document, '.jobs-search__no-results, .jobs-search-no-results-banner, ' +
        '.jobs-search-results-list__empty-state, .jobs-search-no-results, .jobs-search-results__no-results, ' +
        '.jobs-collection__empty-state, .no-results') || !!first(list, '.artdeco-empty-state'));
    if (empty) return {rows: [], empty: true};
    const selector = home ? 'a[href*="currentJobId="], a[href*="/jobs/view/"]' :
        modern ? '[role="button"][componentkey^="job-card-component-ref-"]' :
        '[data-occludable-job-id], [data-job-id], [data-entity-urn^="urn:li:jobPosting:"], ' +
        '[data-entity-urn^="urn:li:fsd_jobPosting:"], .job-card-container, .job-search-card, ' +
        '.job-card-list, .jobs-search-results__list-item';
    const rows = [];
    const seen = new Set();
    let tail;
    for (const card of list.querySelectorAll(selector)) {
        if (!visible(card) || card.closest('aside, nav, .jobs-similar-jobs, .jobs-details, ' +
            '.jobs-search__job-details, .jobs-search__job-details--container') ||
            (!recommendations && card.closest('.jobs-recommended-jobs')) ||
            card.parentElement?.closest(selector)) continue;
        tail = card;
        const ids = new Set();
        if (home && !card.matches(jobLink)) {
            const dest = new URL(card.href);
            if (dest.origin !== location.origin || dest.username || dest.password ||
                !/^\/jobs\/search(?:-results)?\/?$/.test(dest.pathname)) continue;
            for (const value of dest.searchParams.getAll('currentJobId')) ids.add(value);
        }
        if (card.matches(jobLink)) ids.add(idFrom(card));
        for (const link of card.querySelectorAll(jobLink)) ids.add(idFrom(link));
        for (const node of [card, ...card.querySelectorAll('[data-job-id], [data-occludable-job-id], [data-entity-urn], [componentkey^="job-card-component-ref-"]')]) {
            addIds(ids, node);
        }
        const [id] = ids;
        if (ids.size !== 1 || !/^[0-9]{1,20}$/.test(id) || seen.has(id)) continue;
        if (home || modern) {
            const titleLine = first(card, 'p');
            if (!titleLine) continue;
            // LinkedIn renders the title twice for accessibility. The visible
            // copy omits the screen reader's verification announcement.
            const title = text(titleLine, 'span[aria-hidden="true"]') || text(card, 'p');
            if (!title) continue;
            const group = titleLine.parentElement.parentElement;
            const fields = [...(card.contains(group) ? group : card).querySelectorAll('p')]
                .filter(p => p !== titleLine)
                .filter(visible).map(p => p.innerText.trim().slice(0, 500))
                .filter(value => value && !/^[·•|,\s]+$/.test(value));
            seen.add(id);
            rows.push({id, title, company: fields[0] || '', location: fields[1] || '',
                description: id === panelId ? panelText : ''});
            if (rows.length >= limit) break;
            continue;
        }
        const title = text(card, '.job-card-list__title--link strong, .job-card-list__title strong, ' +
            '.artdeco-entity-lockup__title strong, a[href*="/jobs/view/"] strong',
            '.job-card-list__title, .artdeco-entity-lockup__title, .base-search-card__title, h3',
            'a[href*="/jobs/view/"]');
        if (!title) continue;
        seen.add(id);
        const company = text(card, '.job-card-container__primary-description, .artdeco-entity-lockup__subtitle, ' +
            '.base-search-card__subtitle', 'a[href*="/company/"]');
        const place = text(card, '.job-card-container__metadata-item, .artdeco-entity-lockup__caption, ' +
            '.job-search-card__location');
        rows.push({id, title, company, location: place, description: bodyText(description(card)) ||
            (id === panelId ? panelText : '')});
        if (rows.length >= limit) break;
    }
    const next = first(document, 'button.jobs-search-pagination__button--next, ' +
        '.jobs-search-pagination button[aria-label="Next"], .artdeco-pagination button.artdeco-pagination__button--next, ' +
        '.jobs-search-pagination button[aria-label="Далее"], button[aria-label="View next page" i], ' +
        'button[aria-label="Перейти на следующую страницу"]');
    const more = !home && !!next && !next.disabled && next.getAttribute('aria-disabled') !== 'true';
    const loading = list.getAttribute?.('aria-busy') === 'true' ||
        !!first(list, '[aria-busy="true"], .artdeco-loader, .jobs-search-results-list__loading, ' +
            '[class*="skeleton"], [class*="ghost-job"], [class*="loading-placeholder"]');
    // Advance by a viewport so IntersectionObserver can materialize intermediate cards.
    let scrolled = false;
    if (!home && tail && rows.length < limit) {
        for (let el = tail.parentElement; el; el = el.parentElement) {
            if (el !== document.scrollingElement && !/auto|scroll/.test(getComputedStyle(el).overflowY)) continue;
            if (el.clientHeight && el.scrollTop + el.clientHeight + 1 < el.scrollHeight) {
                el.scrollTop += Math.ceil(el.clientHeight * .85);
                scrolled = true;
            }
            break;
        }
    }
    return {rows, more, scrolled, loading, pendingPanel: !!modern && !panelText};
}"""


def search_keywords(url):
    values = parse_qs(urlsplit(url).query, keep_blank_values=True).get("keywords", [])
    return [" ".join(normalize("NFC", value).casefold().split()) for value in values]


def check_import_page(page, url, job, status, retry_after=None):
    path = trusted_path(page.url)
    captcha = path and (path.startswith("/captcha") or page.locator(CAPTCHA).count())
    if status == 429:
        # A challenge and a provider cooldown can apply to the same response.
        raise Stop("captcha" if captcha else "rate_limit", rate_limited=True, retry_after=retry_after)
    if captcha:
        raise Stop("captcha")
    issue = access_error(path, status)
    if issue:
        raise Stop(issue)
    if job:
        valid = re.fullmatch(r"/jobs/view/(?:[^/]+-)?" + job + "/?", path)
    elif url == JOBS_HOME:
        valid = path.rstrip("/") == "/jobs"
    elif url.startswith(RECOMMENDED):
        valid = path.rstrip("/") == "/jobs/collections/recommended"
    else:
        valid = path.rstrip("/") in ("/jobs/search", "/jobs/search-results")
        # Some redirects omit keywords. If present, the visible search must
        # still match the requested query even after manual navigation.
        actual = search_keywords(page.url)
        if actual and actual != search_keywords(url):
            raise Stop("layout")
    if not valid:
        raise Stop("layout")
    if page.locator(GUEST).count():
        raise Stop("login")
    return bool(page.locator(NAV).count())


def import_page(page, url, job, limit, rows, deadline, previous_url=None):
    """Follow only canonical URLs. A page may hydrate or use a virtualized list."""
    from playwright.sync_api import Error

    pause = randint(1000, 3000)
    if monotonic() + pause / 1000 >= deadline:
        raise Stop("network")
    page.wait_for_timeout(pause)
    # A sign-in prompt or CAPTCHA may have appeared during the pause.
    if previous_url and not check_import_page(page, previous_url, job, 0):
        raise Stop("layout")
    timeout = max(1, min(30000, int((deadline - monotonic()) * 1000)))
    response = page.goto(url, wait_until="domcontentloaded", timeout=timeout)
    status = response.status if response else 0
    retry_after = response.headers.get("retry-after") if status == 429 else None
    until = min(deadline, monotonic() + RENDER_SECONDS)
    stable = 0
    full_since = None
    previous = set()
    while monotonic() < until:
        if page.is_closed():
            raise Stop("cancelled")
        current = page.url
        try:
            if not check_import_page(page, url, job, status, retry_after):
                page.wait_for_timeout(250)
                continue
            data = page.evaluate(SNAPSHOT, dict(url=current, job=job, limit=limit))
            if not data or page.url != current:
                continue
        except Error as error:
            if navigating(error):
                continue
            raise
        if data.get("empty"):
            return False
        for row in data["rows"]:
            if len(rows) >= limit and row["id"] not in rows:
                continue
            existing = rows.setdefault(row["id"], row)
            for key, value in row.items():
                if not existing[key]:
                    existing[key] = value
            if job:
                return False
        if len(rows) == limit:
            # The detail panel often mounts shortly after the result list.
            full_since = full_since or monotonic()
            if not data.get("pendingPanel") or monotonic() - full_since >= 2:
                return False
        if data["rows"]:
            stable = stable + 1 if previous == rows.keys() and not data.get("scrolled") else 0
            if stable >= 7 and not data.get("loading"):
                return data["more"]
            previous = set(rows)
            if not stable:
                until = min(deadline, monotonic() + RENDER_SECONDS)
        page.wait_for_timeout(300)
    raise Stop("layout")


def import_jobs(context, url, limit):
    """Read only the requested jobs. Never use the public client or follow card links."""
    from playwright.sync_api import Error

    if not valid_import(url, limit):
        raise Stop("layout")
    page = context.pages[0] if context.pages else context.new_page()
    path = urlsplit(url).path
    job = path.split("/")[3] if path.startswith("/jobs/view/") else ""
    deadline = monotonic() + IMPORT_SECONDS
    rows = {}
    try:
        for index in range(8):
            before = len(rows)
            target = url
            if index:
                target += ("&" if "?" in url else "?") + f"start={25 * index}"
            more = import_page(page, target, job, limit, rows, deadline, url if index else None)
            if not rows and url == RECOMMENDED and not more:
                # Some accounts have an empty legacy collection but a live
                # personalized module on Jobs. Never fall back after a denial.
                import_page(page, JOBS_HOME, job, limit, rows, deadline, target)
                return list(rows.values()), False
            if not more:
                return list(rows.values()), False
            if len(rows) == before or monotonic() >= deadline:
                break
        return list(rows.values()), True
    except Stop as stopped:
        stopped.items = list(rows.values())
        raise
    except Error as error:
        stopped = Stop("cancelled" if page.is_closed() else "network")
        stopped.items = list(rows.values())
        raise stopped from error
