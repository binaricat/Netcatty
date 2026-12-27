"""Check focused and physically clicked rows in both SFTP menus on OpenSSH."""


def verify_menu(ui, part, item, bounds):
    def click(node):
        rect = bounds(node)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)

    marker = "local-marker.txt" if part == "left" else "remote-marker.txt"

    def verify_view(view, width, height, fresh=False):
        # Start on the same row, then keep the menu open while the window resizes.
        try:
            if fresh:
                ui.xdo("windowsize", ui.window, width, height)

                def marker_in_view():
                    node = ui.find(None, marker)
                    if node:
                        rect = bounds(node)
                        if rect.width and rect.height and 0 < rect.y and rect.y + rect.height <= height:
                            return node
                if not marker_in_view():
                    x = width // 4 if part == "left" else 3 * width // 4
                    ui.xdo("mousemove", "--window", ui.window, x, height - 85,
                           "click", "--repeat", 8, "--delay", 25, 5)
                row = bounds(ui.wait("file row visible in the already resized window", marker_in_view))
            else:
                row = bounds(item(marker, part))
            ui.open_menu(row.x + min(50, row.width // 2), row.y + row.height // 2, "Rename")
            ui.xdo("windowsize", ui.window, width, height, "mousemove", "--window", ui.window, 2, 2)

            def panel():
                return next((n for n in ui.elements() if n.get_role_name() == "menu"), None)

            def visible(node):
                menu = panel()
                if not menu or not node:
                    return False
                outer, inner = bounds(menu), bounds(node)
                return (outer.x >= 0 and outer.y >= 0 and outer.x + outer.width <= width + 1
                        and outer.y + outer.height <= height + 1 and inner.y >= outer.y
                        and inner.y + inner.height <= outer.y + outer.height + 1
                        and inner.x >= outer.x and inner.x + inner.width <= outer.x + outer.width + 1)

            menu = ui.wait("context menu fits resized window", lambda: panel() if visible(panel()) else None)
            names = [node.get_name() for node in ui.children(menu) if node.get_role_name() == "menu item"]
            assert names and names[0] == "Open", names
            first, last = names[0], names[-1]

            def focused_visible(label):
                node = ui.find("menu item", label)
                return node if visible(node) and node.get_state_set().contains(ui.atspi.StateType.FOCUSED) else None

            for key, label in [("End", last), ("Up", names[-2]), ("Home", first),
                               ("Down", names[1]), ("Up", first)]:
                ui.key(key)
                ui.wait(f"{part} {view} {key} revealed {label}", lambda: focused_visible(label))

            # Scroll physically to the end from Home. The old 400px menu allowed AT-SPI
            # to find rows far outside the hit area, so only click after checking bounds.
            box = bounds(menu)
            ui.xdo("mousemove", "--window", ui.window, box.x + box.width // 2, box.y + box.height // 2)
            ui.xdo("click", "--repeat", 30, "--delay", 12, 5)
            ui.wait("wheel revealed last action", lambda: visible(ui.find("menu item", last)))
            target = "New Folder" if part == "sidebar" else "Delete"
            choice = ui.control("menu item", target)
            assert visible(choice), (target, bounds(choice), bounds(panel()))
            choice_bounds = bounds(choice)
            click(choice)
            dialog = ui.wait("clicked the intended action", lambda: next((n for n in ui.elements()
                if n.get_role_name() == "dialog" and target.lower() in n.get_name().lower()), None))
            opening = "fresh" if fresh else "resized while open"
            print(f"{part} {view} {width}x{height} {opening}: panel {box.width}x{box.height}, "
                  f"row {choice_bounds.width}x{choice_bounds.height}, {first}, {last}; clicked {dialog.get_name()}", flush=True)
            title = dialog.get_name()
            ui.click_control("button", "Cancel")
            ui.wait("closed without committing", lambda: not ui.find("dialog", title))
        finally:
            ui.xdo("windowsize", ui.window, 1280, 800)

    for view in ("list", "tree"):
        if view == "tree":
            click(item("Switch to tree view", part, "button"))
        for width, height in [(1280, 800), (800, 520)]:
            verify_view(view, width, height)
        verify_view(view, 800, 520, fresh=True)
        if view == "tree":
            click(item("Switch to list view", part, "button"))
