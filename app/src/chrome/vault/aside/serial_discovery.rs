use super::*;
use std::sync::Arc;

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) struct SerialPortFixture(pub(crate) Vec<SerialPortSummary>);

#[cfg(all(test, feature = "ui-tests"))]
impl gpui_kit::Global for SerialPortFixture {}

impl HostAsideInteractiveState {
    /// Match useSerialPortDiscovery. Only quick connect selects the first port.
    pub(crate) fn refresh_serial_ports(modal: bool, window: &mut Window, cx: &mut App) {
        let owner = window.window_handle().window_id();
        let surface = if modal {
            SerialOptionSurface::Modal
        } else {
            SerialOptionSurface::Aside
        };
        let request = Arc::new(());
        surface.update(owner, cx, |s| s.scan = Some(Arc::downgrade(&request)));
        #[cfg(all(test, feature = "ui-tests"))]
        let fixture = cx.try_global::<SerialPortFixture>().map(|f| f.0.clone());
        let scan = cx.background_executor().spawn(async move {
            #[cfg(all(test, feature = "ui-tests"))]
            if fixture.is_some() {
                return fixture;
            }
            list_serial_port_infos().ok()
        });
        window
            .spawn(cx, async move |cx| {
                let ports = scan.await;
                let _ = cx.update(|window, cx| {
                    Self::finish_serial_scan(request, ports, surface, window, cx);
                });
            })
            .detach();
    }

    fn finish_serial_scan(
        request: Arc<()>,
        ports: Option<Vec<SerialPortSummary>>,
        surface: SerialOptionSurface,
        window: &mut Window,
        cx: &mut App,
    ) {
        let owner = window.window_handle().window_id();
        let state = Self::snapshot(owner, cx);
        let current = surface.options(&state);
        if !current
            .scan
            .as_ref()
            .is_some_and(|pending| pending.ptr_eq(&Arc::downgrade(&request)))
        {
            return;
        }
        let select = matches!(surface, SerialOptionSurface::Modal)
            && current.selected_port.is_empty()
            && UiInputRegistry::value(owner, surface.device(), cx).is_empty()
            && current.open_menu != Some(AsideOpenMenu::SerialPort);
        if select {
            if let Some(first) = ports.as_ref().and_then(|items| items.first()) {
                UiInputRegistry::set_value(surface.device(), &first.port_name, window, cx);
                prefill_serial_label(&first.port_name, window, cx);
            }
        }
        surface.update(owner, cx, |s| {
            s.scan = None;
            if let Some(ports) = ports {
                if select {
                    if let Some(first) = ports.first() {
                        s.selected_port = first.port_name.clone();
                    }
                }
                s.ports = ports;
                s.port_active = -1;
            }
        });
    }
}

pub(super) fn prefill_serial_label(port: &str, window: &mut Window, cx: &mut App) {
    let owner = window.window_handle().window_id();
    if !port.is_empty() && UiInputRegistry::value(owner, KEY_SERIAL_MODAL_LABEL, cx).is_empty() {
        let name = port
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(port);
        UiInputRegistry::set_value(
            KEY_SERIAL_MODAL_LABEL,
            &format!("Serial: {name}"),
            window,
            cx,
        );
    }
}
