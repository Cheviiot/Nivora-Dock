from nivora_ui import Adw, Gio, GLib, Gtk, Tuner, choice, group, page, switch


class Display(Tuner.Addin):
    def do_activate(self):
        content = page(self, "display", "Экран и оформление", "video-display-symbolic", 10)
        screen = group(content, "Экран")
        resolution = Adw.ActionRow(title="Разрешение", subtitle="Задаётся размером окна или клиентом RDP")
        screen.add(resolution)

        def on_map(widget):
            surface = widget.get_native().get_surface()
            monitor = surface.get_display().get_monitor_at_surface(surface)
            if monitor:
                def update(*_):
                    rect = monitor.get_geometry()
                    resolution.set_title(f"Разрешение · {rect.width} × {rect.height}")
                update()
                monitor.connect("notify::geometry", update)

        resolution.connect("map", on_map)
        interface = "org.gnome.desktop.interface"
        choice(screen, "Размер текста", interface, "text-scaling-factor",
               {f"{n} %": n / 100 for n in (85, 100, 110, 125, 150, 175, 200)})
        switch(screen, "Анимации", interface, "enable-animations")
        style = group(content, "Оформление")
        choice(style, "Стиль", interface, "color-scheme",
               {"Системный": "default", "Светлый": "prefer-light", "Тёмный": "prefer-dark"})
        choice(style, "Акцент", interface, "accent-color",
               {"Синий": "blue", "Бирюзовый": "teal", "Зелёный": "green", "Жёлтый": "yellow",
                "Оранжевый": "orange", "Красный": "red", "Розовый": "pink", "Фиолетовый": "purple",
                "Серый": "slate", "Коричневый": "brown"})
        background = Adw.ActionRow(title="Обои", activatable=True)
        background.add_suffix(Gtk.Image(icon_name="folder-open-symbolic"))
        style.add(background)
        background.connect("activated", self.choose_image)

    def choose_image(self, row):
        dialog = Gtk.FileDialog(title="Выберите изображение")
        images = Gtk.FileFilter()
        images.add_mime_type("image/*")
        dialog.set_default_filter(images)

        def selected(source, result):
            try:
                image = source.open_finish(result)
            except GLib.Error:
                return
            settings = Gio.Settings.new("org.gnome.desktop.background")
            for key in ("picture-uri", "picture-uri-dark"):
                settings.set_string(key, image.get_uri())

        dialog.open(row.get_root(), None, selected)
