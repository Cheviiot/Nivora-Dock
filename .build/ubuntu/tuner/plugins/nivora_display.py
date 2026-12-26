from pathlib import Path

from nivora_ui import (
    Adw, Gio, GLib, Gtk, Tuner, _KEEPALIVE, choice, group, page, switch,
)
from nivora_util import load_wallpapers

DEFAULT_LIGHT = Path("/usr/share/backgrounds/gnome/adwaita-l.jxl")
DEFAULT_DARK = Path("/usr/share/backgrounds/gnome/adwaita-d.jxl")
CUSTOM_LABEL = "Выбрать изображение…"


def wallpaper_entries():
    entries = load_wallpapers()
    for entry in entries:
        if entry["name"] == "Default Background":
            entry["name"] = "Адвайта (по умолчанию)"
    if not entries and DEFAULT_LIGHT.is_file() and DEFAULT_DARK.is_file():
        entries = [{"name": "Адвайта (по умолчанию)", "light": DEFAULT_LIGHT.as_uri(),
                    "dark": DEFAULT_DARK.as_uri()}]
    return entries


class Display(Tuner.Addin):
    def do_activate(self):
        content = page(self, "display", "Экран и оформление", "video-display-symbolic", 10)
        screen = group(content, "Экран",
                       "Размер рабочего стола задаёт окно браузера или клиент RDP.")

        resolution = Adw.ActionRow(title="Разрешение")
        screen.add(resolution)
        self._watch_resolution(resolution)
        self._scaling_row(screen)
        switch(screen, "Анимации", "org.gnome.desktop.interface", "enable-animations")

        style = group(content, "Оформление")
        interface = "org.gnome.desktop.interface"
        choice(style, "Стиль", interface, "color-scheme",
               {"Системный": "default", "Светлый": "prefer-light", "Тёмный": "prefer-dark"})
        choice(style, "Акцент", interface, "accent-color",
               {"Синий": "blue", "Бирюзовый": "teal", "Зелёный": "green", "Жёлтый": "yellow",
                "Оранжевый": "orange", "Красный": "red", "Розовый": "pink",
                "Фиолетовый": "purple", "Серый": "slate", "Коричневый": "brown"})
        self._wallpaper_row(style)

    def _watch_resolution(self, row):
        def update():
            native = row.get_native()
            if native is None:
                return True
            surface = native.get_surface()
            if surface is None:
                return True
            display = surface.get_display()
            monitor = display.get_monitor_at_surface(surface) if display else None
            if monitor is not None:
                geometry = monitor.get_geometry()
                row.set_subtitle(f"{geometry.width} × {geometry.height}")
            return True

        source = {"id": 0}

        def start(*_):
            if not source["id"]:
                update()
                source["id"] = GLib.timeout_add_seconds(2, update)

        def stop(*_):
            if source["id"]:
                GLib.source_remove(source["id"])
                source["id"] = 0

        row.connect("map", start)
        row.connect("unmap", stop)

    def _scaling_row(self, section):
        settings = Gio.Settings.new("org.gnome.desktop.interface")
        row = Adw.SpinRow.new_with_range(85, 200, 5)
        row.set_digits(0)
        row.set_title("Масштаб интерфейса, %")
        row.set_subtitle("Размер текста и элементов GNOME")
        guard = False

        def sync(*_):
            nonlocal guard
            guard = True
            row.set_value(round(settings.get_double("text-scaling-factor") * 100))
            guard = False

        def apply(*_):
            if guard:
                return
            value = round(row.get_value()) / 100
            if abs(value - settings.get_double("text-scaling-factor")) > 1e-6:
                settings.set_double("text-scaling-factor", value)

        sync()
        row.connect("notify::value", apply)
        settings.connect("changed::text-scaling-factor", sync)
        _KEEPALIVE.append((settings, sync, apply))
        section.add(row)

    def _wallpaper_row(self, section):
        background = Gio.Settings.new("org.gnome.desktop.background")
        entries = wallpaper_entries()
        custom = {"item": None}
        guard = False
        row = Adw.ComboRow(title="Обои")

        def current_picture():
            return background.get_string("picture-uri")

        def rebuild_model():
            nonlocal guard
            labels = [entry["name"] for entry in entries]
            if custom["item"] is not None:
                labels.append(custom["item"]["name"])
            labels.append(CUSTOM_LABEL)
            guard = True
            row.set_model(Gtk.StringList.new(labels))
            guard = False
            return labels

        def sync(*_):
            nonlocal guard
            light = current_picture()
            index = next((i for i, entry in enumerate(entries) if entry["light"] == light), None)
            if index is None:
                custom["item"] = {"name": "Своё изображение", "light": light,
                                  "dark": background.get_string("picture-uri-dark")}
            else:
                custom["item"] = None
            rebuild_model()
            if index is None:
                index = len(entries)
            guard = True
            row.set_selected(index)
            guard = False

        def choose_image():
            dialog = Gtk.FileDialog(title="Выберите изображение")
            images = Gtk.FileFilter()
            images.add_mime_type("image/*")
            dialog.set_default_filter(images)

            def selected(source, result):
                try:
                    image = source.open_finish(result)
                except GLib.Error:
                    sync()
                    return
                uri = image.get_uri()
                for key in ("picture-uri", "picture-uri-dark"):
                    background.set_string(key, uri)
                sync()

            dialog.open(row.get_root(), None, selected)

        def apply(*_):
            if guard:
                return
            index = row.get_selected()
            if index == len(entries) + (1 if custom["item"] is not None else 0):
                choose_image()
                return
            all_entries = list(entries) + ([custom["item"]] if custom["item"] is not None else [])
            if 0 <= index < len(all_entries):
                entry = all_entries[index]
                if background.get_string("picture-uri") != entry["light"]:
                    background.set_string("picture-uri", entry["light"])
                if background.get_string("picture-uri-dark") != entry["dark"]:
                    background.set_string("picture-uri-dark", entry["dark"])

        rebuild_model()
        sync()
        row.connect("notify::selected", apply)
        background.connect("changed::picture-uri", sync)
        background.connect("changed::picture-uri-dark", sync)
        _KEEPALIVE.append((background, sync, apply))
        section.add(row)
