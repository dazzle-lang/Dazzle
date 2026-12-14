"""gdb pretty-printers for the C that `dz build` writes (T-0657).

Every instance of a generic is a C struct of its own, named by mangling (`std_List_1_i32`,
`opt_u32`, `sl_u8`), so the printers match names by regular expression and one script covers
every program. Loaded with `source dazzle_gdb.py`; the VS Code extension does that when it
debugs with gdb.

- `String`: its text. Three words on a 64-bit target (`std/text/string.dz`): the third
  word's top bit says the text is long, and the rest of it is then the length, with the
  text at the first word; a short text is inside the first two words, its length in the
  third word's top byte.
- `List<T>`: its elements, `m_data[0..m_len]`.
- `T?`: its value, or `none`.
- a slice `[]T` and `&str`: their elements, and their text.
"""

import re

import gdb
import gdb.printing


def _words(val, n):
    """The first `n` machine words of `val`, as integers."""
    word = gdb.lookup_type("unsigned long long") if gdb.lookup_type("void").pointer().sizeof == 8 \
        else gdb.lookup_type("unsigned int")
    at = val.address.cast(word.pointer())
    return [int(at[i]) for i in range(n)], word.sizeof


def _text(ptr, length):
    """`length` bytes at `ptr` as text, cut short past a screenful. gdb quotes it, as the
    printers say it is a string."""
    shown = min(length, 4096)
    if shown == 0:
        return ""
    data = bytes(gdb.selected_inferior().read_memory(int(ptr), shown))
    text = data.decode("utf-8", errors="replace")
    return text if shown == length else f"{text}… ({length} bytes)"


class StringPrinter:
    def __init__(self, val):
        self.val = val

    def to_string(self):
        (store0, _store1, word), size = _words(self.val, 3)
        bits = size * 8
        if word >> (bits - 1):
            return _text(store0, word - (1 << (bits - 1)))
        length = word >> (bits - 8)
        return _text(int(self.val.address), length)

    def display_hint(self):
        return "string"


class ListPrinter:
    def __init__(self, val):
        self.val = val

    def to_string(self):
        return f"List of {int(self.val['m_len'])}"

    def children(self):
        data = self.val["m_data"]
        for i in range(min(int(self.val["m_len"]), 10000)):
            yield f"[{i}]", data[i]

    def display_hint(self):
        return "array"


class SlicePrinter:
    def __init__(self, val):
        self.val = val

    def to_string(self):
        return f"slice of {int(self.val['len'])}"

    def children(self):
        ptr = self.val["ptr"]
        for i in range(min(int(self.val["len"]), 10000)):
            yield f"[{i}]", ptr[i]

    def display_hint(self):
        return "array"


class StrPrinter:
    def __init__(self, val):
        self.val = val

    def to_string(self):
        return _text(self.val["ptr"], int(self.val["len"]))

    def display_hint(self):
        return "string"


class OptionalPrinter:
    def __init__(self, val):
        self.val = val

    def to_string(self):
        if not bool(self.val["has"]):
            return "none"
        # The value itself, which gdb prints with its own printer.
        return self.val["value"]


def _lookup(val):
    t = val.type.strip_typedefs()
    if t.code != gdb.TYPE_CODE_STRUCT or t.tag is None:
        return None
    name = t.tag
    if name == "std_String":
        return StringPrinter(val)
    if name == "dz_str":
        return StrPrinter(val)
    if re.match(r"^std_List_\d+_", name):
        return ListPrinter(val)
    if re.match(r"^opt_", name):
        return OptionalPrinter(val)
    if re.match(r"^sl_", name):
        return SlicePrinter(val)
    return None


gdb.pretty_printers.append(_lookup)
