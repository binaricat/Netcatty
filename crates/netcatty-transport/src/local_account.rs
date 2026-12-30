//! Unix account names shared by local file listings and SSH path expansion.
pub(crate) fn current() -> &'static (u32, Option<String>) {
    static CURRENT: std::sync::OnceLock<(u32, Option<String>)> = std::sync::OnceLock::new();
    CURRENT.get_or_init(|| {
        let uid = rustix::process::geteuid().as_raw();
        (uid, passwd_name(uid))
    })
}

pub(crate) fn passwd_name(uid: u32) -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    // SAFETY: the result and password struct have writable storage and the
    // backing buffer stays alive until the name has been copied.
    let rc = unsafe {
        libc::getpwuid_r(uid, pwd.as_mut_ptr(), buf.as_mut_ptr(), buf.len(), &mut result)
    };
    if rc != 0 || result.is_null() {
        return None;
    }
    // SAFETY: getpwuid_r succeeded and returned an entry backed by buf.
    let name = unsafe { std::ffi::CStr::from_ptr((*result).pw_name) };
    name.to_str().ok().map(str::to_owned)
}
