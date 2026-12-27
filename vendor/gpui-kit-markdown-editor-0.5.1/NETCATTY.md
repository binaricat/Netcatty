# Netcatty Notes changes

This is the Apache-2.0 crates.io release of gpui-kit-markdown-editor 0.5.1, SHA-256 ec5d3b50d43cc7c9caf82808c372681822a038ac7dcade94ca1852d8aca58841. Cargo resolves the same dependencies and features via the workspace patch. See LICENSE-APACHE for the upstream license.

The import and direct modules keep a single HTML image as an atomic source-preserving element while using the native image loader for layout. Placeholder mode still bypasses image loading. Width takes precedence over height as in MDXEditor CSS. The editor exposes the active leaf's formatting runs for link editing. The element module allows a host to wrap a measured block without changing its source, selection or undo history.

Recheck these changes against upstream before upgrading. Run the application tests matching notes_preview_math, notes_dialog_titles, notes_link_shortcut, notes_dollar_math and the macOS notes_parity_capture test with NETCATTY_NOTES_CAPTURE pointing at an empty temporary directory.

The inline and state modules expose native image hit testing to the Notes toolbar. It uses the exact leaf range and the original dimensions, independent of display scaling or repeated URLs. Recheck notes_image_hover and notes_parity_capture after a renderer upgrade.

The image hit test also exposes painted bounds and resolves a single selected image from the current leaf. The Notes host uses that geometry for its resize handles, including after scroll and reflow. Recheck the image resize, preview and undo assertions in notes_image_hover and the selected image in notes_parity_capture.

The frame exposes mounted task-item geometry to the Notes overlay, using the same list-item checks as pointer handling. The editor focuses a toggled checkbox's document for undo. Recheck notes_first_checkbox_press, notes_parity_capture and the mixed image/task cases after upgrading.

The Notes reader can reuse immutable Markdown syntax for image-heavy documents. Each opening still imports fresh blocks, selection and history. Check notes_reading_image_cache and the image/task tests when updating the editor.
