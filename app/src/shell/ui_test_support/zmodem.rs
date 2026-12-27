use std::io::{Read, Write};
use zmodem2::{Action, Event, FileInfo, Position, Sender};

/// Drives a sender on the actual peer byte stream, including the final OO.
pub(in crate::shell) struct FileSender<Wire> {
    wire: Wire,
    sender: Sender,
    pending: Vec<u8>,
}

impl<Wire: Read + Write> FileSender<Wire> {
    pub(in crate::shell) fn new(mut wire: Wire) -> Self {
        let mut sender = Sender::new().unwrap();
        sender.set_streaming_window(1);
        let Action::WriteWire(request) = sender.poll() else {
            panic!("missing initial ZMODEM request");
        };
        wire.write_all(request).unwrap();
        let sent = request.len();
        sender.wire_written(sent);
        Self {
            wire,
            sender,
            pending: Vec::new(),
        }
    }

    pub(in crate::shell) fn send_file(
        &mut self,
        name: &[u8],
        bytes: &[u8],
        stop_after: Option<usize>,
    ) -> Option<usize> {
        let size = Position::new(bytes.len().try_into().unwrap());
        self.sender
            .start_file(FileInfo::new(name, Some(size)))
            .unwrap();
        loop {
            match self.sender.poll() {
                Action::WriteWire(packet) => {
                    self.wire.write_all(packet).unwrap();
                    let sent = packet.len();
                    self.sender.wire_written(sent);
                }
                Action::ReadFile { offset, max_len } => {
                    let offset = offset.get() as usize;
                    if stop_after.is_some_and(|limit| offset >= limit) {
                        return Some(offset);
                    }
                    let end = (offset + max_len).min(stop_after.unwrap_or(bytes.len()));
                    self.sender.submit_file(&bytes[offset..end]).unwrap();
                }
                Action::Event(Event::FileCompleted) => return None,
                Action::Idle => self.read_reply(),
                action => panic!("unexpected ZMODEM file action {action:?}"),
            }
        }
    }

    pub(in crate::shell) fn finish(mut self) -> Wire {
        self.sender.finish().unwrap();
        let mut finished = false;
        loop {
            match self.sender.poll() {
                Action::WriteWire(packet) => {
                    self.wire.write_all(packet).unwrap();
                    let sent = packet.len();
                    self.sender.wire_written(sent);
                }
                Action::Event(Event::SessionCompleted) => finished = true,
                Action::Idle if finished => return self.wire,
                Action::Idle => self.read_reply(),
                action => panic!("unexpected ZMODEM finish action {action:?}"),
            }
        }
    }

    fn read_reply(&mut self) {
        if self.pending.is_empty() {
            let mut input = [0; 4096];
            let read = self.wire.read(&mut input).unwrap();
            assert_ne!(read, 0, "receiver closed the transfer");
            self.pending.extend_from_slice(&input[..read]);
        }
        let consumed = self.sender.submit_wire(&self.pending).unwrap();
        assert_ne!(consumed, 0);
        self.pending.drain(..consumed);
    }
}
