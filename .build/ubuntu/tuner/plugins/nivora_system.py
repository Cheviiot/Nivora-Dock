import os
from pathlib import Path
import subprocess

from nivora_ui import Adw, GLib, Gtk, Tuner, choice, group, page, switch


def audio(*args):
    return subprocess.run(["wpctl", *args], capture_output=True, text=True, check=True,
                          env=dict(os.environ, LC_ALL="C"), timeout=2).stdout


class System(Tuner.Addin):
    def do_activate(self):
        content = page(self, "system", "Язык и звук", "preferences-desktop-locale-symbolic", 40)
        region = group(content, "Язык и время")
        path = Path(GLib.get_user_config_dir()) / "nivora" / "locale"
        languages = ("ru_RU.UTF-8", "en_US.UTF-8")
        current = path.read_text().strip() if path.is_file() else os.environ.get("LANG")
        language = Adw.ComboRow(title="Язык GNOME", subtitle="После перезапуска Ubuntu",
                                model=Gtk.StringList.new(["Русский", "English"]),
                                selected=int(current == languages[1]))

        def select(row, _):
            try:
                path.parent.mkdir(parents=True, exist_ok=True)
                GLib.file_set_contents(str(path), languages[row.get_selected()].encode())
            except (OSError, GLib.Error):
                row.set_subtitle("Не удалось сохранить язык")

        language.connect("notify::selected", select)
        region.add(language)
        choice(region, "Формат времени", "org.gnome.desktop.interface", "clock-format",
               {"24 часа": "24h", "12 часов": "12h"})
        sound = group(content, "Звук")
        sink = "@DEFAULT_AUDIO_SINK@"
        volume = Adw.SpinRow.new_with_range(0, 100, 5)
        volume.set_title("Громкость, %")
        sound.add(volume)

        def refresh(row):
            try:
                state = audio("get-volume", sink)
                row.set_value(round(float(state.split()[1]) * 100))
                row.set_sensitive(True)
                row.set_subtitle("Звук выключен" if "[MUTED]" in state else "")
            except (OSError, subprocess.SubprocessError, ValueError, IndexError):
                row.set_sensitive(False)
                row.set_subtitle("Выход недоступен")

        def change(row, _):
            try:
                audio("set-volume", sink, f"{int(row.get_value())}%")
            except (OSError, subprocess.SubprocessError):
                row.set_subtitle("Не удалось изменить громкость")

        def mapped(row):
            with row.handler_block(handler):
                refresh(row)

        handler = volume.connect("notify::value", change)
        volume.connect("map", mapped)
        switch(sound, "Системные звуки", "org.gnome.desktop.sound", "event-sounds")
