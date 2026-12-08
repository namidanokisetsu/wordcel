"""Wordcel version and the published installer for this platform."""

import json
import platform
import re
import sys

from PyQt6.QtCore import QUrl
from PyQt6.QtGui import QDesktopServices
from PyQt6.QtNetwork import QNetworkAccessManager, QNetworkReply, QNetworkRequest
from PyQt6.QtWidgets import QFormLayout, QHBoxLayout, QLabel, QPushButton, QWidget

from wordcel import USER_AGENT, __version__
from wordcel.gui.settings_section import StatusLabel

RELEASES = "https://github.com/namidanokisetsu/wordcel/releases"
LATEST_RELEASE = "https://api.github.com/repos/namidanokisetsu/wordcel/releases/latest"


def version_number(tag):
    match = re.fullmatch(r"v?([0-9]+)\.([0-9]+)\.([0-9]+)", tag)
    if match is None:
        raise ValueError("Expected a Wordcel release version")
    return tuple(map(int, match.groups()))


def release_links(payload, current, system, machine):
    tag = payload["tag_name"]
    if version_number(tag) <= version_number(current):
        return None
    release = f"{RELEASES}/tag/{tag}"
    installer = None
    if system == "darwin" and machine in ("arm64", "x86_64"):
        installer = f"wordcel.macos.{machine}.dmg"
    elif system == "win32" and machine.lower() in ("amd64", "x86_64"):
        installer = f"wordcel-{tag.removeprefix('v')}-windows-x64-setup.exe"
    if installer and any(asset["name"] == installer and asset.get("state") == "uploaded"
                         for asset in payload["assets"]):
        return tag.removeprefix("v"), release, f"{RELEASES}/download/{tag}/{installer}"
    return tag.removeprefix("v"), release, ""


class AppUpdates(QWidget):
    def __init__(self):
        super().__init__()
        self.network = QNetworkAccessManager(self)
        self.release_url = ""
        self.installer_url = ""
        form = QFormLayout(self)
        form.addRow("Version", QLabel(__version__))
        self.check_button = QPushButton("Check for updates")
        self.check_button.clicked.connect(self.check)
        self.download_button = QPushButton("Download installer")
        self.download_button.clicked.connect(lambda: self.open_url(self.installer_url))
        self.download_button.hide()
        self.release_button = QPushButton("View release")
        self.release_button.clicked.connect(lambda: self.open_url(self.release_url))
        self.release_button.hide()
        buttons = QHBoxLayout()
        for button in (self.check_button, self.download_button, self.release_button):
            buttons.addWidget(button)
        buttons.addStretch()
        form.addRow(buttons)
        self.status = StatusLabel()
        form.addRow(self.status)

    def check(self):
        self.check_button.setEnabled(False)
        self.download_button.hide()
        self.release_button.hide()
        self.status.setText("Checking for updates…")
        request = QNetworkRequest(QUrl(LATEST_RELEASE))
        request.setRawHeader(b"Accept", b"application/vnd.github+json")
        request.setRawHeader(b"User-Agent", USER_AGENT.encode("ascii"))
        request.setTransferTimeout(10_000)
        reply = self.network.get(request)
        reply.finished.connect(self.check_finished)

    def check_finished(self):
        reply = self.sender()
        try:
            if reply.error() != QNetworkReply.NetworkError.NoError:
                raise ValueError("GitHub request failed")
            update = release_links(json.loads(bytes(reply.readAll())), __version__, sys.platform, platform.machine())
        except (ValueError, KeyError, TypeError):
            self.status.setText("Couldn’t check for updates. Try again.")
            return
        finally:
            reply.deleteLater()
            self.check_button.setEnabled(True)

        if update is None:
            self.status.setText("Wordcel is up to date.")
            return

        version, self.release_url, self.installer_url = update
        self.status.setText(f"Version {version} is available.")
        self.download_button.setVisible(bool(self.installer_url))
        self.release_button.show()

    def open_url(self, url):
        if url and not QDesktopServices.openUrl(QUrl(url)):
            self.status.setText("Couldn’t open your browser.")
