"""Pure helpers shared by the Nivora Tuner plugins.

This module deliberately has no GI imports so the host test suite can cover the
parsers and formatters without an Ubuntu desktop session.
"""
from pathlib import Path
import hashlib
import re
import ssl
import xml.etree.ElementTree as ET

XML_LANG = "{http://www.w3.org/XML/1998/namespace}lang"


def read_os_release(path=Path("/etc/os-release")):
    """Return the shell-style key/value pairs of os-release."""
    values = {}
    try:
        lines = Path(path).read_text(encoding="utf-8").splitlines()
    except OSError:
        return values
    for line in lines:
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, _, value = line.partition("=")
        value = value.strip()
        if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        values[key.strip()] = value
    return values


def read_meminfo(path=Path("/proc/meminfo")):
    """Return /proc/meminfo values converted to bytes."""
    values = {}
    try:
        lines = Path(path).read_text(encoding="utf-8").splitlines()
    except OSError:
        return values
    for line in lines:
        key, separator, rest = line.partition(":")
        if not separator:
            continue
        parts = rest.split()
        if not parts or not parts[0].isdigit():
            continue
        number = int(parts[0])
        if len(parts) > 1 and parts[1].lower() == "kb":
            number *= 1024
        values[key.strip()] = number
    return values


def format_bytes(size, precision=1):
    """Format a byte count for the Russian UI."""
    if size is None:
        return "—"
    value = float(max(0, size))
    units = ("Б", "КБ", "МБ", "ГБ", "ТБ")
    index = 0
    while value >= 1024 and index < len(units) - 1:
        value /= 1024
        index += 1
    if index == 0:
        return f"{int(value)} {units[0]}"
    text = f"{value:.{precision}f}".rstrip("0").rstrip(".")
    return f"{text.replace('.', ',')} {units[index]}"


def format_cores(count):
    """Format a CPU thread count with Russian plural forms."""
    try:
        number = int(count)
    except (TypeError, ValueError):
        return "—"
    if number % 10 == 1 and number % 100 != 11:
        word = "ядро"
    elif 2 <= number % 10 <= 4 and not 12 <= number % 100 <= 14:
        word = "ядра"
    else:
        word = "ядер"
    return f"{number} {word}"


def format_uptime(seconds):
    """Format seconds as a compact Russian duration."""
    try:
        total = max(0, int(float(seconds)))
    except (TypeError, ValueError):
        return "—"
    days, rest = divmod(total, 86400)
    hours, rest = divmod(rest, 3600)
    minutes = rest // 60
    if days:
        return f"{days} д {hours} ч"
    if hours:
        return f"{hours} ч {minutes} мин"
    return f"{minutes} мин"


def certificate_fingerprint(path):
    """Return the SHA-256 fingerprint of a PEM certificate, or None."""
    try:
        pem = Path(path).read_text(encoding="ascii")
        der = ssl.PEM_cert_to_DER_cert(pem)
    except (OSError, ValueError, ssl.SSLError):
        return None
    digest = hashlib.sha256(der).hexdigest().upper()
    return ":".join(digest[i:i + 2] for i in range(0, len(digest), 2))


def _localized(element, tag):
    preferred = None
    fallback = None
    russian = None
    for child in element.findall(tag):
        language = child.get(XML_LANG)
        text = (child.text or "").strip()
        if not text:
            continue
        if language is None or language in ("C", "POSIX"):
            fallback = fallback or text
        elif language.lower().startswith("ru"):
            russian = russian or text
        if preferred is None:
            preferred = text
    return russian or fallback or preferred


def _background_path(filename, xml_path):
    path = Path(filename).expanduser()
    if not path.is_absolute():
        path = Path(xml_path).parent / path
    return path


def load_wallpapers(directory=Path("/usr/share/gnome-background-properties")):
    """Read the installed GNOME background definitions.

    Returns a list of dictionaries with a localized name and light/dark file
    URIs. Files that do not exist are skipped.
    """
    wallpapers = []
    seen = set()
    directory = Path(directory)
    try:
        candidates = sorted(directory.glob("*.xml"))
    except OSError:
        return wallpapers
    for xml_path in candidates:
        try:
            root = ET.parse(xml_path).getroot()
        except (OSError, ET.ParseError):
            continue
        for item in root.iter("wallpaper"):
            if item.get("deleted") == "true":
                continue
            name = _localized(item, "name")
            light = _localized(item, "filename")
            dark = _localized(item, "filename-dark") or light
            if not name or not light:
                continue
            light_path = _background_path(light, xml_path)
            dark_path = _background_path(dark, xml_path)
            if not light_path.is_file():
                continue
            if not dark_path.is_file():
                dark_path = light_path
            key = (name, light_path, dark_path)
            if key in seen:
                continue
            seen.add(key)
            wallpapers.append({
                "name": name,
                "light": light_path.as_uri(),
                "dark": dark_path.as_uri(),
            })
    return wallpapers


def parse_wpctl_sinks(text):
    """Extract output sinks from `wpctl status` output."""
    sinks = []
    in_sinks = False
    seen = set()
    for raw in (text or "").splitlines():
        clean = raw.translate(str.maketrans("", "", "│├└─")).strip()
        if not clean:
            continue
        if clean.endswith("Sinks:") and clean.split(":", 1)[0].strip() == "Sinks":
            in_sinks = True
            continue
        if not in_sinks:
            continue
        match = re.match(r"^(\*)?\s*(\d+)\.\s+(.*)$", clean)
        if not match:
            if clean.split(":", 1)[0].strip() in {
                "Sources", "Clients", "Filters", "Streams", "Devices", "Servers"
            } and clean.endswith(":"):
                break
            continue
        identifier = int(match.group(2))
        if identifier in seen:
            continue
        seen.add(identifier)
        name = match.group(3).split("[", 1)[0].strip()
        if not name:
            continue
        sinks.append({
            "id": identifier,
            "name": name,
            "default": bool(match.group(1)),
        })
    return sinks


def parse_wpctl_volume(text):
    """Return (percent, muted) from `wpctl get-volume` output."""
    match = re.search(r"Volume:\s*([0-9]+(?:\.[0-9]+)?)", text or "")
    if not match:
        return None
    try:
        percent = round(float(match.group(1)) * 100)
    except ValueError:
        return None
    return percent, "[MUTED]" in (text or "")
