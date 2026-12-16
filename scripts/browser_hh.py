"""Read a signed-in applicant's visible negotiations. Never submit forms or inspect credentials."""
from hashlib import sha256
from itertools import zip_longest
import re
from time import monotonic
from urllib.parse import parse_qs, urlparse

LIST = "https://hh.ru/applicant/negotiations"
SIGN_IN = "https://hh.ru/account/login?backurl=%2Fapplicant%2Fnegotiations&role=applicant"
LIST_PATH = "/applicant/negotiations"
MAX_PAGES = 3
MAX_CHATS = 8
MAX_MESSAGES = 40
CARD = '[data-qa="negotiations-item"]:visible'
EMPTY = '[data-qa="negotiations-empty"]:visible, [data-qa="negotiations-list-empty"]:visible'
LOGIN = ('input[type="password"]:visible, input[type="tel"]:visible, '
         '[data-qa="account-login-form"]:visible, [data-qa="login-input-username"]:visible')
CHALLENGE = ('[data-qa*="captcha"]:visible, input[name*="captcha"]:visible, '
             'iframe[src*="captcha"]:visible, [data-qa="access-denied"]:visible')
CHAT = ('[data-qa="negotiations-item-chat"], [data-qa="negotiations-item-chat-link"], '
        '[data-qa="negotiations-item-chat-button"], [data-qa="negotiations-item-open-chat"]')
MESSAGE = ('[data-qa="chatik-message"], [data-qa="chat-message"], '
           '[data-message-id], [data-qa="chatik-message-text"], [data-qa="chat-message-text"]')
VISIBLE_MESSAGE = f":is({MESSAGE}):visible"
NON_STATUS = (f'{MESSAGE}, [data-qa*="chat" i], [data-qa*="message" i], [data-qa*="preview" i], '
              '[class*="chat" i], [class*="message" i], [class*="preview" i], '
              'a, button, [role="button"], [role="log"]')
STATUS = re.compile(
    r"^(?:отклик отправлен|отклик доставлен|отклик просмотрен|не просмотрен[оа]?|"
    r"просмотрен[ао]?|приглашение(?: на интервью)?|отказ|собеседование|на рассмотрении|"
    r"ожидание|выход на работу|предложение о работе|оффер|вакансия закрыта|"
    r"applied|application sent|invitation|rejected|viewed|not viewed)$", re.I)
OUTGOING = re.compile(
    r"^(?:вы откликнулись|ваш отклик|отклик (?:отправлен|доставлен|просмотрен)|"
    r"application sent|you applied)(?:$|[ ,·])", re.I)


class Stop(Exception):
    def __init__(self, result):
        self.result = result


def official(url):
    parsed = urlparse(url)
    return (parsed.scheme == "https" and not parsed.username and not parsed.password
            and bool(re.fullmatch(r"([a-z0-9-]+\.)*hh\.ru", parsed.netloc.lower())))


def list_page(url):
    return official(url) and urlparse(url).path.rstrip("/") == LIST_PATH


def goto(page, url):
    if not list_page(url):
        raise Stop("layout")
    response = page.goto(url, wait_until="domcontentloaded")
    if response and response.status in (403, 429):
        raise Stop("challenge")
    if response and response.status == 401:
        raise Stop("login")
    if response and response.status >= 400:
        raise Stop("network")


def check_page(page):
    if page.is_closed():
        raise Stop("cancelled")
    if not official(page.url):
        raise Stop("login")
    path = urlparse(page.url).path
    if ("captcha" in path or page.locator(CHALLENGE).count()
            or page.get_by_text(re.compile(
                r"^(?:Доступ ограничен|Подтвердите, что вы не робот|Access denied)$", re.I
            )).first.is_visible()):
        raise Stop("challenge")
    if path.startswith(("/account/login", "/auth/", "/account/signup")) or page.locator(LOGIN).count():
        return "login"
    return "ready"


def list_content(page):
    if page.locator(CARD).count():
        return True
    if (page.locator(EMPTY).count() or page.get_by_text(re.compile(
            r"^(?:У вас пока нет откликов(?: и приглашений)?|Вы пока не откликались на вакансии)[.!]?$",
            re.I)).first.is_visible()):
        return False
    return None


def manual_login(page):
    # A challenge can be part of sign-in. Leave the window to the user.
    # Do not reload a denied page, interact with a challenge or inspect inputs.
    blocked = False

    def document(response):
        nonlocal blocked
        if response.request.is_navigation_request() and response.frame == page.main_frame:
            blocked = response.status in (403, 429)

    page.on("response", document)
    try:
        page.goto(SIGN_IN, wait_until="commit", timeout=30000)
        deadline = monotonic() + 300
        while monotonic() < deadline:
            if page.is_closed():
                raise Stop("cancelled")
            if not blocked and list_page(page.url):
                try:
                    if check_page(page) == "ready":
                        content = list_content(page)
                        if content is not None:
                            return content
                except Stop as stop:
                    if stop.result != "challenge":
                        raise
            page.wait_for_timeout(350)
        if blocked:
            raise Stop("challenge")
        raise Stop("layout" if list_page(page.url) else "cancelled")
    finally:
        page.remove_listener("response", document)


def wait_list(page):
    deadline = monotonic() + 8
    while True:
        if check_page(page) == "login":
            raise Stop("login")
        if list_page(page.url):
            content = list_content(page)
            if content is not None:
                return content
        if monotonic() >= deadline:
            raise Stop("layout")
        page.wait_for_timeout(350)


def first_text(root, css):
    for node in root.locator(css).all():
        if node.is_visible():
            text = node.inner_text().strip()
            if text:
                return text
    return ""


def vacancy_id(row):
    links = row.locator('a[data-qa="negotiations-item-vacancy-link"], a[href*="/vacancy/"]').all()
    for link in links:
        if not link.is_visible():
            continue
        url = link.evaluate("a => a.href")
        match = re.fullmatch(r"/vacancy/([1-9][0-9]{0,18})/?", urlparse(url).path)
        if official(url) and match:
            return match[1], link.inner_text().strip()
    return None, ""


def topic_id(row, vacancy):
    for name in ("data-negotiation-id", "data-topic-id"):
        topic = row.get_attribute(name)
        if topic and re.fullmatch(r"[1-9][0-9]{0,18}", topic):
            return "topic:" + topic
    for url in row.locator("a[href]:visible").evaluate_all("links => links.map(a => a.href)"):
        if not official(url):
            continue
        query = parse_qs(urlparse(url).query)
        for key in ("topicId", "topic_id", "negotiationId"):
            topic = query.get(key, [""])[0]
            if re.fullmatch(r"[1-9][0-9]{0,18}", topic):
                return "topic:" + topic
    # Some layouts expose only the posting ID. Reject collisions in the batch.
    return "vacancy:" + vacancy


def fallback_status(row, title, company):
    # Older layouts use plain text. A chat preview can itself say “Отклик отправлен”.
    # Skip those subtrees before reading text, even when chat downloads are enabled.
    lines = row.evaluate("""(row, skip) => {
        const lines = [];
        function visit(node) {
            if (node.nodeType === Node.TEXT_NODE) {
                if (node.parentElement.checkVisibility({visibilityProperty: true}))
                    lines.push(node.data);
            } else if (node instanceof HTMLElement && !node.matches(skip)) {
                if (node.querySelector(skip)) node.childNodes.forEach(visit);
                else if (node.checkVisibility({visibilityProperty: true})) lines.push(node.innerText);
            }
        }
        row.childNodes.forEach(visit);
        return lines;
    }""", NON_STATUS)
    for text in lines:
        for line in text.splitlines():
            line = line.strip()
            if STATUS.fullmatch(line) and line not in (title, company):
                return line
    return ""


def observation(row):
    vacancy, title = vacancy_id(row)
    if not vacancy or not title:
        return None
    company = first_text(row, '[data-qa="negotiations-item-employer-name"], '
                              '[data-qa="negotiations-item-company"], a[href*="/employer/"]')
    status = first_text(row, '[data-qa="negotiations-item-status"], '
                             '[data-qa="negotiations-item-state"], [data-qa="negotiations-item-status-text"]')
    if not status:
        status = fallback_status(row, title, company)
    if not status:
        return None
    outgoing = OUTGOING.match(status) or OUTGOING.match(first_text(
        row, '[data-qa="negotiations-item-response-date"], [data-qa="negotiations-item-response"]'))
    return dict(externalId=topic_id(row, vacancy), vacancyId=vacancy, title=title[:1024],
                company=company[:1024], status=status[:512], isApplication=bool(outgoing), messages=[])


def chat_button(row):
    button = row.locator(CHAT).or_(row.get_by_text(
        re.compile(r"^(?:Открыть чат|Чат|В чат|Перейти в чат|Открыть переписку|Open chat|Chat)$", re.I)
    ))
    for node in button.all():
        if node.is_visible() and node.is_enabled():
            return node
    return None


def read_messages(frame):
    messages = []
    occurrences = {}
    nodes = frame.locator(VISIBLE_MESSAGE).all()
    # A message may have both a data-message-id wrapper and a text span.
    nodes = [n for n in nodes if not n.evaluate(
        "(n, css) => !!n.parentElement?.closest(css)", MESSAGE)]
    partial = len(nodes) > MAX_MESSAGES
    for node in nodes[-MAX_MESSAGES:]:
        body = first_text(node, '[data-qa="chatik-message-text"], [data-qa="chat-message-text"], '
                                '[data-qa="message-text"]')
        if not body and node.get_attribute("data-qa") in ("chatik-message-text", "chat-message-text"):
            body = node.inner_text().strip()
        if not body:
            partial = True
            continue
        author = first_text(node, '[data-qa$="-author"], [data-qa$="-sender"]')
        when = first_text(node, 'time, [data-qa$="-time"], [data-qa$="-date"]')
        identity = node.get_attribute("data-message-id") or ""
        if not re.fullmatch(r"[A-Za-z0-9_:-]{1,128}", identity):
            stamp = node.evaluate("n => n.querySelector('time[datetime]')?.dateTime")
            if not stamp:
                # Ignore volatile relative dates, e.g. "сегодня" -> "вчера".
                clock = re.search(r"\b\d{1,2}:\d{2}\b", when)
                stamp = clock[0] if clock else ""
            identity = "text:" + sha256("\0".join((author, stamp, body)).encode()).hexdigest()
            # Preserve identical messages even when hh shows only minute precision.
            occurrences[identity] = occurrences.get(identity, 0) + 1
            if occurrences[identity] > 1:
                identity += ":" + str(occurrences[identity])
        messages.append(dict(id=identity, text=body[:32768], author=author[:1024], time=when[:256]))
        partial |= len(body) > 32768
    return messages, partial


def read_chat(page, expected, deadline):
    # A new, dedicated page for each chat prevents stale messages from a
    # previously open thread being attributed to this posting.
    if not wait_list(page):
        return [], True
    rows = [r for r in page.locator(CARD).all() if vacancy_id(r)[0] == expected["vacancyId"]
            and topic_id(r, expected["vacancyId"]) == expected["externalId"]]
    if len(rows) != 1:
        return [], True
    button = chat_button(rows[0])
    if button is None:
        return [], True
    href = button.evaluate("el => el.closest('a[href]')?.href")
    if href and not official(href):
        return [], True
    if button.evaluate("""el => {
        const control = el.closest('button, input, select, textarea, label');
        return !!el.closest('form, input') || !!control?.form ||
            (control?.hasAttribute('type') && ['submit', 'reset'].includes(control.type));
    }"""):
        return [], True
    if any(f.locator(VISIBLE_MESSAGE).count() for f in page.frames if official(f.url)):
        # An existing conversation is already open; its identity is uncertain.
        return [], True
    button.click()
    until = min(monotonic() + 5, deadline)
    while monotonic() < until:
        if check_page(page) == "login":
            raise Stop("login")
        for frame in page.frames:
            if frame != page.main_frame and urlparse(frame.url).netloc != "chatik.hh.ru":
                continue
            if not official(frame.url):
                continue
            if frame.locator(CHALLENGE).count():
                raise Stop("challenge")
            if frame.locator(VISIBLE_MESSAGE).count():
                messages, partial = read_messages(frame)
                if messages:
                    return messages, partial
            if frame.locator('[data-qa="chatik-empty"]:visible, [data-qa="chat-empty"]:visible').count():
                return [], False
        page.wait_for_timeout(250)
    return [], True


def page_number(url):
    raw = parse_qs(urlparse(url).query).get("page", ["0"])[0]
    return int(raw) if re.fullmatch(r"[0-9]{1,5}", raw) else 0


def chat_order(chats, state):
    # Reserve capacity for new messages, then rotate through the rest on
    # each page so a long list never starves older conversations.
    priority = [chat for chat in chats if not chat[0]][:MAX_CHATS // 2]
    pages = {}
    for chat in chats:
        if chat not in priority:
            pages.setdefault(page_number(chat[2]), []).append(chat)
    yield from priority
    queues = []
    for page, rows in pages.items():
        start = state.get(f"chat{page}", 0)
        start = start % len(rows) if isinstance(start, int) else 0
        queues.append(rows[start:] + rows[:start])
    for group in zip_longest(*queues):
        for chat in group:
            if chat:
                page = page_number(chat[2])
                state[f"chat{page}"] = (pages[page].index(chat) + 1) % len(pages[page])
                yield chat


def read(context, interactive, read_messages_enabled, state=None):
    if state is None:
        state = {}
    page = context.pages[0] if context.pages else context.new_page()
    if interactive:
        populated = manual_login(page)
    else:
        goto(page, LIST)
        populated = wait_list(page)
    if not populated:
        return [], False
    deadline = monotonic() + 55
    items, chats, duplicates = {}, [], set()
    partial = False
    seen_pages = set()
    for index in range(MAX_PAGES):
        seen_pages.add(page.url)
        rows = page.locator(CARD).all()
        partial |= len(rows) > 100
        for row in rows[:100]:
            item = observation(row)
            if not item:
                partial = True
                continue
            key = item["externalId"]
            if key in items:
                if key.startswith("vacancy:") or item["vacancyId"] != items[key]["vacancyId"]:
                    duplicates.add(key)
                    partial = True
                continue
            items[key] = item
            if read_messages_enabled:
                if chat_button(row) is not None:
                    unread = row.locator('[data-qa="negotiations-item-badge"]:visible').count()
                    chats.append((not unread, key, page.url))
                else:
                    partial = True
        if not items:
            raise Stop("layout")
        next_page = page.locator('[data-qa="pager-next"]:visible, a[rel="next"]:visible').first
        resume = state.pop("page", 0)
        if not next_page.count() or next_page.get_attribute("aria-disabled") == "true":
            break
        url = next_page.evaluate("el => el.closest('a[href]')?.href")
        if not url or not list_page(url) or url in seen_pages:
            partial = True
            break
        if index == 0 and isinstance(resume, int) and 0 < resume < 100000 and page_number(url):
            # Resume only the page number seen previously, never a saved URL.
            url = f"{LIST}?page={resume}"
        if index + 1 == MAX_PAGES or monotonic() >= deadline:
            state["page"] = page_number(url)
            partial = True
            break
        goto(page, url)
        if not wait_list(page):
            partial = True
            break

    for key in duplicates:
        items.pop(key)
    if not items:
        raise Stop("layout")
    chats = [c for c in chats if c[1] in items]
    partial |= len(chats) > MAX_CHATS
    order = chat_order(chats, state)
    for _ in range(min(MAX_CHATS, len(chats))):
        if monotonic() >= deadline:
            partial = True
            break
        _, key, url = next(order)
        chat_page = context.new_page()
        try:
            goto(chat_page, url)
            messages, incomplete = read_chat(chat_page, items[key], deadline)
            items[key]["messages"] = messages
            partial |= incomplete
        finally:
            chat_page.close()
    return list(items.values()), partial
