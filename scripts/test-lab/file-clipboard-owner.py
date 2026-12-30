"""Own a real X11 CLIPBOARD selection with multiple target formats until the caller exits."""
import base64
import ctypes as C
import ctypes.util
from pathlib import Path
import sys

gtk = C.CDLL(ctypes.util.find_library("gtk-3"))
gdk = C.CDLL(ctypes.util.find_library("gdk-3"))
class Target(C.Structure):
    _fields_ = [("name", C.c_char_p), ("flags", C.c_uint), ("index", C.c_uint)]

source = Path(sys.argv[1]).resolve()
mode = sys.argv[2].split("+")
formats = []
if "files" in mode:
    formats.append(("text/uri-list", (source.as_uri() + "\r\n").encode()))
if "text" in mode:
    for kind in ("UTF8_STRING", "text/plain;charset=utf-8", "text/plain"):
        formats.append((kind, b"ordinary clipboard text"))
if "image" in mode:
    formats.append(("image/png", base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNgaPgPAAIDAYAkYfWXAAAAAElFTkSuQmCC")))

gtk.gtk_init(C.c_void_p(), C.c_void_p())
gdk.gdk_atom_intern_static_string.argtypes = [C.c_char_p]
gdk.gdk_atom_intern_static_string.restype = C.c_void_p
gtk.gtk_clipboard_get.argtypes = [C.c_void_p]
gtk.gtk_clipboard_get.restype = C.c_void_p
gtk.gtk_selection_data_set.argtypes = [C.c_void_p, C.c_void_p, C.c_int, C.c_char_p, C.c_int]
cb = C.CFUNCTYPE(None, C.c_void_p, C.c_void_p, C.c_uint, C.c_void_p)
@cb
def provide(_selection, data, index, _owner):
    name, content = formats[index]
    gtk.gtk_selection_data_set(data, gdk.gdk_atom_intern_static_string(name.encode()), 8, content, len(content))

clear_cb = C.CFUNCTYPE(None, C.c_void_p, C.c_void_p)
@clear_cb
def cleared(_selection, _owner):
    gtk.gtk_main_quit()

selection = gtk.gtk_clipboard_get(gdk.gdk_atom_intern_static_string(b"CLIPBOARD"))
targets = (Target * len(formats))(*(Target(name.encode(), 0, i) for i, (name, _data) in enumerate(formats)))
gtk.gtk_clipboard_set_with_data.argtypes = [C.c_void_p, C.POINTER(Target), C.c_uint, cb, clear_cb, C.c_void_p]
assert gtk.gtk_clipboard_set_with_data(selection, targets, len(targets), provide, cleared, None)
print("READY", flush=True)
gtk.gtk_main()
