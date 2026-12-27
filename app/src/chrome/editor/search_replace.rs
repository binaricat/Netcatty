use super::*;

impl CodeEditorState {
    fn mounted_find_editor(&self, cx: &App) -> Option<Entity<EditorState>> {
        let key = if let Some(modal) = self.modal.as_ref().filter(|_| !self.dispatch_to_detached) {
            format!("modal-{}", modal.instance_id)
        } else if let Some(tab) = self.active_tab() {
            tab.id.clone()
        } else {
            return None;
        };
        let binding = cx.try_global::<CodeEditorRuntimeGlobal>()?.tabs.get(&key)?;
        Some(binding.entity.clone())
    }

    pub(crate) fn navigate_mounted_find(&mut self, backwards: bool, cx: &mut App) -> bool {
        let Some(editor) = self.mounted_find_editor(cx) else {
            return false;
        };
        let Some((find, text, scope)) = self.searched_document() else {
            return false;
        };
        if editor.read(cx).value().as_ref() != text {
            return false;
        }
        let selection = editor.read(cx).selected_range();
        let Some((index, hit)) = find.adjacent(text, scope, selection, backwards) else {
            return false;
        };
        // Identical decorations may suppress painting after a manual click.
        if index == find.find_match_index {
            editor.update(cx, |state, cx| state.set_selected_range(hit.clone(), cx));
        }
        self.select_hit(Some((index, hit)));
        true
    }

    // Monaco selects the next hit without changing the document if the user
    // moved the caret away from the highlighted match while the widget was open.
    pub(crate) fn prepare_single_replace(&mut self, cx: &mut App) -> bool {
        let Some(editor) = self.mounted_find_editor(cx) else {
            return false;
        };
        let selection = editor.read(cx).selected_range();
        let Some((find, text, scope)) = self.searched_document() else {
            return false;
        };
        if editor.read(cx).value().as_ref() != text {
            return false;
        }
        let Some((next, target)) =
            find.seek(text, scope, false, |_, hit| hit.start >= selection.start)
        else {
            return false;
        };
        self.find_mut().unwrap().find_match_index = next;
        if selection == target {
            return true;
        }
        editor.update(cx, |state, cx| state.set_selected_range(target, cx));
        false
    }

    pub(in crate::chrome::editor) fn replace_found(&mut self, all: bool) {
        let read_only =
            if let Some(modal) = self.modal.as_ref().filter(|_| !self.dispatch_to_detached) {
                modal.is_read_only()
            } else {
                self.active_tab().is_none_or(EditorTab::is_read_only)
            };
        if read_only {
            return;
        }
        let Some((find, text, scope)) = self.searched_document() else {
            return;
        };
        let Some(re) = find.search_regex() else {
            return;
        };
        let hits = find.matches_in_scope(text, scope);
        let Some(current) = hits.current() else {
            return;
        };
        let line_ending = LineEnding::detect(text);
        let replacement = |captures: &Captures<'_, str>| {
            let value = if find.find_regex {
                expand_replacement(captures, &find.replace_query, find.preserve_case)
            } else if find.preserve_case {
                preserve_case(captures.get(0).unwrap().as_str(), &find.replace_query)
            } else {
                find.replace_query.clone()
            };
            if value.contains('\n') {
                LineEnding::convert(&value, line_ending)
            } else {
                value
            }
        };
        let mut count = 0;
        let mut replacement_selection = None;
        let mut next_origin = None;
        // Segments are sorted and disjoint. Copy the gaps verbatim and record each
        // new boundary in output bytes, even when an entire segment is deleted.
        let mut content = String::with_capacity(text.len());
        let mut new_scope = scope.map(|ranges| Vec::with_capacity(ranges.len()));
        let mut end = 0;
        for (part, segment) in scope_segments(scope).enumerate() {
            let range = segment.cloned().unwrap_or(0..text.len());
            let Some(gap) = text.get(end..range.start) else {
                return;
            };
            content.push_str(gap);
            let start = content.len();
            end = range.start;
            // A zero-width hit may sit at the shared edge of two scopes.
            // Re-evaluate its captures only in the segment that produced it.
            if all || part == hits.selected_segment {
                let Some(input) = SearchText::new(text, segment, &find.find_query, find.find_regex)
                else {
                    return;
                };
                if all {
                    for capture in re.captures_iter(input.value.as_ref()) {
                        let Ok(capture) = capture else { return };
                        let matched = capture.get(0).unwrap().range();
                        if find.find_whole_word && !whole_match(input.value.as_ref(), &matched) {
                            continue;
                        }
                        let hit = input.original(matched);
                        content.push_str(&text[end..hit.start]);
                        let replacement_start = content.len();
                        content.push_str(&replacement(&capture));
                        if hit == *current {
                            replacement_selection = Some(replacement_start..content.len());
                        }
                        end = hit.end;
                        count += 1;
                    }
                } else {
                    let Ok(Some(capture)) = re.captures_from_pos(
                        input.value.as_ref(),
                        input.logical_offset(current.start),
                    ) else {
                        return;
                    };
                    if input.original(capture.get(0).unwrap().range()) != *current {
                        return;
                    }
                    content.push_str(&text[end..current.start]);
                    content.push_str(&replacement(&capture));
                    end = current.end;
                    next_origin = Some(content.len());
                    count = 1;
                }
            }
            let Some(tail) = text.get(end..range.end) else {
                return;
            };
            content.push_str(tail);
            end = range.end;
            if let Some(ranges) = &mut new_scope {
                ranges.push(start..content.len());
            }
        }
        if count == 0 {
            return;
        }
        content.push_str(&text[end..]);
        if let Some(origin) = next_origin {
            let (selected, range) = find
                .seek(&content, new_scope.as_deref(), false, |_, hit| {
                    hit.start > origin || (hit.start == origin && !hit.is_empty())
                })
                .unwrap_or((0, origin..origin));
            replacement_selection = Some(range);
            let find = self.find_mut().unwrap();
            find.find_match_index = selected;
            find.origin = origin;
        }
        self.remember_scope_change(&content, new_scope.as_deref());
        if !self.dispatch_to_detached && self.modal.is_some() {
            let modal = self.modal.as_mut().unwrap();
            modal.find_scope = new_scope;
            modal.content = content;
            modal.find.replacement_selection = replacement_selection;
            modal.find_edit_revision = modal.find_edit_revision.wrapping_add(1);
        } else if let Some(tab) = self.active_tab_mut() {
            tab.find_scope = new_scope;
            tab.content = content;
            tab.find.replacement_selection = replacement_selection;
            tab.find_edit_revision = tab.find_edit_revision.wrapping_add(1);
            tab.refresh_dirty();
        } else {
            return;
        }
        self.status_notice = Some(if all {
            format!("Replaced {count} occurrences")
        } else {
            "Replaced 1 occurrence".into()
        });
        self.move_match(0);
    }
}

#[cfg(test)]
#[path = "search_replace/tests.rs"]
mod tests;
