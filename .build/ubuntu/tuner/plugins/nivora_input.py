from nivora_ui import GObject, Tuner, choice, group, page, switch


class Input(Tuner.Addin):
    def do_activate(self):
        content = page(self, "input", "Клавиатура и мышь", "input-keyboard-symbolic", 20)
        keyboard = group(content, "Клавиатура")
        us, ru = ("xkb", "us"), ("xkb", "ru")
        choice(keyboard, "Раскладки", "org.gnome.desktop.input-sources", "sources",
               {"EN · RU": [us, ru], "RU · EN": [ru, us], "EN": [us], "RU": [ru]},
               "Переключение по Super + Пробел")
        schema = "org.gnome.desktop.peripherals.keyboard"
        repeat = switch(keyboard, "Автоповтор", schema, "repeat")
        delay = choice(keyboard, "Задержка повтора", schema, "delay",
                       {f"{ms} мс": ms for ms in (200, 300, 400, 500, 750, 1000)})
        repeat.bind_property("active", delay, "sensitive", GObject.BindingFlags.SYNC_CREATE)
        mouse = group(content, "Мышь")
        schema = "org.gnome.desktop.peripherals.mouse"
        switch(mouse, "Основная кнопка справа", schema, "left-handed")
        switch(mouse, "Естественная прокрутка", schema, "natural-scroll")
        choice(mouse, "Размер указателя", "org.gnome.desktop.interface", "cursor-size",
               {str(size): size for size in (24, 32, 48, 64, 96)})
