"""Inspect and select the stock GTK filters of a session export."""

import re
import subprocess

NAMES = ["Text Files", "Log Files", "HTML Files", "All Files"]


def check_filters(tools, dialog, *, parent=None, select=None):
    combo = tools["wait"](
        "file type selector",
        lambda: next(
            (
                n
                for n in tools["nodes"](dialog)
                if n.get_role_name() == "combo box" and n.get_name() in NAMES
            ),
            None,
        ),
    )
    labels = [
        node.get_name()
        for node in tools["nodes"](combo)
        if node.get_role_name() == "menu item"
    ]
    assert labels == NAMES, labels
    selection = combo.get_selection_iface()

    def selected():
        return (
            selection.get_selected_child(0).get_name()
            if selection.get_n_selected_children()
            else None
        )

    assert selected() == "Text Files", selected()
    if parent is not None:
        # The portal is a different process; only its dialog may be transient for the initiating window.
        ids = subprocess.check_output(
            [
                "xdotool",
                "search",
                "--onlyvisible",
                "--pid",
                str(dialog.get_process_id()),
                "--name",
                "^" + re.escape(dialog.get_name()) + "$",
            ],
            text=True,
        ).split()
        properties = [
            subprocess.check_output(
                ["xprop", "-id", wid, "WM_TRANSIENT_FOR"], text=True
            )
            for wid in ids
        ]
        parents = [
            int(value, 16)
            for prop in properties
            for value in re.findall(r"0x[0-9a-fA-F]+", prop)
        ]
        assert parents == [int(parent)], (parent, properties)
    if select:
        assert selection.select_child(NAMES.index(select))
        tools["wait"]("selected " + select, lambda: selected() == select)
    return labels
