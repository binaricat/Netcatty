from session_export_filters import check_filters
import runpy, sys
from pathlib import Path

lib = runpy.run_path(str(Path(__file__).parent / "note-export-chooser.py"))
root = lib["Atspi"].get_desktop(0)


def visible_chooser():
    return next(
        (
            n
            for n in lib["nodes"](root)
            if n.get_role_name() == "file chooser" and lib["showing"](n)
        ),
        None,
    )


chooser = lib["wait"]("stock GTK file chooser", visible_chooser)
title = chooser.get_name()
filters = check_filters(lib, chooser)
print("Filters", filters, flush=True)
print("Stock GTK", title, "suggestion", sys.argv[1], flush=True)
lib["operate"](title, *sys.argv[1:], set_filename=True)
