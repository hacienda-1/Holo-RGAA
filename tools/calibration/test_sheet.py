#!/usr/bin/env python3
"""Tests du périmètre des images de la feuille d'étiquetage."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import sheet


class SheetImagePaths(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.lot = Path(tmp.name) / "lot"
        self.lot.mkdir()
        self.image = self.lot / "img" / "card.jpg"
        self.image.parent.mkdir()
        self.image.touch()

    def build(self, *cards):
        return sheet.build(cards, self.lot, "test", "Test", "")

    def assert_rejected(self, image):
        with patch.object(sheet, "b64") as encode:
            with self.assertRaisesRegex(SystemExit, "carte t01"):
                self.build({"qid": "t01", "alt": "", "image": image})
            encode.assert_not_called()

    def outside_image(self):
        # Un répertoire voisin avec le même préfixe ne fait pas partie du lot.
        outside = self.lot.with_name("lot-other") / "card.jpg"
        outside.parent.mkdir()
        outside.touch()
        return outside

    def test_rejects_absolute_path_even_inside_lot(self):
        self.assert_rejected(str(self.image))

    def test_rejects_parent_path_outside_lot(self):
        outside = self.outside_image()
        self.assert_rejected(f"../{outside.parent.name}/{outside.name}")

    def test_rejects_link_outside_lot(self):
        outside = self.outside_image()
        link = self.lot / "link"
        try:
            link.symlink_to(outside.parent, target_is_directory=True)
        except (NotImplementedError, OSError):
            self.skipTest("création de liens symboliques indisponible")
        self.assert_rejected("link/card.jpg")

    def test_embeds_nested_image_once_per_path_and_allows_imageless_cards(self):
        with patch.object(sheet, "b64", return_value="encoded") as encode:
            html = self.build({"qid": "t01", "alt": "", "image": "img/card.jpg"},
                              {"qid": "t02", "alt": "", "image": "img/card.jpg"},
                              {"qid": "t03", "alt": ""})
        encode.assert_called_once_with(self.image.resolve())
        self.assertEqual(html.count('src="data:image/jpeg;base64,encoded"'), 2)
