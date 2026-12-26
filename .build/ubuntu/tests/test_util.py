from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tuner" / "plugins"))

import nivora_util


WPCTL_STATUS = """
PipeWire 'pipewire-0' [1.4.9]
 └─ Clients:
        32. wireplumber
        34. gnome-shell

Audio
 ├─ Devices:
 │      45. Built-in Audio Analog Stereo        [vol: 0.50]
 │
 ├─ Sinks:
 │  *   46. Built-in Audio Analog Stereo        [vol: 0.50]
 │      52. RDP Audio Output                    [vol: 0.80]
 │
 ├─ Sources:
 │      47. Built-in Audio Microphone
 │
 └─ Clients:
        33. WirePlumber
"""

WALLPAPER_XML = """<?xml version="1.0" encoding="UTF-8"?>
<wallpapers>
  <wallpaper deleted="false">
    <name>Adwaita</name>
    <name xml:lang="ru">Адвайта</name>
    <filename>/usr/share/backgrounds/gnome/adwaita-l.jxl</filename>
    <filename-dark>/usr/share/backgrounds/gnome/adwaita-d.jxl</filename-dark>
  </wallpaper>
  <wallpaper deleted="false">
    <name>Sea</name>
    <filename>sea.jpg</filename>
  </wallpaper>
</wallpapers>
"""


class Parsers(unittest.TestCase):
    def test_os_release(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "os-release"
            path.write_text('NAME="Ubuntu"\nVERSION_ID="26.10"\nPRETTY_NAME="Ubuntu 26.10"\n')
            values = nivora_util.read_os_release(path)
            self.assertEqual(values["VERSION_ID"], "26.10")
            self.assertEqual(values["PRETTY_NAME"], "Ubuntu 26.10")

    def test_meminfo(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "meminfo"
            path.write_text("MemTotal:       16384 kB\nMemAvailable:    8192 kB\nHugePages: 0\n")
            values = nivora_util.read_meminfo(path)
            self.assertEqual(values["MemTotal"], 16384 * 1024)
            self.assertEqual(values["MemAvailable"], 8192 * 1024)

    def test_format(self):
        self.assertEqual(nivora_util.format_bytes(512), "512 Б")
        self.assertEqual(nivora_util.format_bytes(1536), "1,5 КБ")
        self.assertEqual(nivora_util.format_bytes(2 * 1024 ** 3), "2 ГБ")
        self.assertEqual(nivora_util.format_bytes(None), "—")
        self.assertEqual(nivora_util.format_uptime(42), "0 мин")
        self.assertEqual(nivora_util.format_uptime(3700), "1 ч 1 мин")
        self.assertEqual(nivora_util.format_uptime(90000), "1 д 1 ч")
        self.assertEqual(nivora_util.format_cores(1), "1 ядро")
        self.assertEqual(nivora_util.format_cores(4), "4 ядра")
        self.assertEqual(nivora_util.format_cores(16), "16 ядер")
        self.assertEqual(nivora_util.format_cores(11), "11 ядер")
        self.assertEqual(nivora_util.format_cores(21), "21 ядро")

    def test_wpctl_parsers(self):
        sinks = nivora_util.parse_wpctl_sinks(WPCTL_STATUS)
        self.assertEqual([item["id"] for item in sinks], [46, 52])
        self.assertTrue(sinks[0]["default"])
        self.assertFalse(sinks[1]["default"])
        self.assertEqual(sinks[0]["name"], "Built-in Audio Analog Stereo")
        self.assertEqual(nivora_util.parse_wpctl_sinks(""), [])
        self.assertEqual(nivora_util.parse_wpctl_volume("Volume: 0.50\n"), (50, False))
        self.assertEqual(nivora_util.parse_wpctl_volume("Volume: 0.80 [MUTED]\n"), (80, True))
        self.assertIsNone(nivora_util.parse_wpctl_volume("garbage"))

    def test_wallpapers(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            definitions = root / "backgrounds"
            definitions.mkdir()
            (definitions / "sea.jpg").write_bytes(b"x")
            (definitions / "gnome.xml").write_text(WALLPAPER_XML)
            (root / "adwaita-l.jxl").write_bytes(b"x")
            (root / "adwaita-d.jxl").write_bytes(b"x")
            xml = WALLPAPER_XML.replace(
                "/usr/share/backgrounds/gnome/", str(root) + "/")
            (definitions / "gnome.xml").write_text(xml)
            items = nivora_util.load_wallpapers(definitions)
            self.assertEqual([item["name"] for item in items], ["Адвайта", "Sea"])
            self.assertTrue(items[0]["light"].endswith("adwaita-l.jxl"))
            self.assertTrue(items[0]["dark"].endswith("adwaita-d.jxl"))
            self.assertEqual(items[1]["dark"], items[1]["light"])

    def test_fingerprint_missing(self):
        self.assertIsNone(nivora_util.certificate_fingerprint("/nonexistent/tls.crt"))


if __name__ == "__main__":
    unittest.main()
