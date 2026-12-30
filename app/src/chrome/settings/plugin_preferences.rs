//! Host-owned form for declarative contributions. Inputs and subscriptions live
//! only for the open dialog. Disk and keychain operations run off the UI thread.
use super::*;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use netcatty_transport::plugin_host::SettingsEditor;
use std::collections::BTreeMap;
mod controls;
pub(super) use controls::render;

type Options = Vec<(String, String)>;
type Scopes = BTreeMap<String, String>;
type Saved = Result<(Option<Value>, Option<Value>), &'static str>;

pub(super) struct Form {
    title: String,
    editor: Arc<SettingsEditor>,
    targets: BTreeMap<String, Options>,
    selected: Scopes,
    requested: Scopes,
    rows: Vec<Row>,
    visible: Vec<bool>,
    restart: bool,
    busy: bool,
    refresh: bool,
    closing: bool,
    pending: BTreeMap<usize, Option<Value>>,
    _updates: Task<()>,
    _target_updates: Option<Subscription>,
    job: Option<Task<()>>,
}
impl Drop for Form {
    fn drop(&mut self) {
        self.editor.close();
    }
}
struct SliderEdit {
    focus: FocusHandle,
    dirty: bool,
    _blur: Subscription,
}

#[derive(Default)]
struct Row {
    slider: Option<SliderEdit>,
    value: Value,
    // Delayed edits compare against the value read before editing began.
    // Replacing a row or opening another chooser invalidates its old reply.
    path_prompt: Option<Rc<()>>,
    base: Option<Value>,
    // Snapshot shown alongside a conflicting non-secret draft. A retry must
    // compare against this snapshot, not a later background refresh.
    conflicting_value: Option<Value>,
    error: Option<String>,
    // A rejected edit is no longer dirty (blur already ran), but its input
    // must survive notifications until the user corrects or resets it.
    rejected_input: bool,
    inputs: Vec<Edit>,
}
type Save =
    Rc<dyn Fn(&mut SettingsWindowView, String, &mut Window, &mut Context<SettingsWindowView>)>;
struct Edit {
    state: Field,
    save: Save,
    dirty: Rc<Cell<bool>>,
    _subscription: Subscription,
}
enum Field {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}
fn guarded_setting(d: &Value) -> bool {
    d["secret"] == true
        || matches!(
            d["control"].as_str(),
            Some("table" | "list" | "file" | "directory" | "text" | "textarea" | "number" | "slider")
        )
}
fn local(v: &Value, locale: &str) -> String {
    v.as_str()
        .or_else(|| v[locale].as_str())
        .or_else(|| v[locale.split('-').next().unwrap_or("en")].as_str())
        .or_else(|| v["en"].as_str())
        .unwrap_or_default()
        .to_owned()
}
fn target<'a>(d: &Value, selected: &'a Scopes) -> Option<&'a str> {
    match d["scope"].as_str()? {
        "application" => Some("application"),
        "device" => Some("device"),
        kind => selected.get(kind).map(String::as_str),
    }
}

impl SettingsWindowView {
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn preference_field(&self, i: usize) -> WeakEntity<InputState> {
        let Field::Line(field) = &self.plugin_preferences.as_ref().unwrap().rows[i].inputs[0].state
        else {
            panic!()
        };
        field.downgrade()
    }
    #[cfg(all(test, feature = "ui-tests"))]
    pub(crate) fn preference_snapshot(
        &self,
        i: usize,
        cx: &App,
    ) -> Option<(Value, Option<String>)> {
        let form = self.plugin_preferences.as_ref()?;
        let row = form.rows.get(i)?;
        if form.busy || form.refresh || !form.pending.is_empty() {
            return None;
        }
        let value = match form.editor.declarations()[i]["control"].as_str() {
            Some("text" | "number" | "textarea")
                if form.editor.declarations()[i]["secret"] != true =>
            {
                let value = match &row.inputs.first()?.state {
                    Field::Line(input) => input.read(cx).value().to_string(),
                    Field::Area(input) => input.read(cx).value().to_string(),
                };
                Value::String(value)
            }
            _ => row.value.clone(),
        };
        Some((value, row.error.clone()))
    }
    pub(super) fn open_plugin_preferences(
        &mut self,
        id: &str,
        digest: &str,
        title: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(service) = self
            .sidepanel_controller
            .as_ref()
            .map(|sp| sp.plugin_host_service())
        else {
            return;
        };
        let mut conditions = service.contribution_changes();
        let (editor, changes) = match service.live_settings_editor(id, digest) {
            Ok(editor) => editor,
            Err(error) => {
                self.state.plugin_import_status = Some(error.to_owned());
                cx.notify();
                return;
            }
        };
        let mut targets = BTreeMap::new();
        for d in editor.declarations() {
            if d["control"] == "font" {
                self.ensure_installed_fonts(cx)
            }
            let kind = d["scope"].as_str().unwrap_or_default();
            if targets.contains_key(kind) {
                continue;
            }
            let options = match kind {
                "host" | "workspace" | "session" => Vec::new(),
                "device" => vec![(
                    "device".into(),
                    if crate::chrome::i18n::Messages::current(cx)
                        .locale()
                        .starts_with("zh")
                    {
                        "当前设备"
                    } else {
                        "This device"
                    }
                    .into(),
                )],
                _ => continue,
            };
            targets.insert(kind.to_owned(), options);
        }
        self.load_preference_targets(&mut targets, cx);
        let target_updates = self
            .plugin_settings_owner
            .upgrade()
            .filter(|_| targets.keys().any(|kind| kind != "device"))
            .map(|owner| {
                cx.observe_in(&owner, w, |view, _, w, cx| {
                    view.flush_plugin_preferences(w, cx);
                })
            });
        let selected = targets
            .iter()
            .filter_map(|(key, opts)| Some((key.clone(), opts.first()?.0.clone())))
            .collect();
        let visible = editor.visible_fields();
        let conditional = editor.declarations().iter().any(|d| !d["when"].is_null());
        let executor = cx.background_executor().clone();
        let identity = Arc::downgrade(&editor);
        let updates = cx.spawn_in(w, async move |this, cx| loop {
            let (closed, visibility) = tokio::select! {
                value = changes.recv() => (value.is_err(), None),
                change = conditions.changed(), if conditional => {
                    if change.is_err() { (true, None) } else {
                        let Some(editor) = identity.upgrade() else { break };
                        (false, Some(executor.spawn(async move { editor.visible_fields() }).await))
                    }
                }
            };
            if !this
                .update_in(cx, |v, w, cx| {
                    let Some(f) = v
                        .plugin_preferences
                        .as_mut()
                        .filter(|f| identity.ptr_eq(&Arc::downgrade(&f.editor)))
                    else {
                        return false;
                    };
                    if closed {
                        v.plugin_preferences = None;
                        cx.notify();
                        return false;
                    }
                    if let Some(next) = visibility {
                        if next == f.visible { return true; }
                        for (i, row) in f.rows.iter_mut().enumerate() {
                            if f.visible[i] && !next[i] {
                                f.pending.remove(&i);
                                row.path_prompt = None;
                                v.open_select_id = None;
                                if row.slider.as_ref().is_some_and(|s| s.focus.contains_focused(w, cx))
                                    || row.inputs.iter().any(|input| match &input.state {
                                    Field::Line(x) => x.read(cx).focus_handle(cx).is_focused(w),
                                    Field::Area(x) => x.read(cx).focus_handle(cx).is_focused(w),
                                }) {
                                    w.focus(&v.focus_handle, cx);
                                }
                                let d = &f.editor.declarations()[i];
                                if d["secret"] == true || d["control"] == "password" {
                                    *row = Row::default();
                                }
                            }
                        }
                        f.visible = next;
                    }
                    f.refresh = true;
                    v.flush_plugin_preferences(w, cx);
                    true
                })
                .unwrap_or(false)
            {
                break;
            }
        });
        self.plugin_preferences = Some(Form {
            title,
            editor,
            targets,
            selected,
            requested: Scopes::new(),
            rows: vec![],
            visible,
            restart: false,
            busy: false,
            refresh: true,
            closing: false,
            pending: Default::default(),
            _updates: updates,
            _target_updates: target_updates,
            job: None,
        });
        self.flush_plugin_preferences(w, cx);
        cx.notify();
    }
    fn load_preference_targets(&self, targets: &mut BTreeMap<String, Options>, cx: &App) {
        let owner = self.plugin_settings_owner.upgrade();
        if let Some(hosts) = targets.get_mut("host") {
            *hosts = owner
                .as_ref()
                .map(|s| s.read(cx).plugin_setting_hosts())
                .unwrap_or_default();
        }
        if targets.contains_key("session") || targets.contains_key("workspace") {
            let (workspaces, sessions) = owner
                .as_ref()
                .map(|s| crate::shell::plugin_setting_targets(s.read(cx), cx))
                .unwrap_or_default();
            if let Some(options) = targets.get_mut("workspace") {
                *options = workspaces;
            }
            if let Some(options) = targets.get_mut("session") {
                *options = sessions;
            }
        }
    }

    // Recheck before dispatch too: blur can arrive before the owner notification.
    // Never redirect a removed target's draft to the next item in the list.
    fn refresh_preference_targets(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.plugin_preferences.as_ref() else {
            return;
        };
        let mut current = form
            .targets
            .keys()
            .filter(|k| k.as_str() != "device")
            .map(|k| (k.clone(), Vec::new()))
            .collect::<BTreeMap<_, _>>();
        if current.is_empty() {
            return;
        }
        self.load_preference_targets(&mut current, cx);
        let form = self.plugin_preferences.as_mut().unwrap();
        for (kind, options) in current {
            let valid = |key: &String| options.iter().any(|(id, _)| id == key);
            if form.requested.get(&kind).is_some_and(|key| !valid(key)) {
                form.requested.remove(&kind);
            }
            if form.targets.get(&kind) == Some(&options) {
                continue;
            }
            if form.selected.get(&kind).is_some_and(|key| !valid(key)) {
                form.selected.remove(&kind);
                for (i, d) in form.editor.declarations().iter().enumerate() {
                    if d["scope"].as_str() == Some(kind.as_str()) {
                        form.pending.remove(&i);
                        if let Some(row) = form.rows.get_mut(i) {
                            *row = Row::default();
                        }
                    }
                }
                form.refresh = true;
                self.open_select_id = None;
            }
            form.targets.insert(kind, options);
            cx.notify();
        }
    }

    fn store_preference(
        &mut self,
        index: usize,
        next: Option<Value>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.plugin_preferences.as_mut() else {
            return;
        };
        if index >= f.rows.len() || !f.visible[index] || f.closing || f.editor.closed() {
            return;
        }
        if let Some(slider) = &mut f.rows[index].slider {
            slider.dirty = false;
        }
        f.rows[index].path_prompt = None;
        f.rows[index].conflicting_value = None;
        f.rows[index].rejected_input = false;
        f.rows[index].error = None;
        // The picker commits #rgb as #rrggbb while its focused input still
        // contains the three typed digits. Echo that commit synchronously so
        // a render before the disk reply cannot replace the in-progress input.
        if f.editor.declarations()[index]["control"] == "color" {
            if let Some(color) = &next {
                f.rows[index].value = color.clone();
            }
        }
        f.pending.insert(index, next);
        self.flush_plugin_preferences(w, cx);
        cx.notify();
    }
    fn commit_slider(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.plugin_preferences.as_mut() else {
            return;
        };
        if form.visible.get(i) != Some(&true) {
            return;
        }
        let Some(row) = form.rows.get_mut(i) else { return };
        let Some(slider) = &mut row.slider else { return };
        if !std::mem::take(&mut slider.dirty) || row.conflicting_value.is_some() {
            return;
        }
        // A notification may have arrived while the thumb was away from
        // its starting point. Returning to that point cancels the edit.
        if row.base.as_ref().and_then(Value::as_f64) == row.value.as_f64() {
            form.refresh = true;
            self.flush_plugin_preferences(w, cx);
            return;
        }
        let draft = row.value.clone();
        self.store_preference(i, Some(draft), w, cx);
    }

    // Replacing the rows can drop the input before the next frame emits Blur.
    fn commit_preference_drafts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.plugin_preferences.as_ref() else {
            return;
        };
        let drafts: Vec<_> = form
            .rows
            .iter()
            .zip(&form.visible)
            .filter(|(_, visible)| **visible)
            .flat_map(|(r, _)| &r.inputs)
            .filter(|e| e.dirty.replace(false))
            .map(|edit| {
                let text = match &edit.state {
                    Field::Line(f) => f.read(cx).value().to_string(),
                    Field::Area(f) => f.read(cx).value().to_string(),
                };
                (edit.save.clone(), text)
            })
            .collect();
        let sliders: Vec<_> = form.rows.iter().enumerate()
            .filter(|(_, r)| r.slider.as_ref().is_some_and(|s| s.dirty))
            .map(|(i, _)| i)
            .collect();
        for i in sliders {
            self.commit_slider(i, w, cx);
        }
        for (save, text) in drafts {
            save(self, text, w, cx);
        }
    }

    pub(super) fn dismiss_plugin_preferences(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.commit_preference_drafts(w, cx);
        w.focus(&self.focus_handle, cx);
        self.close_plugin_preferences(cx);
    }
    fn close_plugin_preferences(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.plugin_preferences.as_mut() {
            if form.busy || !form.pending.is_empty() {
                form.closing = true
            } else {
                self.plugin_preferences = None;
            }
            self.open_select_id = None;
            self.select_triggers
                .borrow_mut()
                .retain(|k, _| !k.starts_with("pset-"));
            cx.notify();
        }
    }
    fn flush_plugin_preferences(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.refresh_preference_targets(cx);
        let Some(form) = self.plugin_preferences.as_mut() else {
            return;
        };
        // Writes still belong to the currently displayed targets. Only advance
        // the selectors after those writes finish, including ones queued on blur.
        if form.busy {
            return;
        }
        if form
            .rows
            .iter()
            .zip(&form.visible)
            .any(|(row, visible)| *visible && row.error.is_some())
        {
            form.requested.clear();
        }
        if form.pending.is_empty() && !form.requested.is_empty() {
            for (row, d) in form.rows.iter_mut().zip(form.editor.declarations()) {
                if d["scope"]
                    .as_str()
                    .is_some_and(|kind| form.requested.contains_key(kind))
                {
                    *row = Row::default();
                }
            }
            form.selected.append(&mut form.requested);
            form.refresh = true;
        }
        if !form.refresh && form.pending.is_empty() {
            return;
        }
        form.busy = true;
        let refresh = std::mem::take(&mut form.refresh);
        let editor = form.editor.clone();
        let selected = form.selected.clone();
        let visible = form.visible.clone();

        let pending = std::mem::take(&mut form.pending);
        let bases: HashMap<_, _> = pending
            .keys()
            .filter_map(|i| Some((*i, form.rows[*i].base.clone()?)))
            .collect();
        let job = cx.background_executor().spawn(async move {
            let mut restart = false;
            let mut errors = HashMap::new();
            let decls = editor.declarations();
            for (i, value) in &pending {
                let decl = &decls[*i];
                let Some(scope) = target(decl, &selected) else {
                    continue;
                };
                let id = decl["id"].as_str().unwrap_or_default();
                let result = if guarded_setting(decl) {
                    // A failed initial read must never turn into an unconditional write.
                    bases
                        .get(i)
                        .ok_or(SettingsEditor::CONFLICT)
                        .and_then(|base| {
                            editor.change_if_unchanged(id, Some(scope), value.as_ref(), base)
                        })
                } else {
                    editor.change(id, Some(scope), value.as_ref())
                };
                match result {
                    Ok(required) => restart |= required,
                    Err(err) => {
                        errors.insert(*i, err);
                    }
                }
            }
            let values: Vec<(usize, Saved)> = decls
                .iter()
                .enumerate()
                .filter(|(i, _)| visible[*i] && (refresh || pending.contains_key(i)))
                .map(|(i, d)| {
                    let Some(scope) = target(d, &selected) else {
                        return (i, Ok((None, None)));
                    };
                    (
                        i,
                        editor.read_for_edit(d["id"].as_str().unwrap_or_default(), Some(scope)),
                    )
                })
                .collect();
            (editor, selected, values, errors, restart, pending)
        });
        form.job = Some(cx.spawn_in(w, async move |this, cx| {
            let (editor, selected, values, errors, restart, written) = job.await;
            let _ = this.update_in(cx, |view, w, cx| {
                let Some(f) = view
                    .plugin_preferences
                    .as_mut()
                    .filter(|f| Arc::ptr_eq(&editor, &f.editor))
                else {
                    return;
                };
                f.busy = false;
                f.restart |= restart;
                if errors.keys().any(|i| f.visible[*i]) {
                    f.closing = false;
                    f.requested.clear();
                }
                if f.closing && f.pending.is_empty() {
                    view.close_plugin_preferences(cx);
                    return;
                }
                {
                    let locale = crate::chrome::i18n::Messages::current(cx);
                    f.rows.resize_with(f.visible.len(), Row::default);
                    for (i, result) in values {
                        let d = &editor.declarations()[i];
                        if !f.visible[i] {
                            continue;
                        }
                        let row = &mut f.rows[i];
                        // Removing one scope must not swallow a concurrent
                        // save result or validation error for another scope.
                        if target(d, &selected).is_none()
                            || target(d, &selected) != target(d, &f.selected)
                        {
                            continue;
                        }
                        if let Some(saved) = written
                            .get(&i)
                            .filter(|_| !errors.contains_key(&i) && row.base.is_some())
                        {
                            // A secret write rotates the record. Never retain the submitted
                            // password as a baseline, even if another edit is queued.
                            row.base = if d["secret"] == true {
                                None
                            } else {
                                Some(saved.as_ref().unwrap_or(&d["default"]).clone())
                            };
                        }
                        if f.pending.contains_key(&i) {
                            continue;
                        }
                        if let Some(error) = errors.get(&i) {
                            if *error == SettingsEditor::CONFLICT
                                && matches!(d["control"].as_str(), Some("file" | "directory"))
                            {
                                if let Some(Some(draft)) = written.get(&i) {
                                    row.value = draft.clone();
                                }
                            }
                            let scalar_edit = d["secret"] != true
                                && matches!(d["control"].as_str(), Some("text" | "number" | "textarea" | "slider"))
                                && written.get(&i).is_some_and(Option::is_some);
                            row.rejected_input = scalar_edit && *error != SettingsEditor::CONFLICT;
                            if scalar_edit && *error == SettingsEditor::CONFLICT {
                                row.conflicting_value = result.as_ref().ok().map(|(value, _)| {
                                    value.clone().unwrap_or(Value::Null)
                                });
                            }
                            row.error = Some(error.to_string());
                            continue;
                        }
                        if row.rejected_input || row.error.as_deref() == Some(SettingsEditor::CONFLICT) {
                            // Keep a rejected edit visible even across further notifications.
                            continue;
                        }
                        let (value, revision) = match result {
                            Err(err) => {
                                row.error = Some(err.into());
                                continue;
                            }
                            Ok((v, revision)) => (v.unwrap_or(Value::Null), revision),
                        };
                        // An external editor (or a slow previous save) can finish
                        // while the user is typing. Preserve the live draft and focus.
                        if row.slider.as_ref().is_some_and(|s| s.dirty) {
                            continue;
                        }
                        if row.inputs.iter().any(|input| input.dirty.get()) {
                            if !matches!(d["control"].as_str(), Some("table" | "list")) {
                                row.value = value;
                            }
                            continue;
                        }
                        if guarded_setting(d) {
                            row.base = if d["secret"] == true { revision } else { Some(value.clone()) };
                        }
                        if d["control"] == "slider" && row.slider.is_none() {
                            let focus = cx.focus_handle();
                            let blur = cx.on_focus_out(&focus, w, move |view, _, w, cx| {
                                view.commit_slider(i, w, cx);
                            });
                            row.slider = Some(SliderEdit {
                                focus,
                                dirty: false,
                                _blur: blur,
                            });
                        }
                        if row.value != value || written.contains_key(&i) || row.inputs.is_empty() {
                            row.value = value;
                            row.error = None;
                            row.inputs = controls::inputs(i, d, &row.value, locale.locale(), w, cx);
                        }
                    }
                }
                if !f.requested.is_empty() {
                    view.commit_preference_drafts(w, cx);
                }
                view.flush_plugin_preferences(w, cx);
                cx.notify();
            });
        }));
    }
}
