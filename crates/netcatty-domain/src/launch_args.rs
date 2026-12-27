//! Pure launch parsing. No shell, profile lookup, disk access or logging.
//! argv[0] is the executable. Keep credentials in memory only.
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::net::Ipv6Addr;

// A URL can contain encoded credentials. Deliberately no Debug or Serialize.
pub struct LaunchIntent {
    pub raw_url: String,
    pub tab_name: Option<String>,
    pub via_command_line: bool,
}

const PUTTY_VALUES: &[&str] = &[
    "-P",
    "-p",
    "-l",
    "-pw",
    "-pwfile",
    "-load",
    "-i",
    "-m",
    "-cmd",
    "-L",
    "-R",
    "-D",
    "-nc",
    "-hostkey",
    "-loghost",
    "-sercfg",
    "-sessionlog",
    "-sshlog",
    "-sshrawlog",
    "-proxycmd",
    "-newtab",
    "-title",
    "-url",
];
const PUTTY_SWITCHES: &[&str] = &[
    "-1",
    "-2",
    "-4",
    "-6",
    "-ipv4",
    "-ipv6",
    "-A",
    "-a",
    "-C",
    "-N",
    "-T",
    "-t",
    "-X",
    "-x",
    "-v",
    "-agent",
    "-pagent",
    "-pageant",
    "-noagent",
    "-nopagent",
    "-nopageant",
    "-share",
    "-noshare",
    "-batch",
    "-nethack",
    "-pgpfp",
    "-cleanup",
    "-help",
    "-no-antispoof",
    "-sanitise-stderr",
    "-sanitise-stdout",
    "-no-sanitise-stderr",
    "-no-sanitise-stdout",
    "-restrict-acl",
    "-restrict_acl",
    "-restrictacl",
];
const CRT_VALUES: &[&str] = &[
    "/l",
    "/p",
    "/password",
    "/auth",
    "/i",
    "/passphrase",
    "/s",
    "/n",
    "/titlebar",
    "/log",
    "/logappend",
    "/firewall",
    "/fwfirewall",
    "/proxy",
];
const CRT_SWITCHES: &[&str] = &["/t", "/new", "/x", "/c", "/v", "/a", "/z"];

fn is_route(arg: &str) -> bool {
    arg.trim().split_once("://").is_some_and(|(kind, _)| {
        ["ssh", "telnet", "jms"]
            .iter()
            .any(|scheme| kind.eq_ignore_ascii_case(scheme))
    })
}

#[derive(Default)]
struct Scan {
    crt: bool,
    putty: bool,
    operands: Vec<usize>,
    secrets: Vec<usize>,
}

// Classify operands before validation. An invalid port must not turn a later
// password into a URI or let a flag-shaped password select a different parser.
fn scan(argv: &[String]) -> Scan {
    let mut scan = Scan::default();
    let mut i = 1;
    while let Some(arg) = argv.get(i) {
        i += 1;
        if !arg.starts_with(['/', '-']) {
            continue;
        }
        let flag = arg.to_ascii_lowercase();
        scan.crt |= matches!(
            flag.as_str(),
            "/ssh" | "/ssh1" | "/ssh2" | "/telnet" | "/password" | "/passphrase"
        );
        scan.putty |= matches!(
            arg.as_str(),
            "-ssh" | "-telnet" | "-pw" | "-pwfile" | "-l" | "-p" | "-P"
        );
        if i < argv.len()
            && (CRT_VALUES.contains(&flag.as_str()) || PUTTY_VALUES.contains(&arg.as_str()))
        {
            scan.operands.push(i);
            if arg == "-pw" || matches!(flag.as_str(), "/password" | "/passphrase") {
                scan.secrets.push(i);
            }
            i += 1;
        }
    }
    scan
}

/// Extract scheme URLs in argument order. Direct launch syntax is used only
/// if no explicit URL was supplied. Scheme registration is an application policy.
pub fn collect_launch_intents(argv: &[String]) -> Vec<LaunchIntent> {
    let scan = scan(argv);
    let links: Vec<_> = argv
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(i, arg)| is_route(arg) && scan.operands.binary_search(i).is_err())
        .map(|(_, arg)| LaunchIntent {
            raw_url: arg.trim().to_owned(),
            tab_name: None,
            via_command_line: false,
        })
        .collect();
    if !links.is_empty() || !(scan.crt || scan.putty) {
        return links;
    }
    command(argv, scan.crt).into_iter().collect()
}

/// Scrub the caller's argv copy after use. Entire scheme URLs are private as
/// credentials may also be nested in a JMS payload. Never print the original.
pub fn redact_launch_passwords(argv: &mut [String]) {
    let scan = scan(argv);
    for (i, arg) in argv.iter_mut().enumerate().skip(1) {
        if scan.secrets.binary_search(&i).is_ok() || is_route(arg) {
            *arg = "********".into();
        }
    }
}

fn parse_port(value: &str) -> Option<u16> {
    let value = value.trim();
    value.parse::<u16>().ok().filter(|p| *p > 0)
}

fn ipv4_like(host: &str) -> bool {
    let mut parts = host.split('.');
    (0..4).all(|_| {
        parts
            .next()
            .is_some_and(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    }) && parts.next().is_none()
}
fn display_ip(host: &str) -> bool {
    if ipv4_like(host) {
        return host.split('.').all(|p| p.parse::<u8>().is_ok());
    }
    let addr = match host.split_once('%') {
        Some((ip, zone))
            if !zone.is_empty()
                && zone
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_')) =>
        {
            ip
        }
        Some(_) => return false,
        None => host,
    };
    addr.parse::<Ipv6Addr>().is_ok()
}

struct Target<'a> {
    user: Option<&'a str>,
    host: &'a str,
    port: Option<u16>,
}
impl<'a> Target<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let text = raw.trim();
        if text.is_empty() || text.starts_with('-') {
            return None;
        }
        let (user, addr) = text.rsplit_once('@').map_or((None, text), |(u, h)| {
            (Some(u.trim()).filter(|s| !s.is_empty()), h.trim())
        });
        let (host, port) = if let Some(ip) = addr.strip_prefix('[') {
            let (ip, rest) = ip.split_once(']')?;
            (
                ip.trim(),
                if rest.is_empty() {
                    None
                } else {
                    Some(parse_port(rest.strip_prefix(':')?)?)
                },
            )
        } else if addr.matches(':').count() == 1 {
            let (host, p) = addr.split_once(':')?;
            (host.trim(), Some(parse_port(p)?))
        } else {
            (addr, None)
        };
        if host.is_empty()
            || host.contains(['/', '\\', '#', '?', '[', ']'])
            || host.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return None;
        }
        Some(Self { user, host, port })
    }
    fn score(&self) -> u8 {
        1 + 4 * u8::from(self.user.is_some())
            + 2 * u8::from(self.port.is_some())
            + if ipv4_like(self.host) || self.host.matches(':').count() >= 2 {
                3
            } else if self.host.contains('.') {
                2
            } else {
                0
            }
    }
}

fn putty_tab<'a>(
    all: &[Target<'a>],
    target: &Target<'a>,
    user: Option<&'a str>,
) -> Option<&'a str> {
    if target.user.is_some() {
        let mut others = all
            .iter()
            .filter(|a| a.host != target.host && display_ip(a.host));
        if let (Some(only), None) = (others.next(), others.next()) {
            return Some(only.host);
        }
    }
    let user = user?;
    let separators = ['@', '#', '/', '|'];
    if !user.contains(separators) {
        return None;
    }
    user.split(separators)
        .rev()
        .filter_map(Target::parse)
        .map(|spec| spec.host)
        .find(|h| *h != target.host && display_ip(h))
}

// encodeURIComponent's unescaped ASCII, matching the Electron launch bridge.
const AUTH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

fn command(argv: &[String], crt: bool) -> Option<LaunchIntent> {
    let mut protocol = "ssh";
    let (mut user, mut password, mut tab, mut port) = (None, None, None, None);
    let mut hosts = vec![];
    let mut i = 1;
    let electron = matches!(
        argv.first()?
            .rsplit(['/', '\\'])
            .next()?
            .to_ascii_lowercase()
            .as_str(),
        "electron" | "electron.exe"
    );
    while let Some(raw) = argv.get(i) {
        i += 1;
        if raw.is_empty() || raw == "." || raw.starts_with("--") {
            continue;
        }
        if i == 2
            && electron
            && !raw.contains('@')
            && raw.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "js" | "cjs" | "mjs" | "asar"
                )
            })
        {
            continue;
        }
        let lower;
        let arg = if crt && raw.starts_with('/') {
            lower = raw.to_ascii_lowercase();
            lower.as_str()
        } else {
            raw.as_str()
        };
        match (crt, arg) {
            (true, "/ssh" | "/ssh1" | "/ssh2") | (false, "-ssh") => protocol = "ssh",
            (true, "/telnet") | (false, "-telnet") => protocol = "telnet",
            (true, flag) if CRT_SWITCHES.contains(&flag) => (),
            (false, flag) if PUTTY_SWITCHES.contains(&flag) => (),
            _ if (if crt { CRT_VALUES } else { PUTTY_VALUES }).contains(&arg) => {
                let value = argv.get(i)?.as_str();
                i += 1;
                if value.is_empty()
                    || (value.trim().is_empty() && !matches!(arg, "-pw" | "/password"))
                {
                    return None;
                }
                match arg {
                    "-P" | "-p" | "/p" => port = Some(parse_port(value)?),
                    "-l" | "/l" => user = Some(value.trim()),
                    "-pw" | "/password" => password = Some(value),
                    "-newtab" | "/n" => tab = Some(value.trim()),
                    "-pwfile" | "-i" | "-hostkey" | "-loghost" => return None,
                    _ => (),
                }
            }
            _ if raw.starts_with('-') || (crt && raw.starts_with('/')) => return None,
            _ if raw.contains("://") || (raw.contains(['/', '\\']) && !raw.contains('@')) => (),
            _ if !crt
                && raw.trim().bytes().all(|b| b.is_ascii_digit())
                && parse_port(raw).is_some() =>
            {
                port = port.or_else(|| parse_port(raw));
            }
            _ => {
                if let Some(target) = Target::parse(raw) {
                    hosts.push(target);
                }
            }
        }
    }
    if crt && hosts.len() != 1 {
        return None;
    }
    let target = hosts.iter().rev().max_by_key(|h| h.score())?;
    let user = user.or(target.user);
    let tab = tab.or_else(|| {
        if crt {
            None
        } else {
            putty_tab(&hosts, target, user)
        }
    });
    let mut url = format!("{protocol}://");
    if user.is_some() || password.is_some() {
        url.push_str(&utf8_percent_encode(user.unwrap_or_default(), AUTH).to_string());
        if let Some(pass) = password {
            url.push(':');
            url.push_str(&utf8_percent_encode(pass, AUTH).to_string());
        }
        url.push('@');
    }
    if target.host.contains(':') {
        url.push('[');
        url.push_str(target.host);
        url.push(']');
    } else {
        url.push_str(target.host);
    }
    if let Some(number) = port.or(target.port) {
        url.push(':');
        url.push_str(&number.to_string());
    }
    Some(LaunchIntent {
        raw_url: url,
        tab_name: tab.map(str::to_owned),
        via_command_line: true,
    })
}

#[cfg(test)]
mod tests;
