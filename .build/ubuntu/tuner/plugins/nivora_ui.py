"""Shared libadwaita controls for the Tuner extension pages."""
import gi

gi.require_version("Adw", "1")
gi.require_version("Tuner", "1")
from gi.repository import Adw, Gio, GLib, GObject, Gtk, Tuner


def page(plugin, name, title, icon, priority):
    content = Adw.PreferencesPage()
    plugin.add_page(Tuner.Page(id=name, title=title, priority=priority,
                               icon_name=icon, content=content))
    return content


def group(content, title):
    section = Adw.PreferencesGroup(title=title)
    content.add(section)
    return section


def switch(section, title, schema, key):
    row = Adw.SwitchRow(title=title)
    Gio.Settings.new(schema).bind(key, row, "active", Gio.SettingsBindFlags.DEFAULT)
    section.add(row)
    return row


def choice(section, title, schema, key, options, subtitle=None):
    settings = Gio.Settings.new(schema)
    current = settings.get_value(key)
    if current.unpack() not in options.values():
        options = {**options, "Текущее значение": current.unpack()}
    values = list(options.values())
    row = Adw.ComboRow(title=title, model=Gtk.StringList.new(list(options)))
    if subtitle:
        row.set_subtitle(subtitle)

    def refresh(*_):
        value = settings.get_value(key).unpack()
        row.set_selected(values.index(value) if value in values else Gtk.INVALID_LIST_POSITION)

    def apply(*_):
        index = row.get_selected()
        if index < len(values):
            value = GLib.Variant(current.get_type_string(), values[index])
            if not value.equal(settings.get_value(key)):
                settings.set_value(key, value)

    refresh()
    row.connect("notify::selected", apply)
    settings.connect("changed::" + key, refresh)
    section.add(row)
    return row
