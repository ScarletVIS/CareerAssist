"""Offline user-client adapter tests. Run in the Telegram setup virtual environment."""
import importlib.util
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, patch

from telethon import errors, functions, types

helper_path = Path(__file__).resolve().parents[1] / "scripts" / "telegram-account.py"
spec = importlib.util.spec_from_file_location("careerassist_tg_account", helper_path)
helper = importlib.util.module_from_spec(spec)
spec.loader.exec_module(helper)


class DeliveryTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.profile = Path(temp.name)
        helper.store_credentials(self.profile, 123, "a" * 32)
        (self.profile / "account.session").touch()
        self.request = dict(action="send", expected_account="1", username="apply_here",
                            caption="Инженер", resume="Тестовое резюме")
        self.client = AsyncMock()
        self.client.get_me.return_value = types.User(id=1, is_self=True)
        self.person = types.User(id=2, username="apply_here")
        self.client.return_value = types.contacts.ResolvedPeer(types.PeerUser(2), [], [self.person])
        self.client.send_file.return_value = SimpleNamespace(id=7, chat_id=2, out=True, document=True)
        fake = patch.object(helper, "new_client", return_value=self.client)
        fake.start()
        self.addCleanup(fake.stop)

    async def deliver(self):
        return await helper.operate(self.profile, self.request)

    async def test_send_document_once_and_check_acknowledgement(self):
        self.assertEqual(await self.deliver(), {"result": "sent"})
        request = self.client.await_args.args[0]
        self.assertIsInstance(request, functions.contacts.ResolveUsernameRequest)
        self.assertEqual(request.username, "apply_here")
        self.client.send_file.assert_awaited_once()
        person, document = self.client.send_file.await_args.args
        self.assertEqual(person.id, 2)
        self.assertEqual(document.name, "resume.txt")
        self.assertEqual(document.getvalue().decode(), self.request["resume"])
        self.assertEqual(self.client.send_file.await_args.kwargs, {
            "caption": "Инженер", "force_document": True, "mime_type": "text/plain", "parse_mode": None,
        })

    async def test_never_sends_from_a_different_account_or_to_a_bot_group_or_self(self):
        self.request["expected_account"] = "8"
        self.assertEqual(await self.deliver(), {"result": "changed"})
        self.request["expected_account"] = "1"
        for target in [
            types.contacts.ResolvedPeer(types.PeerChannel(2), [], []),
            types.contacts.ResolvedPeer(types.PeerUser(2), [], [types.User(id=2, bot=True)]),
            types.contacts.ResolvedPeer(types.PeerUser(1), [], [types.User(id=1, is_self=True)]),
        ]:
            self.client.return_value = target
            self.assertEqual(await self.deliver(), {"result": "recipient"})
        self.client.send_file.assert_not_awaited()

    async def test_wait_and_ambiguous_submission_are_not_retried(self):
        for outcome, expected in [
            (errors.FloodWaitError(None, capture=60), {"result": "limited", "seconds": 60}),
            (errors.PeerFloodError(None), {"result": "limited", "seconds": 0}),
            (errors.UserRestrictedError(None), {"result": "limited", "seconds": 0}),
            (OSError(), {"result": "uncertain"}),
        ]:
            self.client.send_file.reset_mock()
            self.client.send_file.side_effect = outcome
            self.assertEqual(await self.deliver(), expected)
            self.client.send_file.assert_awaited_once()
        self.client.send_file.side_effect = None
        self.client.send_file.return_value = SimpleNamespace(id=7, chat_id=3, out=True, document=True)
        self.assertEqual(await self.deliver(), {"result": "uncertain"})


if __name__ == "__main__":
    unittest.main()
