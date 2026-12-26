"""Adapt upstream TunerTweaks 0.5.7 pages for the Nivora Ubuntu container.

Remove settings that are duplicated by Nivora pages or that no longer exist in
GNOME 51 (org.gnome.mutter experimental-features was removed upstream).
Fail closed if the pinned source changes.
"""
from pathlib import Path


def replace_once(path, old, new):
    source = Path(path)
    text = source.read_text()
    if text.count(old) != 1:
        raise SystemExit(f"Unexpected TunerTweaks source in {path}")
    source.write_text(text.replace(old, new))


STYLES_GROUP = """    Tuner.Group {
        id: "styles";

        Tuner.Switch {
            title: _("Light Style");
            subtitle: _("Use a light appearance for the shell and supported apps");
            id: "light-style";

            binding: Tuner.Setting {
                schema-id: "org.gnome.desktop.interface";
                schema-key: "color-scheme";

                transform: Tuner.ValueTransform {
                    value: "prefer-light";
                };
            };
        }
    }

"""

EXPERIMENTAL_GROUP = """    Tuner.Group {
        title: _("Additional Features");
        id: "additional-features";

        Tuner.Switch {
            title: _("Variable Refresh Rate Options");
            subtitle: _("These options will appear in the Settings app.");
            id: "vrr";

            binding: Tuner.Setting {
                schema-id: "org.gnome.mutter";
                schema-key: "experimental-features";

                transform: Tuner.FlagsTransform {
                    value: "variable-refresh-rate";
                };
            };
        }

        Tuner.Switch {
            title: _("Fractional Scaling Options");
            subtitle: _("These options will appear in the Settings app.");
            id: "fractional-scaling";

            binding: Tuner.Setting {
                schema-id: "org.gnome.mutter";
                schema-key: "experimental-features";

                transform: Tuner.FlagsTransform {
                    value: "scale-monitor-framebuffer";
                };
            };
        }
    }

"""

XWAYLAND_SWITCHES = """        Tuner.Switch {
            title: _("Autoclose Xwayland");
            id: "autoclose-xwayland";

            binding: Tuner.Setting {
                schema-id: "org.gnome.mutter";
                schema-key: "experimental-features";

                transform: Tuner.FlagsTransform {
                    value: "autoclose-xwayland";
                };
            };
        }

        Tuner.Switch {
            title: _("Xwayland Native Scaling");
            id: "xwayland-native-scaling";

            binding: Tuner.Setting {
                schema-id: "org.gnome.mutter";
                schema-key: "experimental-features";

                transform: Tuner.FlagsTransform {
                    value: "xwayland-native-scaling";
                };
            };
        }

"""

replace_once("data/ui/appearance-page.blp", STYLES_GROUP, "")
replace_once("data/ui/shell-compositor-page.blp", EXPERIMENTAL_GROUP, "")
replace_once("data/ui/shell-compositor-page.blp", XWAYLAND_SWITCHES, "")
