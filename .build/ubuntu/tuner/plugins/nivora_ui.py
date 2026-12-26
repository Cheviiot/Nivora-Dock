"""Shared libadwaita controls for the Tuner extension pages."""
import gi

gi.require_version("Adw", "1")
gi.require_version("Tuner", "1")
from gi.repository import Adw, Gio, GLib, GObject, Gtk, Tuner

# Keep GSettings objects and their closures alive while the page exists.
_KEEPALIVE = []


def toast(text):
    """Show feedback through Tuner when available."""
    try:
        Tuner.toast(text)
    except (AttributeError, TypeError):
        pass


def schema_has(schema, key):
    source = Gio.SettingsSchemaSource.get_default()
    if source is None:
        return False
    found = source.lookup(schema, True)
    return bool(found and found.has_key(key))


def page(plugin, name, title, icon, priority, description=None):
    content = Adw.PreferencesPage()
    properties = dict(id=name, title=title, priority=priority,
                      icon_name=icon, content=content)
    if description:
        properties["description"] = description
    plugin.add_page(Tuner.Page(**properties))
    return content


def group(content, title, description=None):
    section = Adw.PreferencesGroup(title=title)
    if description:
        section.set_description(description)
    content.add(section)
    return section


def switch(section, title, schema, key, subtitle=None, inverted=False):
    if not schema_has(schema, key):
        return None
    settings = Gio.Settings.new(schema)
    row = Adw.SwitchRow(title=title)
    if subtitle:
        row.set_subtitle(subtitle)
    flags = Gio.SettingsBindFlags.DEFAULT
    if inverted:
        flags |= Gio.SettingsBindFlags.INVERT_BOOLEAN
    settings.bind(key, row, "active", flags)
    _KEEPALIVE.append(settings)
    section.add(row)
    return row


def _variant_matches(value, candidates):
    for index, candidate in enumerate(candidates):
        if candidate.equal(value):
            return index
    return None


def choice(section, title, schema, key, options, subtitle=None):
    if not schema_has(schema, key):
        return None
    settings = Gio.Settings.new(schema)
    current = settings.get_value(key)
    type_string = current.get_type_string()
    candidates = {}
    for label, value in options.items():
        candidates[label] = GLib.Variant(type_string, value)
    if _variant_matches(current, list(candidates.values())) is None:
        candidates = {**candidates, "Текущее значение": current}
    labels = list(candidates)
    values = list(candidates.values())
    row = Adw.ComboRow(title=title, model=Gtk.StringList.new(labels))
    if subtitle:
        row.set_subtitle(subtitle)
    guard = False

    def refresh(*_):
        nonlocal guard
        index = _variant_matches(settings.get_value(key), values)
        guard = True
        row.set_selected(index if index is not None else Gtk.INVALID_LIST_POSITION)
        guard = False

    def apply(*_):
        if guard:
            return
        index = row.get_selected()
        if 0 <= index < len(values):
            value = values[index]
            if not value.equal(settings.get_value(key)):
                settings.set_value(key, value)

    refresh()
    row.connect("notify::selected", apply)
    settings.connect("changed::" + key, refresh)
    _KEEPALIVE.append((settings, refresh, apply))
    section.add(row)
    return row


def action(section, title, subtitle=None, icon=None, callback=None):
    row = Adw.ActionRow(title=title, activatable=True)
    if subtitle:
        row.set_subtitle(subtitle)
    if icon:
        row.add_suffix(Gtk.Image(icon_name=icon))
    if callback is not None:
        row.connect("activated", lambda *_: callback())
    section.add(row)
    return row


def value_row(section, title, value="—", selectable=True, lines=2):
    row = Adw.ActionRow(title=title, subtitle=value)
    if selectable:
        row.set_subtitle_selectable(True)
    if hasattr(row, "set_subtitle_lines"):
        row.set_subtitle_lines(lines)
    section.add(row)
    return row
