from nivora_ui import Tuner, choice, group, page, switch


class Session(Tuner.Addin):
    def do_activate(self):
        content = page(self, "session", "Рабочий стол", "preferences-desktop-multitasking-symbolic", 30)
        windows = group(content, "Окна")
        choice(windows, "Кнопки заголовка", "org.gnome.desktop.wm.preferences", "button-layout",
               {"По умолчанию": "appmenu:close", "Закрыть": ":close", "Справа": ":minimize,maximize,close",
                "Слева": "close,maximize,minimize:"})
        switch(windows, "Динамические рабочие места", "org.gnome.mutter", "dynamic-workspaces")
        switch(windows, "День недели на панели", "org.gnome.desktop.interface", "clock-show-weekday")
        feedback = group(content, "Уведомления и история")
        switch(feedback, "Баннеры", "org.gnome.desktop.notifications", "show-banners")
        switch(feedback, "Запоминать недавние файлы", "org.gnome.desktop.privacy", "remember-recent-files")
        access = group(content, "Специальные возможности")
        switch(access, "Высокая контрастность", "org.gnome.desktop.a11y.interface", "high-contrast")
        switch(access, "Экранная клавиатура", "org.gnome.desktop.a11y.applications", "screen-keyboard-enabled")
