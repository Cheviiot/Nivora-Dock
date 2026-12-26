"""Verify that both XKB layout groups can produce Latin and Cyrillic text."""
import ctypes


def check():
    lib = ctypes.CDLL("libxkbcommon.so.0")

    class Names(ctypes.Structure):
        _fields_ = [("rules", ctypes.c_char_p), ("model", ctypes.c_char_p),
                    ("layout", ctypes.c_char_p), ("variant", ctypes.c_char_p),
                    ("options", ctypes.c_char_p)]

    lib.xkb_context_new.restype = ctypes.c_void_p
    lib.xkb_keymap_new_from_names.restype = ctypes.c_void_p
    lib.xkb_keymap_new_from_names.argtypes = [
        ctypes.c_void_p, ctypes.POINTER(Names), ctypes.c_int]
    lib.xkb_keymap_min_keycode.restype = ctypes.c_uint32
    lib.xkb_keymap_max_keycode.restype = ctypes.c_uint32
    lib.xkb_keymap_num_levels_for_key.restype = ctypes.c_int
    lib.xkb_keymap_num_levels_for_key.argtypes = [
        ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32]
    lib.xkb_keymap_key_get_syms_by_level.restype = ctypes.c_int
    lib.xkb_keymap_key_get_syms_by_level.argtypes = [
        ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32,
        ctypes.POINTER(ctypes.POINTER(ctypes.c_uint32))]
    lib.xkb_utf32_to_keysym.restype = ctypes.c_uint32
    lib.xkb_utf32_to_keysym.argtypes = [ctypes.c_uint32]

    context = lib.xkb_context_new(0)
    letters = list(range(0x410, 0x430)) + list(range(0x430, 0x450)) + [0x401, 0x451]
    required = list(range(32, 127)) + letters
    for layout in (b"us,ru", b"ru,us"):
        names = Names(b"evdev", b"pc105", layout, b",", b"")
        keymap = lib.xkb_keymap_new_from_names(context, ctypes.byref(names), 0)
        if not keymap:
            raise RuntimeError(f"cannot compile keymap for {layout!r}")
        for group in range(2):
            available = set()
            for keycode in range(lib.xkb_keymap_min_keycode(keymap),
                                 lib.xkb_keymap_max_keycode(keymap) + 1):
                levels = lib.xkb_keymap_num_levels_for_key(keymap, keycode, group)
                for level in range(levels):
                    pointer = ctypes.POINTER(ctypes.c_uint32)()
                    count = lib.xkb_keymap_key_get_syms_by_level(
                        keymap, keycode, group, level, ctypes.byref(pointer))
                    for index in range(count):
                        available.add(pointer[index])
            missing = [chr(code) for code in required
                       if lib.xkb_utf32_to_keysym(code) not in available]
            if missing:
                raise RuntimeError(
                    f"{layout.decode()} group {group} lacks: {''.join(missing)}")
    print("XKB Unicode input: all printable ASCII and Russian letters in both groups")


if __name__ == "__main__":
    check()
