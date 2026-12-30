//! RDPDR create dispositions. Never use O_TRUNC: validate the opened handle first.
use super::super::parse_and_validate_relative_path;
use super::{next_id, OpenMode, PathJailError, Session};
use ironrdp_rdpdr::pdu::efs::{
    CreateDisposition as D, CreateOptions as O, DesiredAccess as A, DeviceCreateRequest,
    Information as I,
};
use std::fs::File;
use PathJailError::{Collision, Denied, NotFound};

impl Session {
    pub(super) fn open_request(
        &mut self,
        req: &DeviceCreateRequest,
    ) -> Result<(u32, I), PathJailError> {
        let drive = self.drive(req.device_io_request.device_id)?;
        let name = parse_and_validate_relative_path(Some(&req.path))?.rel_path;
        let root = name.is_empty();
        let directory = root || req.create_options.contains(O::FILE_DIRECTORY_FILE);
        let file_only = req.create_options.contains(O::FILE_NON_DIRECTORY_FILE);
        let options = O::FILE_DIRECTORY_FILE
            | O::FILE_NON_DIRECTORY_FILE
            | O::FILE_SYNCHRONOUS_IO_NONALERT
            | O::FILE_SYNCHRONOUS_IO_ALERT
            | O::FILE_SEQUENTIAL_ONLY
            | O::FILE_RANDOM_ACCESS;
        if drive.files.len() >= 256
            || (file_only && directory)
            || req.create_options.bits() & !options.bits() != 0
        {
            return Err(Denied);
        }
        let disposition = &req.create_disposition;
        let (create, existing, truncate) = match *disposition {
            D::FILE_OPEN => (false, true, false),
            D::FILE_CREATE if !root => (true, false, false),
            D::FILE_OPEN_IF => (true, true, false),
            D::FILE_OVERWRITE if !directory => (false, true, true),
            D::FILE_OVERWRITE_IF | D::FILE_SUPERSEDE if !directory => (true, true, true),
            _ => return Err(Denied),
        };
        let access = &req.desired_access;
        let read = A::GENERIC_READ | A::FILE_READ_DATA_OR_FILE_LIST_DIRECTORY;
        let write = A::GENERIC_WRITE | A::FILE_WRITE_DATA_OR_FILE_ADD_FILE;
        let metadata = A::FILE_READ_ATTRIBUTES
            | A::READ_CONTROL
            | A::SYNCHRONIZE
            | A::FILE_READ_EA
            | A::DELETE
            | A::FILE_WRITE_ATTRIBUTES
            | A::FILE_WRITE_EA;
        let full = A::GENERIC_ALL | A::MAXIMUM_ALLOWED;
        let append = A::FILE_APPEND_DATA_OR_FILE_ADD_SUBDIRECTORY;
        // xrdp requests WRITE_DAC on exclusive creates. No ACL operations are granted.
        let xrdp = !existing && access.bits() == 0x0016_019f;
        if access.is_empty()
            || (!xrdp
                && access.bits()
                    & !(read.bits() | write.bits() | metadata.bits() | full.bits() | append.bits())
                    != 0)
        {
            return Err(Denied);
        }
        let read_only = drive.share.read_only;
        let maximum = access.contains(A::MAXIMUM_ALLOWED);
        let writable = access.intersects(write)
            || truncate
            || access.contains(A::GENERIC_ALL)
            || (maximum && !read_only);
        if (access.intersects(append) && !writable)
            || (read_only && (writable || !existing || access.contains(A::DELETE)))
        {
            return Err(Denied);
        }
        let readable = access.intersects(read) || access.intersects(full);
        let mode = match (readable, writable) {
            (true, true) => OpenMode::ReadWrite,
            (false, true) => OpenMode::Write,
            // xrdp opens a separate metadata-only handle for utime.
            #[cfg(windows)]
            (false, false) if access.contains(A::FILE_WRITE_ATTRIBUTES) => OpenMode::WriteAttributes,
            _ => OpenMode::Read,
        };
        let share = &drive.share;
        let new = || {
            if directory {
                share.create_dir(&name)
            } else {
                share.open_file(
                    &name,
                    if readable {
                        OpenMode::CreateReadWrite
                    } else {
                        OpenMode::Create
                    },
                )
            }
        };
        let current = || {
            if directory {
                return share.open_dir(&name);
            }
            let file = share.open_file(&name, mode);
            match file {
                Err(Denied) if maximum && !truncate => {
                    share.open_file(&name, OpenMode::Read).or_else(|err| {
                        if file_only {
                            Err(err)
                        } else {
                            share.open_dir(&name)
                        }
                    })
                }
                Err(Denied) if !writable && !file_only => share.open_dir(&name),
                result => result,
            }
        };
        // Reserve the ID before any side effect. Missing targets use exclusive creation,
        // so a concurrent creator cannot turn an open-if into a destructive overwrite.
        let id = next_id()?;
        let (file, info) = if !existing {
            (new()?, I::FILE_CREATED)
        } else {
            let opened = match current() {
                Err(NotFound) if create && !read_only => match new() {
                    Ok(file) => Ok((file, true)),
                    Err(Collision) => current().map(|file| (file, false)),
                    Err(err) => Err(err),
                },
                result => result.map(|file| (file, false)),
            }?;
            finish_open(opened, disposition, truncate)?
        };
        drive.files.insert(id, file);
        drive.file_paths.insert(id, name);
        Ok((id, info))
    }
}

fn finish_open(
    (file, created): (File, bool),
    disposition: &D,
    truncate: bool,
) -> Result<(File, I), PathJailError> {
    let info = if created {
        I::FILE_CREATED
    } else if truncate {
        // Both platforms already rejected reparse points, symlinks and multiple links.
        file.set_len(0).map_err(|_| Denied)?;
        if *disposition == D::FILE_SUPERSEDE {
            I::FILE_SUPERSEDED
        } else {
            I::FILE_OVERWRITTEN
        }
    } else {
        I::FILE_OPENED
    };
    Ok((file, info))
}
