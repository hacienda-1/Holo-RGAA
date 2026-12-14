import base64
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import run_models


class DatasetImages(unittest.TestCase):
    def setUp(self):
        tmp = self.enterContext(tempfile.TemporaryDirectory())
        self.parent = Path(tmp)
        self.lot = self.parent / "lot"
        (self.lot / "img").mkdir(parents=True)
        self.enterContext(patch.object(run_models, "OUT", self.lot))

    def test_relative_image_and_legacy_name(self):
        data = b"fixture"
        (self.lot / "img" / "card.jpg").write_bytes(data)
        for name in ("img/card.jpg", "card"):
            with self.subTest(name=name):
                self.assertEqual(base64.b64decode(run_models.image_b64({"image": name})), data)
        self.assertIsNone(run_models.image_b64({}))

    def test_reject_paths_outside_lot_before_read(self):
        sibling = self.parent / "lot-other"
        sibling.mkdir()
        (self.lot / "link").symlink_to(sibling, target_is_directory=True)
        (self.lot / "img" / "legacy.jpg").symlink_to(sibling / "missing.jpg")
        for name in (str(self.lot / "img" / "card.jpg"), "../lot-other/card.jpg",
                     "link/card.jpg", "legacy"):
            with self.subTest(name=name), patch.object(Path, "read_bytes") as read:
                with self.assertRaisesRegex(ValueError, "relatif au lot|sort du lot"):
                    run_models.image_b64({"image": name})
                read.assert_not_called()

    def test_backends_do_not_submit_invalid_image(self):
        item = {"ctx": "", "alt": "", "image": str(self.lot / "img" / "card.jpg")}
        with patch.dict(run_models.os.environ, {"TEST_MODEL_KEY": "test"}):
            with patch.object(run_models.urllib.request, "urlopen") as send:
                with self.assertRaisesRegex(ValueError, "relatif au lot"):
                    run_models.call_ollama("test", item)
                with self.assertRaisesRegex(ValueError, "relatif au lot"):
                    run_models.call_openai("https://example.invalid", "test", "TEST_MODEL_KEY", item)
                send.assert_not_called()
