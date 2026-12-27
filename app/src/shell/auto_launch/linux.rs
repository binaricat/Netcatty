use super::*;

fn paths() -> Result<Option<(PathBuf, PathBuf)>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // stage-native-app.py lays out the executable beside its resources.
    let Some(base) = exe.parent() else {
        return Ok(None);
    };
    if !base
        .join("resources/licenses/JetBrainsMono/OFL.txt")
        .is_file()
    {
        return Ok(None);
    }
    let xdg = std::env::var_os("XDG_CONFIG_HOME");
    let home = dirs::home_dir();
    let dir = autostart_dir_with_env(xdg.as_deref(), home.as_deref())
        .ok_or_else(|| "Could not resolve XDG autostart directory".to_string())?;
    Ok(Some((dir, exe)))
}

pub(super) fn read() -> Result<Option<bool>, String> {
    let Some((dir, exe)) = paths()? else {
        return Ok(None);
    };
    entry_enabled(&dir, &exe).map(Some)
}

pub(super) fn write(enabled: bool) -> Result<(), String> {
    let (dir, exe) = paths()?.ok_or_else(|| UNSUPPORTED.to_owned())?;
    set_auto_launch_in_dir(&dir, &exe, enabled)
}
