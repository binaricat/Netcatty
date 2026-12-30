/// What the transport actually learned when its terminal ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionExit {
    Exited(Option<i32>),
    IdleLogout(i32),
    RemoteSignal(String),
    RemoteClosedWithoutStatus,
    Unexpected,
}

impl SessionExit {
    pub fn code(&self) -> Option<i32> {
        match self {
            Self::Exited(code) => *code,
            Self::IdleLogout(code) => Some(*code),
            _ => None,
        }
    }

    pub fn terminal_line(&self, protocol: &str) -> String {
        let subject = match protocol {
            "telnet" => "Telnet session",
            "mosh" => "Mosh session",
            "et" => "EternalTerminal session",
            "serial" => "serial port",
            _ => "session",
        };
        let suffix = match self {
            Self::Exited(Some(code)) | Self::IdleLogout(code) => format!(" (code {code})"),
            Self::Exited(None) => String::new(),
            Self::RemoteSignal(_) => " by remote signal".to_owned(),
            Self::RemoteClosedWithoutStatus => " by remote (no exit status)".to_owned(),
            Self::Unexpected => " unexpectedly".to_owned(),
        };
        format!("\r\n[{subject} closed{suffix}]\r\n")
    }
}
