use netcatty_domain::models::{Host, SerialConfig as Device, SerialFlowControl, SerialParity};
use netcatty_transport::types::{SerialConfig, SerialFlowControl as Flow, SerialParity as Parity, SerialStopBits};

use super::vault_runtime::VaultRuntime;

pub(crate) fn configure_host_login(
    config: &mut SerialConfig,
    host: &Host,
    vault: Option<&VaultRuntime>,
) -> Result<(), String> {
    let password = match vault {
        Some(vault) => vault.host_serial_password(host).map_err(|error| error.to_string())?,
        None => host.password.clone(),
    };
    if netcatty_domain::credentials::is_encrypted_credential_placeholder(password.as_deref()) {
        return Err("Saved credentials cannot be decrypted on this device. Please re-enter and save them again.".into());
    }
    config.auto_login_password = password;
    config.auto_login_username = Some(host.username.clone()).filter(|username| !username.trim().is_empty());
    config.terminal_charset.clone_from(&host.charset);
    config.startup_command.clone_from(&host.startup_command);
    Ok(())
}

pub(crate) fn apply(config: &mut SerialConfig, device: &Device) -> Result<(), &'static str> {
    config.port_name = device.path.clone();
    config.baud_rate = device.baud_rate;
    config.data_bits = device.data_bits.unwrap_or(8);
    config.stop_bits = match device.stop_bits {
        #[cfg(windows)]
        Some(1.5) => SerialStopBits::OneAndHalf,
        #[cfg(not(windows))]
        Some(1.5) => return Err("Failed to open serial port: Invalid stop bits setting 2"),
        Some(2.) => SerialStopBits::Two,
        _ => SerialStopBits::One,
    };
    config.parity = match device.parity {
        Some(SerialParity::Odd) => Parity::Odd,
        Some(SerialParity::Even) => Parity::Even,
        #[cfg(windows)]
        Some(SerialParity::Mark) => Parity::Mark,
        #[cfg(not(windows))]
        Some(SerialParity::Mark) => return Err("Failed to open serial port: Invalid parity setting 2"),
        #[cfg(windows)]
        Some(SerialParity::Space) => Parity::Space,
        #[cfg(not(windows))]
        Some(SerialParity::Space) => return Err("Failed to open serial port: Invalid parity setting 5"),
        _ => Parity::None,
    };
    config.flow_control = match device.flow_control {
        Some(SerialFlowControl::RtsCts) => Flow::Hardware,
        Some(SerialFlowControl::XonXoff) => Flow::Software,
        _ => Flow::None,
    };
    config.local_echo = device.local_echo.unwrap_or(false);
    config.byte_oriented_backspace = device.byte_oriented_backspace.unwrap_or(false);
    config.line_mode = device.line_mode;
    config.backspace_behavior = device.backspace_behavior.as_deref()
        .filter(|behavior| matches!(*behavior, "default" | "ctrl-h"))
        .map(str::to_owned);
    Ok(())
}

pub(crate) fn configure_backspace(config: &mut SerialConfig, host: Option<&Host>) {
    let behavior = config.backspace_behavior.as_deref()
        .or_else(|| host.and_then(|host| host.serial_config.as_ref()?.backspace_behavior.as_deref())
            .filter(|behavior| matches!(*behavior, "default" | "ctrl-h")))
        .or_else(|| host.and_then(|host| host.backspace_behavior.as_deref()));
    config.effective_backspace_ctrl_h = behavior == Some("ctrl-h");
}

pub(crate) fn snapshot(config: &SerialConfig) -> Device {
    Device {
        path: config.port_name.clone(),
        baud_rate: config.baud_rate,
        data_bits: Some(config.data_bits),
        stop_bits: Some(match config.stop_bits {
            SerialStopBits::One => 1.,
            #[cfg(windows)]
            SerialStopBits::OneAndHalf => 1.5,
            SerialStopBits::Two => 2.,
        }),
        parity: Some(match config.parity {
            Parity::Odd => SerialParity::Odd,
            Parity::Even => SerialParity::Even,
            #[cfg(windows)]
            Parity::Mark => SerialParity::Mark,
            #[cfg(windows)]
            Parity::Space => SerialParity::Space,
            Parity::None => SerialParity::None,
        }),
        flow_control: Some(match config.flow_control {
            Flow::Hardware => SerialFlowControl::RtsCts,
            Flow::Software => SerialFlowControl::XonXoff,
            Flow::None => SerialFlowControl::None,
        }),
        local_echo: Some(config.local_echo),
        line_mode: config.line_mode,
        backspace_behavior: config.backspace_behavior.clone(),
        byte_oriented_backspace: Some(config.byte_oriented_backspace),
        extras: Default::default(),
    }
}
