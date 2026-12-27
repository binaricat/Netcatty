use russh_sftp::protocol::{
    File, FileAttributes, Handle, Name, SftpHandle, SftpString, Status, StatusCode,
};

#[derive(Clone)]
pub(super) struct Directory(pub(super) async_channel::Sender<String>);

impl russh_sftp::server::Handler for Directory {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn realpath(&mut self, id: u32, _: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::new("/home", FileAttributes::empty())],
        })
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        self.0
            .try_send(String::from_utf8(path.as_bytes().to_vec()).unwrap())
            .unwrap();
        if path.as_bytes() == b"/removed" {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle {
            id,
            handle: path.into(),
        })
    }

    async fn readdir(&mut self, _: u32, _: SftpHandle) -> Result<Name, StatusCode> {
        Err(StatusCode::Eof)
    }

    async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        })
    }
}
