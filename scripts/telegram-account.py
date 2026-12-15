"""CareerAssist Telegram login and single-delivery helper. Run with 'setup' for first login."""
import asyncio
import contextlib
import getpass
import io
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

IDENTIFIER = "app.careerassist.desktop"
DEPENDENCY = "Telethon>=1.40,<2"
RECIPIENT_ERRORS = {
    "UsernameInvalidError", "UsernameNotOccupiedError", "InputUserDeactivatedError",
    "UserPrivacyRestrictedError", "UserIsBlockedError", "YouBlockedUserError",
    "ChatWriteForbiddenError", "UserIsBotError", "PeerIdInvalidError",
    "ChatSendDocsForbiddenError", "AllowPaymentRequiredError", "PrivacyPremiumRequiredError",
    "UserNotMutualContactError",
}


def app_dir():
    if sys.platform == "win32":
        base = Path(os.environ["LOCALAPPDATA"])
    elif sys.platform == "darwin":
        base = Path.home() / "Library" / "Application Support"
    else:
        base = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share")
    return base / IDENTIFIER


def managed_python(root):
    return root / "telegram-venv" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")


def private_dir(path):
    path.mkdir(parents=True, mode=0o700, exist_ok=True)
    if os.name == "posix":
        path.chmod(0o700)


def load_credentials(folder):
    data = json.loads((folder / "api.json").read_text(encoding="utf-8"))
    api_id, api_hash = data["api_id"], data["api_hash"]
    if not isinstance(api_id, int) or api_id <= 0 or not re.fullmatch(r"[a-fA-F0-9]{32}", api_hash):
        raise ValueError("Invalid API credentials")
    return api_id, api_hash


def store_credentials(folder, api_id, api_hash):
    with tempfile.NamedTemporaryFile(dir=folder, mode="w", encoding="utf-8", delete=False) as out:
        json.dump({"api_id": api_id, "api_hash": api_hash}, out)
    try:
        os.replace(out.name, folder / "api.json")
    finally:
        Path(out.name).unlink(missing_ok=True)


def new_client(folder, api_id, api_hash, interactive=False):
    import telethon
    if telethon.__version__.split(".")[0] != "1":
        raise ImportError("Telethon v1 required")
    client = telethon.TelegramClient(
        str(folder / "account.session"), api_id, api_hash,
        request_retries=3 if interactive else 0,
        connection_retries=1 if interactive else 0,
        retry_delay=0, auto_reconnect=False, flood_sleep_threshold=0,
        raise_last_call_error=True, device_model="CareerAssist Desktop",
    )
    client.session.save_entities = False
    return client


async def sign_in(folder, action):
    private_dir(folder)
    try:
        api_id, api_hash = load_credentials(folder)
    except FileNotFoundError:
        if action == "logout":
            print("Аккаунт не подключён. / No account connected.")
            return
        api_id = int(input("Telegram API ID (my.telegram.org): ").strip())
        api_hash = getpass.getpass("Telegram API hash: ").strip()
        if api_id <= 0 or not re.fullmatch(r"[a-fA-F0-9]{32}", api_hash):
            raise ValueError("Invalid API credentials")
    client = new_client(folder, api_id, api_hash, interactive=True)
    try:
        if action == "logout":
            await client.connect()
            if not await client.log_out():
                raise RuntimeError("Telegram did not confirm logout")
            (folder / "api.json").unlink(missing_ok=True)
            print("Сеанс завершён. / Logged out.")
            return
        await client.start(
            phone=lambda: input("Номер телефона / Phone (+…): ").strip(),
            code_callback=lambda: getpass.getpass("Код Telegram / Telegram code: ").strip(),
            password=lambda: getpass.getpass("Пароль 2FA / 2FA password: "),
        )
        me = await client.get_me()
        if not me or me.bot or me.deleted:
            raise ValueError("A personal Telegram account is required")
        store_credentials(folder, api_id, api_hash)
        print("Аккаунт подключён. / Account connected.")
    finally:
        await client.disconnect()


async def operate(folder, request):
    client = None
    sending = False
    try:
        from telethon import errors, functions, types
    except ImportError:
        return {"result": "dependency"}
    try:
        if not (folder / "account.session").is_file():
            return {"result": "login"}
        client = new_client(folder, *load_credentials(folder))
        await client.connect()
        me = await client.get_me()
        if not me or me.bot or me.deleted or me.id <= 0:
            return {"result": "login"}
        if request["action"] == "account":
            return {"result": "account", "account": str(me.id)}
        if request["action"] != "send" or request["expected_account"] != str(me.id):
            return {"result": "changed"}
        username = request["username"].removeprefix("@")
        if not re.fullmatch(r"[A-Za-z][A-Za-z0-9_]{4,31}", username):
            return {"result": "recipient"}
        # Resolve the current username, without cached title/name fallback.
        resolved = await client(functions.contacts.ResolveUsernameRequest(username))
        if not isinstance(resolved.peer, types.PeerUser) or resolved.peer.user_id == me.id:
            return {"result": "recipient"}
        person = next((u for u in resolved.users if u.id == resolved.peer.user_id), None)
        if not isinstance(person, types.User) or person.bot or person.deleted or person.is_self:
            return {"result": "recipient"}
        if not request["resume"].strip() or len(request["caption"].encode("utf-16-le")) > 2048:
            return {"result": "content"}
        document = io.BytesIO(request["resume"].encode("utf-8"))
        document.name = "resume.txt"
        sending = True
        message = await client.send_file(person, document, caption=request["caption"],
                                         force_document=True, mime_type="text/plain", parse_mode=None)
        if message and message.id > 0 and message.out and message.chat_id == person.id and message.document:
            return {"result": "sent"}
        return {"result": "uncertain"}
    except ImportError:
        return {"result": "uncertain" if sending else "dependency"}
    except FileNotFoundError:
        return {"result": "uncertain" if sending else "login"}
    except Exception as exc:
        error_type = type(exc).__name__
        if error_type in RECIPIENT_ERRORS:
            return {"result": "recipient"}
        if error_type in {"PeerFloodError", "UserRestrictedError", "ApiIdPublishedFloodError",
                          "FrozenMethodInvalidError"} or isinstance(exc, errors.FloodError):
            return {"result": "limited", "seconds": max(0, int(getattr(exc, "seconds", 0)))}
        if isinstance(exc, errors.UnauthorizedError) or error_type in {
            "AuthKeyDuplicatedError", "UserDeactivatedBanError", "UserDeactivatedError",
            "SessionRevokedError",
        }:
            return {"result": "login"}
        return {"result": "uncertain" if sending else "connection"}
    finally:
        if client:
            with contextlib.suppress(Exception):
                await client.disconnect()


def main():
    os.umask(0o077)
    if len(sys.argv) == 3 and sys.argv[1] == "worker":
        req = json.loads(sys.stdin.buffer.read().decode("utf-8"))
        reply = asyncio.run(operate(Path(sys.argv[2]) / "telegram-account", req))
        print(json.dumps(reply))
        return
    if len(sys.argv) != 2 or sys.argv[1] not in ("setup", "login", "logout"):
        sys.exit("Usage: python3 telegram-account.py setup|login|logout")
    root = app_dir()
    python = managed_python(root)
    if sys.argv[1] == "setup":
        import venv
        private_dir(root / "telegram-venv")
        if importlib.util.find_spec("ensurepip"):
            venv.EnvBuilder(with_pip=True).create(root / "telegram-venv")
            install = [str(python), "-m", "pip", "install"]
        elif shutil.which("uv"):
            venv.EnvBuilder(with_pip=False).create(root / "telegram-venv")
            install = ["uv", "pip", "install", "--python", str(python)]
        else:
            sys.exit("Для создания окружения установите python3-venv или uv. / Install python3-venv or uv.")
        subprocess.run([*install, DEPENDENCY], check=True)
        subprocess.run([str(python), "-I", str(Path(__file__).resolve()), "login"], check=True)
    elif sys.argv[1] == "logout" and python.exists() and Path(sys.executable) != python:
        subprocess.run([str(python), "-I", str(Path(__file__).resolve()), "logout"], check=True)
    else:
        asyncio.run(sign_in(root / "telegram-account", sys.argv[1]))


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt) as exc:
        # Telegram exceptions may contain method parameters. Keep them out of logs.
        sys.exit("Telegram setup failed (" + type(exc).__name__ + "). Проверьте подключение и параметры входа.")
