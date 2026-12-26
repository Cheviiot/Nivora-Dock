"""Teach the US and Russian XKB layouts the other script's keysyms.

GNOME Remote Desktop turns RDP Unicode input into a keysym and looks up a
keycode in the currently active layout group. Stock layouts contain only one
script, so typing Cyrillic in the US group or Latin in the Russian group drops
the character. Extra symbols on otherwise unused evdev keycodes make every
printable ASCII and Russian letter resolvable in both groups. The spare
keycodes are not reachable from physical keyboards, so normal typing is
unchanged.
"""
from pathlib import Path
import sys

XKB = Path(sys.argv[1]) / "symbols" if len(sys.argv) > 1 else Path("/usr/share/X11/xkb/symbols")
MARKER = "# Nivora Unicode input"
KEYCODES = [
    "I120", "I149", "I154", "I168", "I178", "I183", "I184", "I219",
    "I222", "I230", "I248", "I364", "I369", "I375", "I390", "I399",
    "I402", "I403", "I412", "I413", "I414", "I415", "I416", "I420",
    "I422", "I423", "I456", "I457", "I458", "I459", "I602", "I603",
    "I604",
]

CYRILLIC = [
    ("Cyrillic_a", "Cyrillic_A"), ("Cyrillic_be", "Cyrillic_BE"),
    ("Cyrillic_ve", "Cyrillic_VE"), ("Cyrillic_ghe", "Cyrillic_GHE"),
    ("Cyrillic_de", "Cyrillic_DE"), ("Cyrillic_ie", "Cyrillic_IE"),
    ("Cyrillic_io", "Cyrillic_IO"), ("Cyrillic_zhe", "Cyrillic_ZHE"),
    ("Cyrillic_ze", "Cyrillic_ZE"), ("Cyrillic_i", "Cyrillic_I"),
    ("Cyrillic_shorti", "Cyrillic_SHORTI"), ("Cyrillic_ka", "Cyrillic_KA"),
    ("Cyrillic_el", "Cyrillic_EL"), ("Cyrillic_em", "Cyrillic_EM"),
    ("Cyrillic_en", "Cyrillic_EN"), ("Cyrillic_o", "Cyrillic_O"),
    ("Cyrillic_pe", "Cyrillic_PE"), ("Cyrillic_er", "Cyrillic_ER"),
    ("Cyrillic_es", "Cyrillic_ES"), ("Cyrillic_te", "Cyrillic_TE"),
    ("Cyrillic_u", "Cyrillic_U"), ("Cyrillic_ef", "Cyrillic_EF"),
    ("Cyrillic_ha", "Cyrillic_HA"), ("Cyrillic_tse", "Cyrillic_TSE"),
    ("Cyrillic_che", "Cyrillic_CHE"), ("Cyrillic_sha", "Cyrillic_SHA"),
    ("Cyrillic_shcha", "Cyrillic_SHCHA"), ("Cyrillic_hardsign", "Cyrillic_HARDSIGN"),
    ("Cyrillic_yeru", "Cyrillic_YERU"), ("Cyrillic_softsign", "Cyrillic_SOFTSIGN"),
    ("Cyrillic_e", "Cyrillic_E"), ("Cyrillic_yu", "Cyrillic_YU"),
    ("Cyrillic_ya", "Cyrillic_YA"),
]

LATIN = [(chr(ord("a") + i), chr(ord("A") + i)) for i in range(26)]
PUNCTUATION = [
    ("numbersign", "ampersand"), ("apostrophe", "less"), ("greater", "at"),
    ("bracketleft", "bracketright"), ("asciicircum", "grave"),
    ("braceleft", "braceright"), ("asciitilde", None),
]


def block(pairs, keycodes):
    lines = [MARKER]
    for keycode, pair in zip(keycodes, pairs):
        first, second = pair
        second = second or "NoSymbol"
        lines.append(f"    key <{keycode}> {{ [ {first}, {second} ] }};")
    return "\n".join(lines) + "\n"


def find_section(text, name):
    header = f'xkb_symbols "{name}"'
    start = text.find(header)
    if start < 0:
        raise SystemExit(f"XKB layout section not found: {name}")
    brace = text.find("{", start)
    depth = 0
    index = brace
    while index < len(text):
        char = text[index]
        if char == "/" and text[index:index + 2] == "//":
            index = text.find("\n", index)
            if index < 0:
                break
            continue
        if char == "/" and text[index:index + 2] == "/*":
            end = text.find("*/", index + 2)
            if end < 0:
                raise SystemExit(f"Unterminated comment in XKB layout: {name}")
            index = end + 2
            continue
        if char == '"':
            index += 1
            while index < len(text) and text[index] != '"':
                if text[index] == "\\":
                    index += 1
                index += 1
        elif char == "{":
            depth += 1
        elif char == "}":
            depth -= 1
            if depth == 0:
                return index
        index += 1
    raise SystemExit(f"Unterminated XKB layout section: {name}")


def patch(path, section, snippet):
    text = path.read_text()
    if MARKER in text:
        return
    close = find_section(text, section)
    text = text[:close] + "\n" + snippet + text[close:]
    path.write_text(text)


if __name__ == "__main__":
    if len(KEYCODES) < max(len(CYRILLIC), len(LATIN) + len(PUNCTUATION)):
        raise SystemExit("Not enough spare keycodes")
    patch(XKB / "us", "basic", block(CYRILLIC, KEYCODES))
    patch(XKB / "ru", "common", block(LATIN + PUNCTUATION, KEYCODES))
