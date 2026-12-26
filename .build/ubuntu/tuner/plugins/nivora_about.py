from pathlib import Path
import os
import platform
import shutil
import socket
import subprocess
import time

from nivora_ui import (
    GLib, action, group, page, toast, Tuner, value_row,
)
from nivora_util import (
    certificate_fingerprint, format_bytes, format_cores, format_uptime,
    read_meminfo, read_os_release,
)


def gnome_version():
    try:
        result = subprocess.run(["gnome-shell", "--version"], capture_output=True,
                                text=True, timeout=2, env=dict(os.environ, LC_ALL="C"))
        return result.stdout.strip().split()[-1] if result.returncode == 0 else "—"
    except (OSError, subprocess.SubprocessError):
        return "—"


def cpu_model():
    try:
        for line in Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines():
            key, _, value = line.partition(":")
            if key.strip() == "model name" and value.strip():
                return value.strip()
    except OSError:
        pass
    return platform.processor() or "—"


def ip_addresses():
    try:
        result = subprocess.run(["hostname", "-I"], capture_output=True, text=True,
                                timeout=2, env=dict(os.environ, LC_ALL="C"))
        values = result.stdout.split()
        return ", ".join(values) if values else "—"
    except (OSError, subprocess.SubprocessError):
        return "—"


def uptime_seconds():
    try:
        return float(Path("/proc/uptime").read_text().split()[0])
    except (OSError, ValueError, IndexError):
        return None


class About(Tuner.Addin):
    def do_activate(self):
        content = page(self, "about", "О системе", "help-about-symbolic", 50)
        rows = {}
        system = group(content, "Система")
        for key, title in (
            ("os", "Ubuntu"),
            ("gnome", "GNOME"),
            ("kernel", "Ядро Linux"),
            ("cpu", "Процессор"),
            ("memory", "Оперативная память"),
            ("disk", "Домашний каталог"),
            ("uptime", "Время работы"),
        ):
            rows[key] = value_row(system, title)
        connection = group(content, "Подключение")
        for key, title in (
            ("hostname", "Имя хоста"),
            ("addresses", "IP-адреса"),
            ("rdp", "Нативный RDP"),
            ("web", "Веб-клиент"),
            ("fingerprint", "Сертификат RDP (SHA-256)"),
        ):
            rows[key] = value_row(connection, title, lines=4 if key == "fingerprint" else 2)
        rows["rdp"].set_subtitle("Порт 14389/TCP, пользователь desktop")
        rows["web"].set_subtitle("Порт 14099, вход через Umbrel")

        actions = group(content, "Действия")
        action(actions, "Открыть домашнюю папку", "/home/desktop",
               "folder-symbolic", self.open_home)

        def refresh(*_):
            release = read_os_release()
            rows["os"].set_subtitle(release.get("PRETTY_NAME") or release.get("VERSION_ID") or "Ubuntu")
            rows["gnome"].set_subtitle(gnome_version())
            rows["kernel"].set_subtitle(platform.release())
            cores = os.cpu_count()
            rows["cpu"].set_subtitle(f"{cpu_model()} · {format_cores(cores)}" if cores else cpu_model())
            memory = read_meminfo()
            if "MemTotal" in memory:
                available = memory.get("MemAvailable", memory.get("MemFree"))
                value = format_bytes(memory["MemTotal"])
                if available is not None:
                    value += f" · свободно {format_bytes(available)}"
                rows["memory"].set_subtitle(value)
            else:
                rows["memory"].set_subtitle("—")
            try:
                usage = shutil.disk_usage("/home/desktop")
                rows["disk"].set_subtitle(
                    f"{format_bytes(usage.used)} из {format_bytes(usage.total)} · "
                    f"свободно {format_bytes(usage.free)}")
            except OSError:
                rows["disk"].set_subtitle("—")
            seconds = uptime_seconds()
            rows["uptime"].set_subtitle(format_uptime(seconds) if seconds is not None else "—")
            rows["hostname"].set_subtitle(socket.gethostname() or "—")
            rows["addresses"].set_subtitle(ip_addresses())
            cert = Path(GLib.get_user_data_dir()) / "gnome-remote-desktop" / "tls.crt"
            fingerprint = certificate_fingerprint(cert)
            if fingerprint:
                parts = fingerprint.split(":")
                fingerprint = "\n".join(
                    ":".join(parts[i:i + 8]) for i in range(0, len(parts), 8))
            rows["fingerprint"].set_subtitle(fingerprint or "Сертификат ещё не создан")

        refresh()
        content.connect("map", refresh)
        self._refresh = refresh

    def open_home(self):
        try:
            subprocess.Popen(["nautilus", "/home/desktop"])
        except OSError:
            toast("Не удалось открыть домашнюю папку")
