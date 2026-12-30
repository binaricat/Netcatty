use super::{metadata, Completion, Drive, Session};
use ironrdp_pdu::{encode_err, pdu_other_err, PduResult};
use ironrdp_rdpdr::pdu::efs::*;
use ironrdp_rdpdr::pdu::esc::{ReturnCode, ScardCall, ScardIoCtlCode};
use ironrdp_rdpdr::pdu::RdpdrPdu as Pdu;
use ironrdp_rdpdr::RdpdrBackend;
use ironrdp_svc::SvcMessage;

#[derive(Debug)]
pub(crate) struct Backend(pub std::sync::Arc<parking_lot::Mutex<Session>>);
ironrdp_core::impl_as_any!(Backend);

#[derive(Debug)]
pub(crate) struct DriveChannel(pub ironrdp_rdpdr::Rdpdr);
ironrdp_core::impl_as_any!(DriveChannel);
impl ironrdp_svc::SvcClientProcessor for DriveChannel {}

impl ironrdp_svc::SvcProcessor for DriveChannel {
    fn channel_name(&self) -> ironrdp_pdu::gcc::ChannelName {
        self.0.channel_name()
    }

    fn compression_condition(&self) -> ironrdp_svc::CompressionCondition {
        self.0.compression_condition()
    }

    fn process(&mut self, payload: &[u8]) -> PduResult<Vec<SvcMessage>> {
        let messages = self.0.process(payload)?;
        // IronRDP ignores IRPs after device removal. xrdp can still issue them
        // from cached inodes and blocks FUSE until it receives a completion.
        if !messages.is_empty() {
            return Ok(messages);
        }
        let mut src = ironrdp_core::ReadCursor::new(payload);
        use ironrdp_rdpdr::pdu::{PacketId, SharedHeader};
        let Ok(SharedHeader {
            packet_id: PacketId::CoreDeviceIoRequest,
            ..
        }) = SharedHeader::decode(&mut src)
        else {
            return Ok(messages);
        };
        let Ok(header) = DeviceIoRequest::decode(&mut src) else {
            return Ok(messages);
        };
        if !matches!(
            header.major_function,
            MajorFunction::Read
                | MajorFunction::Create
                | MajorFunction::Close
                | MajorFunction::Write
        ) {
            return Ok(messages);
        }
        if let Ok(request) = ServerDriveIoRequest::decode(header, &mut src) {
            // An empty grant table can only return a denial, never reopen a file.
            return Ok(vec![SvcMessage::from(
                Session::default().response(request)?,
            )]);
        }
        Ok(messages)
    }
}

fn extract_dir_pattern(path: &str) -> String {
    let trimmed = path.trim_matches(['/', '\\']);
    if trimmed.is_empty() {
        return "*".to_owned();
    }
    let last = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    if last.is_empty() || last == "*.*" {
        "*".to_owned()
    } else {
        last.to_owned()
    }
}

pub(super) fn wildcard_match(pattern: &str, name: &str) -> bool {
    if pattern == "*" || pattern == "*.*" {
        return true;
    }
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let s: Vec<char> = name.to_ascii_lowercase().chars().collect();
    let (mut pi, mut si) = (0usize, 0usize);
    let (mut star_pi, mut star_si) = (None, 0usize);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            pi += 1;
            star_si = si;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_si += 1;
            si = star_si;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

impl Drive {
    fn enumerate(
        &mut self,
        req: &ServerDriveQueryDirectoryRequest,
    ) -> Result<FileInformationClass, NtStatus> {
        let id = req.device_io_request.file_id;
        let file = self.files.get(&id).ok_or(NtStatus::ACCESS_DENIED)?;
        if req.initial_query != 0 {
            self.directories.remove(&id);
            let pattern = extract_dir_pattern(&req.path);
            self.dir_patterns.insert(id, pattern);
            #[cfg(windows)]
            {
                if !file.metadata().is_ok_and(|m| m.is_dir()) {
                    return Err(NtStatus::ACCESS_DENIED);
                }
                let path = self.file_paths.get(&id).ok_or(NtStatus::ACCESS_DENIED)?;
                self.directories.insert(id, self.share.entries(path).map_err(|_| NtStatus::ACCESS_DENIED)?);
            }
            #[cfg(unix)]
            self.directories.insert(
                id,
                rustix::fs::Dir::read_from(file).map_err(|_| NtStatus::ACCESS_DENIED)?,
            );
        }
        let pattern = self
            .dir_patterns
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "*".to_owned());
        let dir_rel = self.file_paths.get(&id).cloned().unwrap_or_default();
        let dir = self
            .directories
            .get_mut(&id)
            .ok_or(NtStatus::ACCESS_DENIED)?;
        for entry in dir {
            let entry = entry.map_err(|_| NtStatus::ACCESS_DENIED)?;
            #[cfg(windows)]
            let file_name = entry.file_name();
            #[cfg(windows)]
            let Some(name) = file_name.to_str() else { continue };
            #[cfg(unix)]
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if name.contains(['\\', ':']) || name == "." || name == ".." {
                continue;
            }
            if !wildcard_match(&pattern, name) {
                continue;
            }
            let entry_rel = if dir_rel.is_empty() {
                name.to_owned()
            } else {
                format!("{dir_rel}/{name}")
            };
            let Ok(meta) = self.share.stat_entry(&entry_rel) else {
                continue;
            };
            let (size, allocation_size) = metadata::sizes(&meta);
            let basic = metadata::basic(&meta, name, self.share.read_only);
            let attrs = basic.file_attributes;
            return match req.file_info_class_lvl {
                FileInformationClassLevel::FILE_NAMES_INFORMATION => {
                    Ok(FileNamesInformation::new(name.into()).into())
                }
                FileInformationClassLevel::FILE_BOTH_DIRECTORY_INFORMATION => {
                    let mut info = FileBothDirectoryInformation::new(
                        basic.creation_time,
                        basic.last_access_time,
                        basic.last_write_time,
                        basic.change_time,
                        size,
                        attrs,
                        name.into(),
                    );
                    info.allocation_size = allocation_size;
                    Ok(info.into())
                }
                FileInformationClassLevel::FILE_FULL_DIRECTORY_INFORMATION => {
                    Ok(FileInformationClass::FullDirectory(
                        FileFullDirectoryInformation {
                            next_entry_offset: 0,
                            file_index: 0,
                            creation_time: basic.creation_time,
                            last_access_time: basic.last_access_time,
                            last_write_time: basic.last_write_time,
                            change_time: basic.change_time,
                            end_of_file: size,
                            allocation_size,
                            file_attributes: attrs,
                            ea_size: 0,
                            file_name: name.into(),
                        },
                    ))
                }
                FileInformationClassLevel::FILE_DIRECTORY_INFORMATION => {
                    Ok(FileInformationClass::Directory(FileDirectoryInformation {
                        next_entry_offset: 0,
                        file_index: 0,
                        creation_time: basic.creation_time,
                        last_access_time: basic.last_access_time,
                        last_write_time: basic.last_write_time,
                        change_time: basic.change_time,
                        end_of_file: size,
                        allocation_size,
                        file_attributes: attrs,
                        file_name: name.into(),
                    }))
                }
                _ => Err(NtStatus::NOT_SUPPORTED),
            };
        }
        Err(NtStatus::NO_MORE_FILES)
    }

    fn query_volume_info(
        &self,
        device_id: u32,
        lvl: FileSystemInformationClassLevel,
    ) -> Result<FileSystemInformationClass, NtStatus> {
        let stat = self.share.statvfs().map_err(|_| NtStatus::ACCESS_DENIED)?;
        let block_size = (stat.f_frsize as u32).max(512);
        let total_units = stat.f_blocks as i64;
        let avail_units = stat.f_bavail as i64;
        match lvl {
            FileSystemInformationClassLevel::FILE_FS_VOLUME_INFORMATION => {
                Ok(FileSystemInformationClass::FileFsVolumeInformation(
                    FileFsVolumeInformation {
                        volume_creation_time: self.share.open_dir("").ok()
                            .and_then(|file| file.metadata().ok())
                            .map_or(0, |meta| metadata::creation_time(&meta)),
                        volume_serial_number: device_id,
                        supports_objects: 0u8.into(),
                        volume_label: self.name.clone(),
                    },
                ))
            }
            FileSystemInformationClassLevel::FILE_FS_SIZE_INFORMATION => {
                Ok(FileSystemInformationClass::FileFsSizeInformation(
                    FileFsSizeInformation {
                        total_alloc_units: total_units,
                        available_alloc_units: avail_units,
                        sectors_per_alloc_unit: 1,
                        bytes_per_sector: block_size,
                    },
                ))
            }
            FileSystemInformationClassLevel::FILE_FS_FULL_SIZE_INFORMATION => {
                Ok(FileSystemInformationClass::FileFsFullSizeInformation(
                    FileFsFullSizeInformation {
                        total_alloc_units: total_units,
                        caller_available_alloc_units: avail_units,
                        actual_available_alloc_units: stat.f_bfree as i64,
                        sectors_per_alloc_unit: 1,
                        bytes_per_sector: block_size,
                    },
                ))
            }
            FileSystemInformationClassLevel::FILE_FS_ATTRIBUTE_INFORMATION => {
                let mut fs_attrs = FileSystemAttributes::FILE_CASE_SENSITIVE_SEARCH
                    | FileSystemAttributes::FILE_CASE_PRESERVED_NAMES
                    | FileSystemAttributes::FILE_UNICODE_ON_DISK;
                if self.share.read_only {
                    fs_attrs |= FileSystemAttributes::FILE_READ_ONLY_VOLUME;
                }
                Ok(FileSystemInformationClass::FileFsAttributeInformation(
                    FileFsAttributeInformation {
                        file_system_attributes: fs_attrs,
                        max_component_name_len: 255,
                        file_system_name: "FAT32".into(),
                    },
                ))
            }
            FileSystemInformationClassLevel::FILE_FS_DEVICE_INFORMATION => {
                Ok(FileSystemInformationClass::FileFsDeviceInformation(
                    FileFsDeviceInformation {
                        device_type: 0x0000_0007,
                        characteristics: Characteristics::empty(),
                    },
                ))
            }
            _ => Err(NtStatus::NOT_SUPPORTED),
        }
    }

    fn set_information(&mut self, req: &ServerDriveSetInformationRequest) -> NtStatus {
        if self.share.read_only {
            return NtStatus::ACCESS_DENIED;
        }
        let file_id = req.device_io_request.file_id;
        if !self.files.contains_key(&file_id) {
            return NtStatus::ACCESS_DENIED;
        }
        match &req.set_buffer {
            FileInformationClass::Rename(rename) => {
                let Some(old_rel) = self.file_paths.get(&file_id).cloned() else {
                    return NtStatus::ACCESS_DENIED;
                };
                if old_rel.is_empty() {
                    return NtStatus::ACCESS_DENIED;
                }
                let replace = rename.replace_if_exists != Boolean::from(0u8);
                match self
                    .share
                    .rename_entry(&old_rel, &rename.file_name, replace)
                {
                    Ok(new_rel) => {
                        self.file_paths.insert(file_id, new_rel);
                        NtStatus::SUCCESS
                    }
                    Err(_) => NtStatus::ACCESS_DENIED,
                }
            }
            FileInformationClass::Disposition(disp) => {
                if disp.delete_pending != 0 {
                    self.delete_on_close.insert(file_id);
                } else {
                    self.delete_on_close.remove(&file_id);
                }
                NtStatus::SUCCESS
            }
            FileInformationClass::EndOfFile(eof) => {
                let Ok(len) = u64::try_from(eof.end_of_file) else {
                    return NtStatus::INVALID_PARAMETER;
                };
                match self.files.get(&file_id).and_then(|f| f.set_len(len).ok()) {
                    Some(()) => NtStatus::SUCCESS,
                    None => NtStatus::ACCESS_DENIED,
                }
            }
            // A preallocation hint must never change the end of file.
            FileInformationClass::Allocation(_) => NtStatus::SUCCESS,
            FileInformationClass::Basic(info) => metadata::set_basic(&self.files[&file_id], info),
            _ => NtStatus::NOT_SUPPORTED,
        }
    }
}

impl Session {
    pub(super) fn response(&mut self, request: ServerDriveIoRequest) -> PduResult<Pdu> {
        use ServerDriveIoRequest as Req;
        let header = match &request {
            Req::ServerCreateDriveRequest(r) => &r.device_io_request,
            Req::DeviceReadRequest(r) => &r.device_io_request,
            Req::DeviceWriteRequest(r) => &r.device_io_request,
            Req::DeviceCloseRequest(r) => &r.device_io_request,
            Req::ServerDriveQueryDirectoryRequest(r) => {
                let result = self
                    .drives
                    .get_mut(&r.device_io_request.device_id)
                    .ok_or(NtStatus::ACCESS_DENIED)
                    .and_then(|d| d.enumerate(r));
                return Ok(Pdu::ClientDriveQueryDirectoryResponse(
                    ClientDriveQueryDirectoryResponse {
                        device_io_reply: DeviceIoResponse::new(
                            r.device_io_request.clone(),
                            result.as_ref().err().copied().unwrap_or(NtStatus::SUCCESS),
                        ),
                        buffer: result.ok(),
                    },
                ));
            }
            Req::ServerDriveQueryInformationRequest(r) => {
                let h = &r.device_io_request;
                let buffer = self.drives.get(&h.device_id).and_then(|d| {
                    let meta = d.files.get(&h.file_id)?.metadata().ok()?;
                    match r.file_info_class_lvl {
                        FileInformationClassLevel::FILE_BASIC_INFORMATION => {
                            let name = d.file_paths.get(&h.file_id)?.rsplit('/').next()?;
                            Some(FileInformationClass::Basic(metadata::basic(&meta, name, d.share.read_only)))
                        }
                        FileInformationClassLevel::FILE_STANDARD_INFORMATION => {
                            let (end_of_file, allocation_size) = metadata::sizes(&meta);
                            Some(FileInformationClass::Standard(FileStandardInformation {
                                allocation_size,
                                end_of_file,
                                number_of_links: 1,
                                delete_pending: u8::from(d.delete_on_close.contains(&h.file_id))
                                    .into(),
                                directory: u8::from(meta.is_dir()).into(),
                            }))
                        }
                        _ => None,
                    }
                });
                let status = if buffer.is_some() {
                    NtStatus::SUCCESS
                } else {
                    NtStatus::ACCESS_DENIED
                };
                return Ok(Pdu::ClientDriveQueryInformationResponse(
                    ClientDriveQueryInformationResponse {
                        device_io_response: DeviceIoResponse::new(h.clone(), status),
                        buffer,
                    },
                ));
            }
            Req::ServerDriveSetInformationRequest(r) => {
                let status = self
                    .drives
                    .get_mut(&r.device_io_request.device_id)
                    .map(|d| d.set_information(r))
                    .unwrap_or(NtStatus::ACCESS_DENIED);
                if std::env::var_os("NETCATTY_TRACE_CREATE").is_some() {
                    match &r.set_buffer {
                        FileInformationClass::EndOfFile(eof) => eprintln!(
                            "RDPDR EOF length={} status={status:?}", eof.end_of_file
                        ),
                        FileInformationClass::Allocation(a) => eprintln!(
                            "RDPDR ALLOCATION length={} status={status:?}", a.allocation_size
                        ),
                        _ => eprintln!("RDPDR SET other status={status:?}"),
                    }
                }
                return Ok(Pdu::ClientDriveSetInformationResponse(
                    ClientDriveSetInformationResponse::new(r, status)
                        .map_err(|e| encode_err!(e))?,
                ));
            }
            Req::ServerDriveQueryVolumeInformationRequest(r) => {
                let result = self
                    .drives
                    .get(&r.device_io_request.device_id)
                    .ok_or(NtStatus::ACCESS_DENIED)
                    .and_then(|d| {
                        d.query_volume_info(
                            r.device_io_request.device_id,
                            r.fs_info_class_lvl.clone(),
                        )
                    });
                let status = result.as_ref().err().copied().unwrap_or(NtStatus::SUCCESS);
                return Ok(Pdu::ClientDriveQueryVolumeInformationResponse(
                    ClientDriveQueryVolumeInformationResponse::new(
                        r.device_io_request.clone(),
                        status,
                        result.ok(),
                    ),
                ));
            }
            Req::DeviceFlushBuffersRequest(r) => {
                let h = &r.device_io_request;
                let status = self
                    .drives
                    .get(&h.device_id)
                    .and_then(|d| d.files.get(&h.file_id))
                    .map(|f| {
                        if f.sync_all().is_ok() {
                            NtStatus::SUCCESS
                        } else {
                            NtStatus::ACCESS_DENIED
                        }
                    })
                    .unwrap_or(NtStatus::ACCESS_DENIED);
                return Ok(Pdu::DeviceFlushBuffersResponse(
                    DeviceFlushBuffersResponse {
                        device_io_response: DeviceIoResponse::new(h.clone(), status),
                    },
                ));
            }
            _ => return Err(pdu_other_err!("unsupported shared drive request")),
        }
        .clone();
        if let Req::ServerCreateDriveRequest(req) = &request {
            let result = self.open_request(req);
            if std::env::var_os("NETCATTY_TRACE_CREATE").is_some() {
                eprintln!(
                    "RDPDR CREATE device={} {:?} {:?} {:?} success={}",
                    header.device_id,
                    req.desired_access,
                    req.create_disposition,
                    req.create_options,
                    result.is_ok()
                );
            }
            let status = match &result {
                Ok(_) => NtStatus::SUCCESS,
                Err(super::PathJailError::Collision) => NtStatus::OBJECT_NAME_COLLISION,
                // xrdp probes attributes before an exclusive create.
                Err(super::PathJailError::NotFound)
                    if req
                        .desired_access
                        .contains(DesiredAccess::FILE_READ_ATTRIBUTES)
                        && !req
                            .desired_access
                            .contains(DesiredAccess::FILE_READ_DATA_OR_FILE_LIST_DIRECTORY) =>
                {
                    NtStatus::NO_SUCH_FILE
                }
                Err(super::PathJailError::NotFound) => {
                    NtStatus::from(super::super::STATUS_OBJECT_NAME_NOT_FOUND)
                }
                Err(_) => NtStatus::ACCESS_DENIED,
            };
            let (file_id, information) = result.unwrap_or((0, Information::empty()));
            return Ok(Pdu::DeviceCreateResponse(DeviceCreateResponse {
                device_io_reply: DeviceIoResponse::new(header, status),
                file_id,
                information,
            }));
        }
        let major = header.major_function;
        let result = self.dispatch(request);
        let status = if result.is_ok() {
            NtStatus::SUCCESS
        } else {
            NtStatus::ACCESS_DENIED
        };
        let reply = DeviceIoResponse::new(header, status);
        Ok(match u32::from(major) {
            2 => Pdu::DeviceCloseResponse(DeviceCloseResponse {
                device_io_response: reply,
            }),
            3 => Pdu::DeviceReadResponse(DeviceReadResponse {
                device_io_reply: reply,
                read_data: match result {
                    Ok(Completion::Read(data)) => data,
                    _ => vec![],
                },
            }),
            4 => Pdu::DeviceWriteResponse(DeviceWriteResponse {
                device_io_reply: reply,
                length: match result {
                    Ok(Completion::Written(n)) => n as u32,
                    _ => 0,
                },
            }),
            _ => return Err(pdu_other_err!("invalid shared drive operation")),
        })
    }
}

impl RdpdrBackend for Backend {
    fn add_drive(&mut self, id: u32) -> PduResult<()> {
        if !self.0.lock().drives.contains_key(&id) {
            return Err(pdu_other_err!("drive revoked"));
        }
        Ok(())
    }
    fn reset(&mut self) -> PduResult<()> {
        for d in self.0.lock().drives.values_mut() {
            d.files.clear();
            d.directories.clear();
        }
        Ok(())
    }
    fn remove_drive(&mut self, id: u32) -> PduResult<Vec<SvcMessage>> {
        self.0.lock().revoke(id);
        Ok(vec![])
    }
    fn handle_server_device_announce_response(
        &mut self,
        pdu: ServerDeviceAnnounceResponse,
    ) -> PduResult<()> {
        if pdu.result_code != NtStatus::SUCCESS {
            self.0.lock().revoke(pdu.device_id);
        }
        Ok(())
    }
    fn handle_scard_call(
        &mut self,
        req: DeviceControlRequest<ScardIoCtlCode>,
        call: ScardCall,
    ) -> PduResult<Vec<SvcMessage>> {
        Ok(vec![SvcMessage::from(Pdu::DeviceControlResponse(
            call.error_response(req, ReturnCode::NoService),
        ))])
    }
    fn handle_drive_io_request(&mut self, req: ServerDriveIoRequest) -> PduResult<Vec<SvcMessage>> {
        Ok(vec![SvcMessage::from(self.0.lock().response(req)?)])
    }
}
