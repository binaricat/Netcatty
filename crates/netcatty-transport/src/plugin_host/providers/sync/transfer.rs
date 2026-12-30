use super::*;

// SyncLimits in the public contract. Send one bounded chunk per guest read.
pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
pub(super) const INLINE_BYTES: usize = 90 * 1024;
pub(super) const WINDOW_BYTES: usize = 256 * 1024;

pub(super) enum Transfer {
    Input { bytes: Vec<u8>, offset: usize },
    Output { bytes: Vec<u8>, ended: bool },
    Failed,
}

impl Transfer {
    pub(super) fn input(bytes: Vec<u8>) -> Self {
        Self::Input { bytes, offset: 0 }
    }

    pub(super) fn output() -> Self {
        Self::Output {
            bytes: Vec::new(),
            ended: false,
        }
    }

    pub(super) fn finish_write(&self) -> Outcome<()> {
        match self {
            Self::Input { bytes, offset } if bytes.len() == *offset => Ok(()),
            _ => Err(invalid("Incomplete sync input")),
        }
    }

    pub(super) fn finish_read(&mut self, result: Value) -> Outcome<Option<PluginSyncObject>> {
        let Self::Output { mut bytes, ended } = std::mem::replace(self, Self::Failed) else {
            return Err(invalid("Rejected sync output"));
        };
        if result["streamed"] == true {
            if !ended {
                return Err(invalid("Incomplete sync stream"));
            }
        } else {
            if !bytes.is_empty() {
                return Err(invalid("Unexpected sync stream"));
            }
            if result["found"] == false {
                return Ok(None);
            }
            let data = result["data"]
                .as_str()
                .ok_or_else(|| invalid("Missing sync data"))?;
            if data.len() > INLINE_BYTES.div_ceil(3) * 4 {
                return Err(invalid("Inline sync object too large"));
            }
            bytes = STANDARD
                .decode(data)
                .map_err(|_| invalid("Invalid sync data"))?;
        }
        if result["byteLength"].as_u64() != Some(bytes.len() as u64) {
            return Err(invalid("Incorrect sync object length"));
        }
        Ok(Some(PluginSyncObject {
            bytes,
            revision: result["revision"].as_str().map(str::to_owned),
            content_type: result["contentType"].as_str().map(str::to_owned),
        }))
    }

    fn fail<T>(&mut self) -> Outcome<T> {
        // A handler may catch a rejected write and try to return success.
        *self = Self::Failed;
        Err(invalid("Invalid sync transfer"))
    }
}

impl Streams for Transfer {
    fn read(&mut self) -> Outcome<Option<Vec<u8>>> {
        let Self::Input { bytes, offset } = self else {
            return self.fail();
        };
        if *offset == bytes.len() {
            return Ok(None);
        }
        let end = (*offset + 64 * 1024).min(bytes.len());
        let chunk = bytes[*offset..end].to_vec();
        *offset = end;
        Ok(Some(chunk))
    }

    fn write(&mut self, chunk: &[u8]) -> Outcome<()> {
        let Self::Output {
            bytes,
            ended: false,
        } = self
        else {
            return self.fail();
        };
        if chunk.is_empty() || chunk.len() > MAX_BYTES - bytes.len() {
            return self.fail();
        }
        // Avoid geometric growth past the protocol limit for irregular chunks.
        if bytes.len() + chunk.len() > bytes.capacity() {
            let target = (bytes.capacity() * 2)
                .max(bytes.len() + chunk.len())
                .min(MAX_BYTES);
            if bytes.try_reserve_exact(target - bytes.len()).is_err() {
                return self.fail();
            }
        }
        bytes.extend_from_slice(chunk);
        Ok(())
    }

    fn end(&mut self) -> Outcome<()> {
        let Self::Output { ended, .. } = self else {
            return self.fail();
        };
        *ended = true;
        Ok(())
    }
}
