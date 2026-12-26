from pathlib import Path

from nivora_ui import (
    Adw, GLib, Gtk, Tuner, action, group, page, switch, toast,
)


def clear_recent_files():
    removed = False
    manager = getattr(Gtk, "RecentManager", None)
    if manager is not None:
        try:
            removed = manager.get_default().purge_items() > 0
        except (AttributeError, TypeError):
            removed = False
    recent = Path(GLib.get_user_data_dir()) / "recently-used.xbel"
    if recent.is_file():
        try:
            recent.unlink()
            removed = True
        except OSError:
            pass
    toast("История файлов очищена" if removed else "История файлов уже пуста")


class Session(Tuner.Addin):
    def do_activate(self):
        content = page(self, "session", "Рабочий стол",
                       "preferences-desktop-multitasking-symbolic", 30)
        panel = group(content, "Верхняя панель")
        interface = "org.gnome.desktop.interface"
        switch(panel, "День недели", interface, "clock-show-weekday")
        switch(panel, "Дата", interface, "clock-show-date")
        switch(panel, "Секунды", interface, "clock-show-seconds")
        switch(panel, "Обзор при запуске", "org.gnome.shell", "start-in-overview",
               "Открывать список окон вместо рабочего стола")

        windows = group(content, "Окна")
        switch(windows, "Динамические рабочие места", "org.gnome.mutter", "dynamic-workspaces")
        switch(windows, "Прилипание окон к краям", "org.gnome.mutter", "edge-tiling")

        feedback = group(content, "Уведомления и история")
        switch(feedback, "Баннеры", "org.gnome.desktop.notifications", "show-banners")
        switch(feedback, "Запоминать недавние файлы",
               "org.gnome.desktop.privacy", "remember-recent-files")
        action(feedback, "Очистить историю файлов", "Удалить список недавних документов",
               "edit-clear-all-symbolic", clear_recent_files)

        access = group(content, "Специальные возможности")
        switch(access, "Высокая контрастность",
               "org.gnome.desktop.a11y.interface", "high-contrast")
        switch(access, "Экранная клавиатура",
               "org.gnome.desktop.a11y.applications", "screen-keyboard-enabled")
        switch(access, "Мигание текстового курсора", interface, "cursor-blink")
        switch(access, "Всегда показывать полосы прокрутки", interface,
               "overlay-scrolling", inverted=True)
