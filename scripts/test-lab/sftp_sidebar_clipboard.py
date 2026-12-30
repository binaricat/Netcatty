"""Exercise Cancel and Upload on a selected terminal-sidebar directory, with a real X11 file offer."""
import subprocess


def offer_file(source):
    payload = (source.as_uri() + "\r\n").encode()
    subprocess.run(["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-in"],
                   input=payload, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    assert subprocess.check_output(["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-out"]) == payload


def paste(ui, source, folder, read, surface="Sidebar"):
    offer_file(source)

    def wait_focus(label):
        def focused():
            button = ui.find("button", label)
            return button and button.get_state_set().contains(ui.atspi.StateType.FOCUSED)
        ui.wait(f"clipboard confirmation focused {label}", focused)

    for decision in ("Cancel", "Escape", "Upload"):
        ui.click_control("list item", folder)
        ui.key("ctrl+v")
        dialog = ui.control("dialog", "Upload clipboard files?")
        wait_focus("Cancel")
        if decision == "Cancel":
            bounds = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            print(f"{surface} file clipboard dialog {bounds.width}×{bounds.height} px", flush=True)
            ui.click_control("button", "Cancel")
        elif decision == "Escape":
            ui.key("Escape")
        else:
            for key, label in [("shift+Tab", "Close"), ("Tab", "Cancel"), ("Tab", "Upload")]:
                ui.key(key)
                wait_focus(label)
            ui.key("Return")
        ui.wait("closed " + decision, lambda: not ui.find("dialog", "Upload clipboard files?"))
        if decision != "Upload":
            assert read() is None
        else:
            ui.wait("wrote the selected file into the chosen folder", lambda: read() == source.read_bytes())
    print(f"{surface} canceled by button and Escape, then uploaded the real file by keyboard.", flush=True)
