from pathlib import Path
import os
import subprocess

from nivora_ui import (
    Adw, GLib, Gtk, Tuner, _KEEPALIVE, choice, group, page, switch, toast,
)
from nivora_util import parse_wpctl_sinks, parse_wpctl_volume

ZONES = [
    ("Калининград (UTC+2)", "Europe/Kaliningrad"),
    ("Москва (UTC+3)", "Europe/Moscow"),
    ("Самара (UTC+4)", "Europe/Samara"),
    ("Екатеринбург (UTC+5)", "Asia/Yekaterinburg"),
    ("Омск (UTC+6)", "Asia/Omsk"),
    ("Новосибирск (UTC+7)", "Asia/Novosibirsk"),
    ("Красноярск (UTC+8)", "Asia/Krasnoyarsk"),
    ("Иркутск (UTC+9)", "Asia/Irkutsk"),
    ("Якутск (UTC+9)", "Asia/Yakutsk"),
    ("Владивосток (UTC+10)", "Asia/Vladivostok"),
    ("Магадан (UTC+11)", "Asia/Magadan"),
    ("Камчатка (UTC+12)", "Asia/Kamchatka"),
    ("UTC", "UTC"),
]


def wpctl(*args):
    return subprocess.run(["wpctl", *args], capture_output=True, text=True, check=True,
                          env=dict(os.environ, LC_ALL="C"), timeout=2).stdout


def normalize_timezone(value):
    value = (value or "").strip()
    if value in ("Etc/UTC", "Etc/GMT", "GMT", "UTC", "Etc/UCT"):
        return "UTC"
    return value


def current_timezone():
    config = Path(GLib.get_user_config_dir()) / "nivora" / "timezone"
    try:
        value = normalize_timezone(config.read_text(encoding="utf-8"))
        if value:
            return value
    except OSError:
        pass
    for location in (Path("/etc/timezone"),):
        try:
            value = normalize_timezone(location.read_text(encoding="utf-8"))
            if value:
                return value
        except OSError:
            pass
    try:
        target = Path("/etc/localtime").resolve()
        return normalize_timezone(
            str(target.relative_to(Path("/usr/share/zoneinfo").resolve())))
    except (OSError, ValueError):
        return "UTC"


def apply_timezone(zone):
    base = Path("/usr/share/zoneinfo").resolve()
    target = (base / zone).resolve()
    try:
        target.relative_to(base)
    except ValueError:
        return False
    if not target.is_file():
        return False
    try:
        subprocess.run(["sudo", "-n", "ln", "-sf", str(target), "/etc/localtime"],
                       check=True, capture_output=True, timeout=5)
        subprocess.run(["sudo", "-n", "tee", "/etc/timezone"], input=zone + "\n",
                       text=True, check=True, capture_output=True, timeout=5)
        config = Path(GLib.get_user_config_dir()) / "nivora" / "timezone"
        config.parent.mkdir(parents=True, exist_ok=True)
        config.write_text(zone + "\n", encoding="utf-8")
        return True
    except (OSError, subprocess.SubprocessError):
        return False


class System(Tuner.Addin):
    def do_activate(self):
        content = page(self, "system", "Язык и звук", "preferences-desktop-locale-symbolic", 40)
        self._language_group(content)
        self._sound_group(content)

    def _language_group(self, content):
        region = group(content, "Язык и время")
        path = Path(GLib.get_user_config_dir()) / "nivora" / "locale"
        languages = ("ru_RU.UTF-8", "en_US.UTF-8")
        current = path.read_text().strip() if path.is_file() else os.environ.get("LANG")
        language = Adw.ComboRow(title="Язык GNOME", subtitle="После перезапуска Ubuntu",
                                model=Gtk.StringList.new(["Русский", "English"]),
                                selected=int(current == languages[1]))
        guard = False

        def select(row, _):
            nonlocal guard
            if guard:
                return
            try:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(languages[row.get_selected()], encoding="utf-8")
                toast("Язык изменится после перезапуска Ubuntu")
            except OSError:
                row.set_subtitle("Не удалось сохранить язык")

        language.connect("notify::selected", select)
        region.add(language)
        choice(region, "Формат времени", "org.gnome.desktop.interface", "clock-format",
               {"24 часа": "24h", "12 часов": "12h"})

        zone = current_timezone()
        zones = list(ZONES)
        if all(item[1] != zone for item in zones):
            zones.insert(0, ("Текущее значение", zone))
        labels = [label for label, _ in zones]
        timezone = Adw.ComboRow(title="Часовой пояс", subtitle="Для часов и приложений",
                                model=Gtk.StringList.new(labels))
        selected = next(i for i, (_, name) in enumerate(zones) if name == zone)
        guard = False

        def show_zone(index):
            nonlocal guard
            guard = True
            timezone.set_selected(index)
            guard = False

        show_zone(selected)

        def change_zone(row, _):
            if guard:
                return
            index = row.get_selected()
            if not 0 <= index < len(zones):
                return
            chosen = zones[index][1]
            if chosen == current_timezone():
                return
            if apply_timezone(chosen):
                toast("Часовой пояс изменён")
            else:
                toast("Не удалось изменить часовой пояс")
                index = next((i for i, (_, name) in enumerate(zones)
                              if name == current_timezone()), 0)
                show_zone(index)

        timezone.connect("notify::selected", change_zone)
        region.add(timezone)

    def _sound_group(self, content):
        sound = group(content, "Звук")
        sink = "@DEFAULT_AUDIO_SINK@"
        state = {"sinks": [], "guard": False}

        volume = Adw.SpinRow.new_with_range(0, 100, 5)
        volume.set_digits(0)
        volume.set_title("Громкость, %")
        sound.add(volume)
        mute = Adw.SwitchRow(title="Без звука")
        sound.add(mute)
        output = Adw.ComboRow(title="Устройство вывода")
        sound.add(output)

        def set_enabled(enabled):
            volume.set_sensitive(enabled)
            mute.set_sensitive(enabled)
            output.set_sensitive(enabled)

        def refresh_volume():
            try:
                parsed = parse_wpctl_volume(wpctl("get-volume", sink))
            except (OSError, subprocess.SubprocessError):
                parsed = None
            state["guard"] = True
            if parsed is None:
                set_enabled(False)
                volume.set_subtitle("Звуковой вывод недоступен")
            else:
                level, muted = parsed
                volume.set_sensitive(True)
                mute.set_sensitive(True)
                output.set_sensitive(bool(state["sinks"]))
                volume.set_subtitle("")
                volume.set_value(level)
                mute.set_active(muted)
            state["guard"] = False

        def refresh_outputs():
            try:
                sinks = parse_wpctl_sinks(wpctl("status"))
            except (OSError, subprocess.SubprocessError):
                sinks = []
            state["sinks"] = sinks
            labels = [item["name"] for item in sinks] or ["Нет устройств"]
            state["guard"] = True
            output.set_model(Gtk.StringList.new(labels))
            default = next((i for i, item in enumerate(sinks) if item["default"]), None)
            if default is None and sinks:
                default = 0
            if default is not None:
                output.set_selected(default)
            output.set_sensitive(bool(sinks))
            state["guard"] = False

        def refresh(*_):
            refresh_outputs()
            refresh_volume()

        def change_volume(row, _):
            if state["guard"]:
                return
            try:
                wpctl("set-volume", sink, f"{int(row.get_value())}%")
            except (OSError, subprocess.SubprocessError):
                row.set_subtitle("Не удалось изменить громкость")
                refresh_volume()

        def change_mute(row, _):
            if state["guard"]:
                return
            try:
                wpctl("set-mute", sink, "1" if row.get_active() else "0")
            except (OSError, subprocess.SubprocessError):
                row.set_subtitle("Не удалось изменить звук")
                refresh_volume()

        def change_output(row, _):
            if state["guard"]:
                return
            index = row.get_selected()
            if 0 <= index < len(state["sinks"]):
                try:
                    wpctl("set-default", str(state["sinks"][index]["id"]))
                    refresh_volume()
                except (OSError, subprocess.SubprocessError):
                    toast("Не удалось выбрать устройство вывода")

        volume.connect("notify::value", change_volume)
        mute.connect("notify::active", change_mute)
        output.connect("notify::selected", change_output)
        volume.connect("map", refresh)
        _KEEPALIVE.append((refresh, change_volume, change_mute, change_output))
        switch(sound, "Системные звуки", "org.gnome.desktop.sound", "event-sounds")
