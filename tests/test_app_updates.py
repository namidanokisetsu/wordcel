import unittest

from wordcel.gui.app_updates import RELEASES, release_links


class ReleaseLinksTests(unittest.TestCase):
    def setUp(self):
        self.payload = {
            "tag_name": "v1.10.0",
            "assets": [
                {"name": file, "state": "uploaded"}
                for file in (
                    "wordcel.macos.arm64.dmg",
                    "wordcel.macos.x86_64.dmg",
                    "wordcel-1.10.0-windows-x64-setup.exe",
                )
            ],
        }

    def test_selects_installer_for_platform_and_architecture(self):
        for system, machine, file in (
            ("darwin", "arm64", "wordcel.macos.arm64.dmg"),
            ("darwin", "x86_64", "wordcel.macos.x86_64.dmg"),
            ("win32", "AMD64", "wordcel-1.10.0-windows-x64-setup.exe"),
        ):
            with self.subTest(system=system, machine=machine):
                self.assertEqual(release_links(self.payload, "1.9.9", system, machine), (
                    "1.10.0", f"{RELEASES}/tag/v1.10.0", f"{RELEASES}/download/v1.10.0/{file}",
                ))

    def test_current_or_newer_install_does_not_offer_update(self):
        for current in ("1.10.0", "1.11.0"):
            self.assertIsNone(release_links(self.payload, current, "darwin", "arm64"))

    def test_pending_or_unavailable_installer_still_links_the_release(self):
        self.payload["assets"][0]["state"] = "new"
        for system in ("darwin", "linux"):
            self.assertEqual(release_links(self.payload, "1.9.0", system, "arm64"),
                             ("1.10.0", f"{RELEASES}/tag/v1.10.0", ""))
