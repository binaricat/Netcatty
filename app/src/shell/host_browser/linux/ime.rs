//! GPUI owns XIM / Wayland text input. Use WebKit's input method protocol so
//! preedit is displayed by the focused editor without inserting it as text.
use super::{gtk::*, Page};
use gpui_kit::*;
use std::{cell::Cell, ffi::CString, ops::Range, rc::Weak, sync::OnceLock};

#[derive(Default)]
struct State {
    marked: std::cell::RefCell<String>,
    caret: Cell<Bounds<Pixels>>,
}

unsafe fn state<'a>(context: Ptr) -> &'a State {
    &*(api().unwrap().g_object_get_data)(context, c"composition".as_ptr()).cast::<State>()
}
unsafe extern "C" fn release(data: Ptr) {
    drop(Box::from_raw(data.cast::<State>()));
}
unsafe extern "C" fn preedit(context: Ptr, text: *mut Str, lines: *mut Ptr, cursor: *mut u32) {
    let marked = state(context).marked.borrow();
    if !text.is_null() {
        *text = (api().unwrap().g_strdup)(CString::new(marked.as_str()).unwrap().as_ptr());
    }
    if !lines.is_null() {
        *lines = NIL;
    }
    if !cursor.is_null() {
        *cursor = marked.chars().count() as u32;
    }
}
unsafe extern "C" fn cursor(context: Ptr, x: i32, y: i32, w: i32, h: i32) {
    state(context).caret.set(Bounds::new(
        point(px(x as f32), px(y as f32)),
        size(px(w as f32), px(h as f32)),
    ));
}
unsafe extern "C" fn filter(_: Ptr, _: Ptr) -> i32 {
    0
}

// Public WebKitInputMethodContextClass fields following GObjectClass.
#[repr(C)]
struct Methods {
    signals: [Ptr; 5],
    enable: Ptr,
    get_preedit: Ptr,
    filter_key_event: Ptr,
    focus_in: Ptr,
    focus_out: Ptr,
    notify_cursor_area: Ptr,
}
unsafe extern "C" fn init(class: Ptr, _: Ptr) {
    let g = api().unwrap();
    let mut parent = TypeQuery::default();
    (g.g_type_query)((g.g_object_get_type)(), &mut parent);
    let methods = &mut *class.byte_add(parent.class_size as usize).cast::<Methods>();
    methods.get_preedit = preedit as Ptr;
    methods.filter_key_event = filter as Ptr;
    methods.notify_cursor_area = cursor as Ptr;
}

pub(super) struct Composition(Ptr);
impl Composition {
    pub(super) unsafe fn install(g: &Gtk, view: Ptr) -> Self {
        static TYPE: OnceLock<usize> = OnceLock::new();
        let id = TYPE.get_or_init(|| {
            let mut parent = TypeQuery::default();
            (g.g_type_query)((g.webkit_input_method_context_get_type)(), &mut parent);
            (g.g_type_register_static_simple)(
                parent.id,
                c"NetcattyInputMethod".as_ptr(),
                parent.class_size,
                init,
                parent.instance_size,
                NIL,
                0,
            )
        });
        let context = (g.g_object_new_with_properties)(*id, 0, NIL, NIL);
        (g.g_object_set_data_full)(
            context,
            c"composition".as_ptr(),
            Box::into_raw(Box::<State>::default()).cast(),
            release,
        );
        (g.webkit_web_view_set_input_method_context)(view, context);
        (g.g_object_unref)(context);
        Self(context)
    }
}

pub(super) struct Handler(pub Weak<Page>);
impl Handler {
    fn page(&self, w: &Window) -> Option<std::rc::Rc<Page>> {
        self.0.upgrade().filter(|p| {
            !p.hidden.get() && p.focus.borrow().as_ref().is_some_and(|f| f.is_focused(w))
        })
    }
}
impl InputHandler for Handler {
    fn selected_text_range(
        &mut self,
        _: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        let pos = self.marked_text_range(w, cx).unwrap_or_default().end;
        Some(UTF16Selection {
            range: pos..pos,
            reversed: false,
        })
    }
    fn marked_text_range(&mut self, w: &mut Window, _: &mut App) -> Option<Range<usize>> {
        let p = self.page(w)?;
        let n = unsafe { state(p.ime.0) }
            .marked
            .borrow()
            .encode_utf16()
            .count();
        (n > 0).then_some(0..n)
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        w: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        let p = self.page(w)?;
        let text: Vec<_> = unsafe { state(p.ime.0) }
            .marked
            .borrow()
            .encode_utf16()
            .collect();
        String::from_utf16(text.get(range)?).ok()
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        if text.is_empty() {
            return self.unmark_text(w, cx);
        }
        let Some(p) = self.page(w) else { return };
        unsafe {
            let ctx = p.ime.0;
            let emit = p.site.gtk.g_signal_emit_by_name;
            let marked = &state(ctx).marked;
            if marked.borrow().is_empty() {
                emit(ctx, c"preedit-started".as_ptr());
            }
            marked.replace(text.replace('\0', ""));
            emit(ctx, c"preedit-changed".as_ptr());
        }
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        let Some(p) = self.page(w) else { return };
        if let Ok(s) = CString::new(text) {
            unsafe {
                (p.site.gtk.g_signal_emit_by_name)(p.ime.0, c"committed".as_ptr(), s.as_ptr());
            }
        }
        self.unmark_text(w, cx);
    }
    fn unmark_text(&mut self, w: &mut Window, _: &mut App) {
        let Some(p) = self.page(w) else { return };
        unsafe {
            let ctx = p.ime.0;
            if !state(ctx).marked.take().is_empty() {
                (p.site.gtk.g_signal_emit_by_name)(ctx, c"preedit-finished".as_ptr());
            }
        }
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        w: &mut Window,
        _: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let p = self.page(w)?;
        let caret = unsafe { state(p.ime.0) }.caret.get();
        let scale = p.zoom.get() as f32;
        Some(Bounds::new(
            p.origin.get() + caret.origin / scale,
            caret.size / scale,
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }
}
