"""One request per process. Only a registered provider may choose where to browse."""
import json
import os
from pathlib import Path
import sys

# The desktop starts Python in isolated mode (-I) with the bundled adapters.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import browser_hh
import browser_linkedin

PROVIDERS = {"hh": browser_hh, "linkedin": browser_linkedin}
MAX_RESPONSE = 8 * 1024 * 1024


def reply(result, items=None, partial=False):
    return {"result": result, "items": items or [], "partial": partial}


def encode(result):
    def dump(value):
        return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")

    # Leave room for the envelope and separators. Bound output even when a
    # provider returns many large messages with JSON escape sequences.
    remaining = MAX_RESPONSE - max(128, len(dump({**result, "items": []})))
    kept = []
    for item in result["items"]:
        messages = item.get("messages", ())
        if messages:
            item["messages"] = []
        remaining -= len(dump(item)) + 1
        if remaining < 0:
            result["partial"] = True
            break
        kept.append((item, messages))
    result["items"] = [item for item, _ in kept]
    for item, messages in kept:
        for message in reversed(messages):
            size = len(dump(message)) + 1
            if size > remaining:
                result["partial"] = True
                break
            item["messages"].insert(0, message)
            remaining -= size
    return dump(result)


def notify_captcha():
    # One optional progress byte before the final JSON reply, only during sign-in.
    sys.stdout.buffer.write(b"!")
    sys.stdout.buffer.flush()


def run(request, on_captcha=None):
    provider = PROVIDERS.get(request["provider"])
    action = request["action"]
    if provider is None or action not in ("probe", "connect", "sync", "browse", "import", "scheduled"):
        return reply("layout")
    if action == "sync" and provider is not browser_hh:
        return reply("layout")
    importing = action in ("import", "scheduled")
    if importing:
        if provider is not browser_linkedin or not provider.valid_import(request.get("url"), request.get("limit")):
            return reply("layout")
    elif action == "browse":
        if provider is not browser_linkedin or not provider.jobs_url(request.get("url")):
            return reply("layout")
    elif request.get("url") is not None:
        return reply("layout")
    if provider is browser_linkedin and request.get("readMessages"):
        return reply("layout")
    from playwright.sync_api import Error, sync_playwright

    with sync_playwright() as runtime:
        if not Path(runtime.chromium.executable_path).is_file():
            return reply("dependency")
        if action == "probe":
            try:
                browser = runtime.chromium.launch(
                    channel="chromium", headless=True, chromium_sandbox=True, timeout=15000)
                try:
                    browser.new_context(offline=True).new_page()
                finally:
                    browser.close()
            except Error:
                return reply("dependency")
            return reply("ok")

        profile = Path(request["profile"])
        if not profile.is_absolute() or profile.is_symlink():
            return reply("layout")
        if (importing or action in ("sync", "browse")) and not profile.is_dir():
            return reply("login")
        profile.mkdir(parents=True, mode=0o700, exist_ok=True)
        if os.name == "posix":
            profile.chmod(0o700)
        interactive = action not in ("sync", "scheduled")
        try:
            # Use the same browser build for interactive login and background reads.
            context = runtime.chromium.launch_persistent_context(
                profile, channel="chromium", headless=not interactive,
                chromium_sandbox=True, accept_downloads=False, timeout=15000,
                locale="ru-RU", viewport={"width": 1280, "height": 900},
            )
        except Error as error:
            if any(s in str(error) for s in ("ProcessSingleton", "profile in use", "SingletonLock")):
                return reply("busy")
            return reply("dependency")

        try:
            context.set_default_timeout(2500)
            context.set_default_navigation_timeout(12000)
            if provider is browser_linkedin:
                if action == "connect":
                    provider.connect(context, on_captcha=on_captcha)
                elif importing:
                    items, partial = provider.import_jobs(context, request["url"], request["limit"])
                    return reply("ok", items, partial)
                else:
                    provider.browse(context, request["url"])
                return reply("ok")
            # Only progress counters live here. Browser session data stays in Chromium.
            cursor = profile / "careerassist-progress.json"
            try:
                state = json.loads(cursor.read_text(encoding="ascii"))
                if not isinstance(state, dict):
                    state = {}
            except (OSError, ValueError):
                state = {}
            items, partial = provider.read(context, interactive, request.get("readMessages") is True, state, on_captcha=on_captcha)
            cursor.write_text(json.dumps(state), encoding="ascii")
            return reply("ok", items, partial)
        except provider.Stop as stopped:
            if importing:
                result = reply(stopped.result, stopped.items, bool(stopped.items))
                if action == "scheduled" and stopped.rate_limited:
                    result["rateLimited"] = True
                    if stopped.retry_after:
                        result["retryAfter"] = stopped.retry_after[:128]
                return result
            return reply(stopped.result)
        except Error as error:
            if "has been closed" in str(error):
                return reply("ok" if action == "browse" else "cancelled")
            return reply("network")
        finally:
            try:
                context.close()
            except Error:
                pass


if __name__ == "__main__":
    try:
        result = run(json.loads(sys.stdin.buffer.read(16384)), notify_captcha)
    except (ImportError, OSError):
        result = reply("dependency")
    except Exception:
        # Exceptions from the browser can contain URLs and private page content.
        result = reply("layout")
    sys.stdout.buffer.write(encode(result))
