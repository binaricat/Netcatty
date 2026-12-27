//! serialport exposes only none/even/odd parity and one/two stop bits.
//! Keep the rest of its DCB intact when applying Windows-specific framing.
use super::*;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Devices::Communication::{
    GetCommState, SetCommState, DCB, MARKPARITY, ONE5STOPBITS, SPACEPARITY,
};

pub(super) fn apply_extended_framing(
    port: &serialport::COMPort,
    config: &SerialConfig,
) -> std::io::Result<()> {
    let parity = match config.parity {
        SerialParity::Mark => Some(MARKPARITY),
        SerialParity::Space => Some(SPACEPARITY),
        _ => None,
    };
    let half = config.stop_bits == SerialStopBits::OneAndHalf;
    if parity.is_none() && !half {
        return Ok(());
    }
    let mut dcb = DCB {
        DCBlength: std::mem::size_of::<DCB>() as u32,
        ..Default::default()
    };
    let handle = port.as_raw_handle();
    // SAFETY: port owns the handle during both calls and dcb is initialized and writable.
    if unsafe { GetCommState(handle, &mut dcb) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    if let Some(value) = parity {
        dcb.Parity = value;
    }
    if half {
        dcb.StopBits = ONE5STOPBITS;
    }
    // SAFETY: the borrowed port and initialized DCB remain valid through this call.
    if unsafe { SetCommState(handle, &dcb) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
