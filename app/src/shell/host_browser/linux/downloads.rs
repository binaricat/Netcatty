use super::{api, text, NativeHostBrowser, Ptr, Str, NIL, PAGES};
use netcatty_transport::host_browser::BrowserDownload;
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::CString,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    rc::Weak,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Downloads {
    owner: RefCell<Option<Owner>>,
    started: Cell<bool>,
}
#[derive(Clone)]
struct Owner {
    profile: PathBuf,
    host: String,
    directory: PathBuf,
    staging: PathBuf,
}
struct Transfer {
    owner: Owner,
    view: Ptr,
    row: Value,
    stage: PathBuf,
}
thread_local! {
    static ACTIVE: RefCell<HashMap<Ptr,Transfer>>=RefCell::new(HashMap::new());
}

impl NativeHostBrowser {
    pub(in super::super) fn configure_downloads(
        &self,
        profile: &Path,
        host: &str,
        directory: &Path,
        staging: &Path,
    ) {
        if let Ok(p) = &self.0 {
            p.downloads.owner.replace(Some(Owner {
                profile: profile.into(),
                host: host.into(),
                directory: directory.into(),
                staging: staging.into(),
            }));
        }
    }
    pub(in super::super) fn take_download_started(&self) -> bool {
        self.0
            .as_ref()
            .is_ok_and(|p| p.downloads.started.replace(false))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn history(profile: &Path) -> io::Result<Vec<Value>> {
    match fs::read(profile.join("host-browser-downloads.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}
fn save(profile: &Path, rows: &[Value]) {
    let path = profile.join("host-browser-downloads.json");
    if let Err(e) = crate::runtime::settings_runtime::write_atomic_checked(
        &path,
        &serde_json::to_vec(rows).unwrap(),
        || true,
    ) {
        eprintln!("Could not save browser downloads: {e}");
    }
}
pub(in super::super) fn browser_download_rows(profile: &Path, host: &str) -> Vec<BrowserDownload> {
    let mut rows = history(profile).unwrap_or_default();
    ACTIVE.with_borrow(|items| {
        for (download, t) in items {
            if t.owner.profile == profile && t.owner.host == host {
                let mut row = t.row.clone();
                row["received"] = json!(unsafe {
                    (api().unwrap().webkit_download_get_received_data_length)(*download)
                });
                rows.insert(0, row);
            }
        }
    });
    rows.into_iter()
        .filter(|r| r["hostId"] == host)
        .filter_map(|mut r| {
            r["missing"] = json!(
                r["status"] == "completed"
                    && !r["savePath"]
                        .as_str()
                        .is_some_and(|s| Path::new(s).is_file())
            );
            serde_json::from_value(r).ok()
        })
        .collect()
}
pub(in super::super) fn browser_download_command(profile: &Path, host: &str, cmd: &str, id: &str) {
    if cmd == "cancel" {
        let item = ACTIVE.with_borrow(|a| {
            a.iter()
                .find(|(_, t)| {
                    t.owner.profile == profile && t.owner.host == host && t.row["id"] == id
                })
                .map(|(k, _)| *k)
        });
        if let Some(d) = item {
            cancel(d);
        }
    } else if let Ok(mut rows) = history(profile) {
        rows.retain(|r| {
            r["hostId"] != host || !(cmd == "clear" || cmd == "remove" && r["id"] == id)
        });
        save(profile, &rows);
    }
}
fn cancel(d: Ptr) {
    finish(d, "cancelled");
    unsafe {
        (api().unwrap().webkit_download_cancel)(d);
    }
}
pub(super) fn close(view: Ptr) {
    let items = ACTIVE.with_borrow(|a| {
        a.iter()
            .filter(|(_, t)| t.view == view)
            .map(|(k, _)| *k)
            .collect::<Vec<_>>()
    });
    for d in items {
        cancel(d);
    }
}

pub(super) unsafe extern "C" fn started(_: Ptr, d: Ptr, _: Ptr) {
    let g = api().unwrap();
    let view = (g.webkit_download_get_web_view)(d);
    let page = PAGES.with_borrow(|pages| {
        pages
            .iter()
            .filter_map(Weak::upgrade)
            .find(|p| p.view == view)
    });
    let Some(owner) = page
        .as_ref()
        .and_then(|p| p.downloads.owner.borrow().clone())
    else {
        (g.webkit_download_cancel)(d);
        return;
    };
    let id = uuid::Uuid::new_v4().to_string();
    let stage = owner.staging.join(&id);
    let url = text((g.webkit_uri_request_get_uri)((g
        .webkit_download_get_request)(
        d
    )));
    let row = json!({"id":id,"hostId":owner.host,"filename":"download","savePath":"","url":url,"status":"waiting","received":0,"total":0,"startedAt":now()});
    ACTIVE.with_borrow_mut(|items| {
        items.insert(
            d,
            Transfer {
                owner,
                view,
                row,
                stage,
            },
        )
    });
    page.unwrap().downloads.started.set(true);
    (g.g_signal_connect_data)(
        d,
        c"decide-destination".as_ptr(),
        destination as Ptr,
        NIL,
        NIL,
        0,
    );
    (g.g_signal_connect_data)(d, c"failed".as_ptr(), failed as Ptr, NIL, NIL, 0);
    (g.g_signal_connect_data)(d, c"finished".as_ptr(), finished as Ptr, NIL, NIL, 0);
}
unsafe extern "C" fn destination(d: Ptr, name: Str, _: Ptr) -> i32 {
    let g = api().unwrap();
    let path = ACTIVE.with_borrow_mut(|a| {
        let t = a.get_mut(&d)?;
        fs::create_dir_all(&t.owner.staging).ok()?;
        let name = text(name).replace('\\', "/");
        t.row["filename"] = json!(Path::new(&name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("download"));
        let response = (g.webkit_download_get_response)(d);
        t.row["total"] = json!((g.webkit_uri_response_get_content_length)(response));
        t.row["status"] = json!("progressing");
        CString::new(t.stage.as_os_str().as_bytes()).ok()
    });
    let uri = path.map_or(NIL, |p| {
        (g.g_filename_to_uri)(p.as_ptr(), std::ptr::null(), NIL)
    });
    if uri.is_null() {
        cancel(d);
    } else {
        (g.webkit_download_set_destination)(d, uri.cast());
        (g.g_free)(uri);
    }
    1
}
unsafe extern "C" fn failed(d: Ptr, _: Ptr, _: Ptr) {
    finish(d, "interrupted");
}
unsafe extern "C" fn finished(d: Ptr, _: Ptr) {
    finish(d, "completed");
}
fn publish(t: &Transfer) -> io::Result<PathBuf> {
    fs::create_dir_all(&t.owner.directory)?;
    let name = Path::new(t.row["filename"].as_str().unwrap());
    for i in 0u64.. {
        let mut dest = t.owner.directory.join(name);
        if i != 0 {
            let mut leaf = format!("{} ({i})", name.file_stem().unwrap().to_string_lossy());
            if let Some(ext) = name.extension() {
                leaf.push('.');
                leaf.push_str(&ext.to_string_lossy());
            }
            dest.set_file_name(leaf);
        }
        match fs::hard_link(&t.stage, &dest) {
            Ok(()) => return Ok(dest),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                let mut target = match fs::File::create_new(&dest) {
                    Ok(f) => f,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e),
                };
                if let Err(e) =
                    fs::File::open(&t.stage).and_then(|mut f| io::copy(&mut f, &mut target))
                {
                    let _ = fs::remove_file(&dest);
                    return Err(e);
                }
                return Ok(dest);
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}
fn finish(d: Ptr, mut status: &str) {
    let Some(mut t) = ACTIVE.with_borrow_mut(|a| a.remove(&d)) else {
        return;
    };
    t.row["received"] =
        json!(unsafe { (api().unwrap().webkit_download_get_received_data_length)(d) });
    if status == "completed" {
        if let Ok(path) = publish(&t) {
            t.row["filename"] = json!(path.file_name().unwrap().to_string_lossy());
            t.row["savePath"] = json!(path.to_string_lossy());
        } else {
            status = "interrupted";
        }
    }
    let _ = fs::remove_file(t.stage);
    t.row["status"] = json!(status);
    t.row["endedAt"] = json!(now());
    if let Ok(mut rows) = history(&t.owner.profile) {
        rows.insert(0, t.row);
        rows.truncate(500);
        save(&t.owner.profile, &rows);
    }
}
