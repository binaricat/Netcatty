//! Cursor-relative input for the shell idle gate (04e-101).
use super::*;
use crate::autocomplete_prompt::{find_prompt_boundary, is_non_prompt_line};
use crate::prompt_security::is_sensitive_terminal_challenge;
use alacritty_terminal::{grid::Grid, term::cell::Cell};

/// Return editable content counts after the cursor and before a confirmed
/// right prompt. Only strip the decoration from the readiness check's copy.
pub(super) fn inspect(grid: &Grid<Cell>, text: &mut String) -> (usize, usize) {
    let cursor = grid.cursor.point;
    let cols = grid.columns();
    let row = &grid[cursor.line];
    let tail = &row[Column(cursor.column.0.min(cols))..Column(cols)];
    let visible =
        |cell: &&Cell| !cell.c.is_whitespace() || cell.zerowidth().is_some_and(|z| !z.is_empty());
    let count = tail.iter().filter(visible).count();
    let mut line = cursor.line;
    let mut wrapped = 0;
    while cols > 0
        && line.0 + 1 < grid.screen_lines() as i32
        && grid[line][Column(cols - 1)]
            .flags
            .contains(CellFlags::WRAPLINE)
    {
        line.0 += 1;
        wrapped += grid[line][..Column(cols)].iter().filter(visible).count();
    }
    if wrapped > 0 || count == 0 || !is_right_prompt(tail) {
        return (count + wrapped, 0);
    }

    let prefix_bytes = row[..cursor.column]
        .iter()
        .filter(|cell| {
            !cell
                .flags
                .intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER)
        })
        .map(|cell| {
            cell.c.len_utf8()
                + cell
                    .zerowidth()
                    .unwrap_or_default()
                    .iter()
                    .map(|c| c.len_utf8())
                    .sum::<usize>()
        })
        .sum::<usize>();
    let prefix = &text[..prefix_bytes];
    if is_sensitive_terminal_challenge(text) || is_non_prompt_line(prefix) {
        return (count, 0);
    }
    let Some(end) = find_prompt_boundary(prefix, None, None) else {
        return (count, 0);
    };
    let typed = prefix[end..].chars().count();
    text.truncate(prefix_bytes);
    (0, typed)
}

fn is_right_prompt(tail: &[Cell]) -> bool {
    let Some(last) = tail
        .iter()
        .rposition(|c| !c.c.is_whitespace() || c.flags.contains(CellFlags::WIDE_CHAR_SPACER))
    else {
        return false;
    };
    if tail.len() - last - 1 > 2 {
        return false;
    }
    // CUF/CHA leaves null cells. Literal spaces in a recalled command must
    // still block automation, even when the command ends at the right margin.
    let gap = tail
        .iter()
        .take_while(|c| {
            c.c == ' '
                && !c.flags.intersects(
                    screen_switch::PRINTED_SPACE
                        | CellFlags::WIDE_CHAR_SPACER
                        | CellFlags::LEADING_WIDE_CHAR_SPACER,
                )
                && c.zerowidth().is_none_or(|z| z.is_empty())
        })
        .count();
    let leading = tail.iter().take_while(|c| c.c.is_whitespace()).count();
    if gap < 2 || leading > gap + 1 || leading > last {
        return false;
    }
    // A second, equally wide gap suggests an editable word before RPROMPT.
    let mut run = 0;
    for c in &tail[leading..=last] {
        if c.c == ' ' && !c.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
            run += 1;
            if run >= gap {
                return false;
            }
        } else {
            run = 0;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_prompt_needs_a_cursor_jump_and_an_idle_left_prompt() {
        for paint in [
            "user@host:~$ \x1b[K\x1b[53Cmain  12:34:56\x1b[14G",
            "user@host:~$ \x1b[57C 12:34:56\x1b[14G",
            "user@host:~$ \x1b[62C项目\x1b[14G",
        ] {
            let engine = TerminalEngine::new(80, 8, 10);
            for byte in paint.as_bytes() {
                engine.feed_bytes(&[*byte]);
            }
            assert!(
                engine.idle_prompt_visible(),
                "{paint:?} {:?}",
                engine.shell_prompt_readiness(true, 0)
            );
            assert!(!engine.is_idle_ready_for_command_injection(true, 1));
            assert!(!engine.is_idle_ready_for_command_injection(false, 0));
        }
    }

    #[test]
    fn recalled_text_and_ambiguous_right_prompts_keep_the_idle_gate_closed() {
        for paint in [
            "$                  true; printf INJECTED\x1b[3G",
            "$ echo hi\x1b[23C12:34:56\x1b[3G",
            "❯ git\x1b[27C12:34:56\x1b[6G",
            "$ \x1b[5Cecho\x1b[21C12:34:56\x1b[3G",
            "$ \x1b[28C  12:34:56\x1b[3G",
            "$ \x1b[27C12:34:56\x1b[3G",
        ] {
            let engine = TerminalEngine::new(40, 8, 10);
            engine.feed_bytes(paint.as_bytes());
            assert!(!engine.idle_prompt_visible(), "{paint:?}");
        }
    }

    #[test]
    fn recalled_input_on_a_wrapped_continuation_blocks_automation() {
        let engine = TerminalEngine::new(12, 8, 10);
        engine.feed_bytes(b"$           echo hi\x1b[A\x1b[3G");
        let state = engine.shell_prompt_readiness(true, 0);
        assert!(state.is_at_prompt);
        assert!(state.after_cursor_input_length > 0);
        assert!(!engine.idle_prompt_visible());
        let engine = TerminalEngine::new(12, 8, 10);
        engine.feed_bytes(b"$ \r\necho hi\x1b[A\x1b[3G");
        assert!(engine.idle_prompt_visible());
    }
}
