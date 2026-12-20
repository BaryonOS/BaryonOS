#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Bounded, allocation-free HTTP/1.1 GET client for the interim download
//! portal. Plain `http://` only: an `https://` URL is refused as
//! [`Error::Unsupported`] and never downgraded. This crate holds no grant; the
//! [`Transport`] (a NET1 session) carries the destination rights, and a
//! resolved address grants nothing by itself. Redirects are reported, never
//! followed, so no destination is ever chosen implicitly. The response body is
//! streamed into a [`Sink`] and never interpreted; no name is derived from it.

#[cfg(feature = "native")]
mod native;

/// Longest DNS host name accepted in a URL.
pub const MAX_HOST: usize = 253;
pub const MAX_LABEL: usize = 63;
/// Longest request path (including any query), in bytes.
pub const MAX_PATH: usize = 1024;
/// Status line plus header block, including the terminating empty line.
pub const MAX_HEADER: usize = 8192;
/// Matches NET1 `MAX_RESOLVED`; only the first address is ever used.
pub const MAX_ADDRESSES: usize = 8;
/// Receive buffer; at least one NET1 data payload (208 bytes).
pub const RECEIVE: usize = 512;
const MAX_CHUNK_EXTENSION: usize = 1024;
const REQUEST: usize = MAX_PATH + MAX_HOST + 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The URL is not a bounded `http://host[:port]/path` form.
    Url,
    /// Valid but out of scope, such as `https://` before a WebPKI TLS profile.
    Unsupported,
    /// Authoritative NXDOMAIN or no IPv4 address.
    NotFound,
    /// The NET1 grant does not cover this destination.
    Denied,
    /// The caller's tick budget, or the service's open deadline, expired.
    Timeout,
    /// Invalid status line, headers or chunk framing, or no supported framing.
    Malformed,
    /// The declared or delivered body exceeds `Limits::max_body`.
    TooLarge,
    /// The connection ended before the declared body end.
    Truncated,
    /// A 3xx status; the `Location` is not followed.
    Redirect(u16),
    /// Any other non-2xx status. The body is not read.
    Status(u16),
    Sink(SinkError),
    Transport(TransportError),
}

/// Transport outcomes, mirroring the NET1 service statuses that matter here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportError {
    /// Nothing yet; the same call may be repeated within the tick budget.
    Again,
    NotFound,
    Denied,
    Timeout,
    Closed,
    Busy,
    Exhausted,
    ServerFailure,
    /// A request was queued but its reply was lost; never resent.
    Uncertain,
    Failed,
}

impl From<TransportError> for Error {
    fn from(error: TransportError) -> Self {
        match error {
            TransportError::NotFound => Self::NotFound,
            TransportError::Denied => Self::Denied,
            TransportError::Timeout => Self::Timeout,
            other => Self::Transport(other),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Recv {
    Data(usize),
    End,
    Again,
}

/// The NET1 calls `fetch` needs. Implemented for `net_client::Session` behind
/// the `native` feature.
pub trait Transport {
    type Connection: Copy;
    fn resolve(
        &mut self,
        host: &str,
        out: &mut [[u8; 4]; MAX_ADDRESSES],
    ) -> Result<usize, TransportError>;
    fn open(
        &mut self,
        address: [u8; 4],
        port: u16,
        timeout_ticks: u32,
    ) -> Result<Self::Connection, TransportError>;
    /// Returns the number of bytes accepted; may be fewer than offered.
    fn send(&mut self, connection: Self::Connection, data: &[u8]) -> Result<usize, TransportError>;
    fn receive(
        &mut self,
        connection: Self::Connection,
        out: &mut [u8],
    ) -> Result<Recv, TransportError>;
    fn close(&mut self, connection: Self::Connection) -> Result<(), TransportError>;
}

/// Trusted, nondecreasing ticks. The tick budget only works if it advances.
pub trait Clock {
    fn now(&mut self) -> u64;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SinkError {
    Full,
    Quota,
    Failed,
}

/// Body destination. There is deliberately no commit: the caller commits only
/// after `fetch` returns `Ok`, so a partial body is never reported as saved.
pub trait Sink {
    /// Called once, after a valid 2xx status and headers, before any body byte.
    fn begin(&mut self, declared_len: Option<u64>) -> Result<(), SinkError>;
    fn write(&mut self, bytes: &[u8]) -> Result<(), SinkError>;
    /// Called exactly once on any failure after a successful `begin`.
    fn abort(&mut self);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub max_body: u64,
    /// Total budget for the whole fetch, in `Clock` ticks.
    pub ticks: u64,
    /// Passed to NET1 `open`; bounds connection establishment only.
    pub open_timeout_ticks: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Response {
    pub status: u16,
    pub content_length: Option<u64>,
    pub delivered: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Url<'a> {
    host: &'a str,
    ipv4: Option<[u8; 4]>,
    port: u16,
    path: &'a str,
}

impl<'a> Url<'a> {
    pub fn parse(text: &'a str) -> Result<Self, Error> {
        let bytes = text.as_bytes();
        if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
            return Err(Error::Unsupported);
        }
        if bytes.len() < 7 || !bytes[..7].eq_ignore_ascii_case(b"http://") {
            return Err(Error::Url);
        }
        let rest = &text[7..];
        // Printable ASCII only: rejects spaces, CR/LF (request splitting),
        // other controls and non-ASCII in authority, path and fragment.
        if !rest.bytes().all(|c| (0x21..=0x7e).contains(&c)) {
            return Err(Error::Url);
        }
        let (authority, target) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, "/"),
        };
        let path = target.split('#').next().unwrap_or("/");
        if path.len() > MAX_PATH {
            return Err(Error::Url);
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, parse_port(port)?),
            None => (authority, 80),
        };
        // Userinfo, IPv6 literals and anything outside LDH/IPv4 fail here.
        let ipv4 = parse_ipv4(host);
        if ipv4.is_none() && !valid_dns_name(host) {
            return Err(Error::Url);
        }
        Ok(Self {
            host,
            ipv4,
            port,
            path,
        })
    }
    pub fn host(&self) -> &'a str {
        self.host
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn path(&self) -> &'a str {
        self.path
    }
}

fn parse_port(text: &str) -> Result<u16, Error> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Error::Url);
    }
    match text.parse::<u32>() {
        Ok(port @ 1..=65535) => Ok(port as u16),
        _ => Err(Error::Url),
    }
}

fn parse_ipv4(text: &str) -> Option<[u8; 4]> {
    let mut out = [0; 4];
    let mut parts = text.split('.');
    for slot in &mut out {
        let part = parts.next()?;
        // No leading zeros: "010" is octal in some resolvers.
        if part.is_empty()
            || part.len() > 3
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn valid_dns_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_HOST
        && text.split('.').all(|label| {
            let b = label.as_bytes();
            !b.is_empty()
                && b.len() <= MAX_LABEL
                && b[0] != b'-'
                && b[b.len() - 1] != b'-'
                && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        })
        // An all-numeric last label is a malformed IPv4 literal, not a name.
        && !text
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().all(|c| c.is_ascii_digit()))
}

struct Deadline<'c, C> {
    clock: &'c mut C,
    start: u64,
    ticks: u64,
}

impl<C: Clock> Deadline<'_, C> {
    fn check(&mut self) -> Result<(), Error> {
        if self.clock.now().saturating_sub(self.start) >= self.ticks {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    }
}

/// GET `url` and stream a 2xx body into `sink`. Uses only the first resolved
/// address and never retries another address or port. The connection, once
/// opened, is closed on every path. Stack use is about 10 KiB.
pub fn fetch<T: Transport, C: Clock, S: Sink>(
    transport: &mut T,
    clock: &mut C,
    url: &str,
    sink: &mut S,
    limits: &Limits,
) -> Result<Response, Error> {
    let url = Url::parse(url)?;
    let start = clock.now();
    let mut deadline = Deadline {
        clock,
        start,
        ticks: limits.ticks,
    };
    let address = match url.ipv4 {
        Some(address) => address,
        None => resolve(transport, &mut deadline, url.host)?,
    };
    deadline.check()?;
    let connection = transport.open(address, url.port, limits.open_timeout_ticks)?;
    let result = exchange(transport, connection, &mut deadline, &url, sink, limits);
    // A close failure cannot change a completed or already failed transfer.
    let _ = transport.close(connection);
    result
}

fn resolve<T: Transport, C: Clock>(
    transport: &mut T,
    deadline: &mut Deadline<'_, C>,
    host: &str,
) -> Result<[u8; 4], Error> {
    let mut out = [[0; 4]; MAX_ADDRESSES];
    loop {
        deadline.check()?;
        match transport.resolve(host, &mut out) {
            Ok(0) => return Err(Error::NotFound),
            Ok(n) if n <= MAX_ADDRESSES => return Ok(out[0]),
            Ok(_) => return Err(Error::Transport(TransportError::Failed)),
            Err(TransportError::Again) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

struct Writer<'b> {
    buf: &'b mut [u8],
    len: usize,
}

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let end = self.len + bytes.len();
        self.buf
            .get_mut(self.len..end)
            .ok_or(Error::Url)?
            .copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

fn build_request(buf: &mut [u8], url: &Url<'_>) -> Result<usize, Error> {
    let mut w = Writer { buf, len: 0 };
    w.put(b"GET ")?;
    w.put(url.path.as_bytes())?;
    w.put(b" HTTP/1.1\r\nHost: ")?;
    w.put(url.host.as_bytes())?;
    if url.port != 80 {
        let mut digits = [0; 6];
        let mut i = digits.len();
        let mut port = url.port;
        loop {
            i -= 1;
            digits[i] = b'0' + (port % 10) as u8;
            port /= 10;
            if port == 0 {
                break;
            }
        }
        i -= 1;
        digits[i] = b':';
        w.put(&digits[i..])?;
    }
    // This profile omits User-Agent to avoid disclosing the OS and version (RFC 9110 §10.1.5).
    w.put(b"\r\nConnection: close\r\nAccept-Encoding: identity\r\n\r\n")?;
    Ok(w.len)
}

fn send_all<T: Transport, C: Clock>(
    transport: &mut T,
    connection: T::Connection,
    deadline: &mut Deadline<'_, C>,
    data: &[u8],
) -> Result<(), Error> {
    let mut sent = 0;
    while sent < data.len() {
        deadline.check()?;
        match transport.send(connection, &data[sent..]) {
            Ok(n) if n <= data.len() - sent => sent += n,
            Ok(_) => return Err(Error::Transport(TransportError::Failed)),
            Err(TransportError::Again) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// `None` is an orderly end of stream.
fn receive<T: Transport, C: Clock>(
    transport: &mut T,
    connection: T::Connection,
    deadline: &mut Deadline<'_, C>,
    out: &mut [u8],
) -> Result<Option<usize>, Error> {
    loop {
        deadline.check()?;
        match transport.receive(connection, out) {
            Ok(Recv::Data(0) | Recv::Again) | Err(TransportError::Again) => {}
            Ok(Recv::Data(n)) if n <= out.len() => return Ok(Some(n)),
            Ok(Recv::Data(_)) => return Err(Error::Transport(TransportError::Failed)),
            Ok(Recv::End) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
}

fn exchange<T: Transport, C: Clock, S: Sink>(
    transport: &mut T,
    connection: T::Connection,
    deadline: &mut Deadline<'_, C>,
    url: &Url<'_>,
    sink: &mut S,
    limits: &Limits,
) -> Result<Response, Error> {
    let mut request = [0; REQUEST];
    let len = build_request(&mut request, url)?;
    send_all(transport, connection, deadline, &request[..len])?;

    let mut head = [0; MAX_HEADER];
    let mut used = 0;
    let mut rx = [0; RECEIVE];
    let (end, take, n) = loop {
        let Some(n) = receive(transport, connection, deadline, &mut rx)? else {
            return Err(Error::Truncated);
        };
        let take = n.min(MAX_HEADER - used);
        head[used..used + take].copy_from_slice(&rx[..take]);
        let from = used.saturating_sub(3);
        used += take;
        if let Some(i) = head[from..used].windows(4).position(|w| w == b"\r\n\r\n") {
            break (from + i + 4, take, n);
        }
        if used == MAX_HEADER {
            return Err(Error::Malformed);
        }
    };
    let (status, framing) = parse_head(&head[..end])?;
    let declared = match framing {
        Framing::Length(length) => Some(length),
        Framing::Chunked => None,
    };
    if declared.is_some_and(|length| length > limits.max_body) {
        return Err(Error::TooLarge);
    }
    sink.begin(declared).map_err(Error::Sink)?;
    let mut body = Body::new(framing, limits.max_body);
    let result = body
        .feed(&head[end..used], sink)
        .and_then(|()| body.feed(&rx[take..n], sink))
        .and_then(|()| {
            while !body.done() {
                match receive(transport, connection, deadline, &mut rx)? {
                    Some(n) => body.feed(&rx[..n], sink)?,
                    None => return Err(Error::Truncated),
                }
            }
            Ok(Response {
                status,
                content_length: declared,
                delivered: body.delivered,
            })
        });
    if result.is_err() {
        sink.abort();
    }
    result
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Framing {
    Length(u64),
    Chunked,
}

fn parse_head(head: &[u8]) -> Result<(u16, Framing), Error> {
    // Drop the final empty line; every remaining line ends in CRLF.
    let mut rest = &head[..head.len() - 2];
    let mut next_line = || -> Result<Option<&[u8]>, Error> {
        let current: &[u8] = rest;
        if current.is_empty() {
            return Ok(None);
        }
        let i = current
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(Error::Malformed)?;
        let line = &current[..i];
        rest = &current[i + 2..];
        if line.iter().any(|c| *c == b'\r' || *c == b'\n') {
            return Err(Error::Malformed);
        }
        Ok(Some(line))
    };
    let status = parse_status(next_line()?.ok_or(Error::Malformed)?)?;
    match status {
        200..=299 => {}
        300..=399 => return Err(Error::Redirect(status)),
        _ => return Err(Error::Status(status)),
    }
    let mut length = None;
    let mut chunked = false;
    while let Some(line) = next_line()? {
        let colon = line
            .iter()
            .position(|c| *c == b':')
            .ok_or(Error::Malformed)?;
        let name = &line[..colon];
        // A leading space or tab is obsolete line folding; reject it.
        if name.is_empty() || !name.iter().all(|c| is_tchar(*c)) {
            return Err(Error::Malformed);
        }
        let value = trim(&line[colon + 1..]);
        if !value
            .iter()
            .all(|c| *c == b'\t' || (0x20..=0x7e).contains(c) || *c >= 0x80)
        {
            return Err(Error::Malformed);
        }
        if name.eq_ignore_ascii_case(b"content-length") {
            let parsed = parse_decimal(value)?;
            if length.is_some_and(|previous| previous != parsed) {
                return Err(Error::Malformed);
            }
            length = Some(parsed);
        } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
            // Only a single, exact `chunked`: no other codings, no duplicates.
            if chunked || !value.eq_ignore_ascii_case(b"chunked") {
                return Err(Error::Malformed);
            }
            chunked = true;
        }
    }
    let framing = match (length, chunked) {
        // Both are a smuggling vector, also on a 204.
        (Some(_), true) => return Err(Error::Malformed),
        // RFC 9110 §15.3.5: a 204 has no content, with or without framing.
        _ if status == 204 => Framing::Length(0),
        (Some(length), false) => Framing::Length(length),
        (None, true) => Framing::Chunked,
        // Neither means read-until-close, which cannot detect truncation.
        (None, false) => return Err(Error::Malformed),
    };
    Ok((status, framing))
}

fn parse_status(line: &[u8]) -> Result<u16, Error> {
    let rest = line
        .strip_prefix(b"HTTP/1.1 ")
        .or_else(|| line.strip_prefix(b"HTTP/1.0 "))
        .ok_or(Error::Malformed)?;
    if rest.len() < 3 || !rest[..3].iter().all(u8::is_ascii_digit) {
        return Err(Error::Malformed);
    }
    if rest.len() > 3
        && (rest[3] != b' '
            || !rest[4..]
                .iter()
                .all(|c| *c == b'\t' || (0x20..=0x7e).contains(c) || *c >= 0x80))
    {
        return Err(Error::Malformed);
    }
    let code = rest[..3]
        .iter()
        .fold(0u16, |acc, c| acc * 10 + u16::from(c - b'0'));
    if (100..=599).contains(&code) {
        Ok(code)
    } else {
        Err(Error::Malformed)
    }
}

fn parse_decimal(value: &[u8]) -> Result<u64, Error> {
    if value.is_empty() {
        return Err(Error::Malformed);
    }
    value.iter().try_fold(0u64, |acc, c| {
        if !c.is_ascii_digit() {
            return Err(Error::Malformed);
        }
        acc.checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(c - b'0')))
            .ok_or(Error::Malformed)
    })
}

fn trim(mut value: &[u8]) -> &[u8] {
    while let [b' ' | b'\t', rest @ ..] = value {
        value = rest;
    }
    while let [rest @ .., b' ' | b'\t'] = value {
        value = rest;
    }
    value
}

fn is_tchar(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Length(u64),
    Size { value: u64, digits: u8 },
    Extension { size: u64, len: usize },
    SizeLf(u64),
    Data(u64),
    DataCr,
    DataLf,
    TrailerStart(usize),
    TrailerLine(usize),
    TrailerLf(usize),
    FinalLf,
    Done,
}

struct Body {
    state: State,
    delivered: u64,
    max: u64,
}

impl Body {
    fn new(framing: Framing, max: u64) -> Self {
        let state = match framing {
            Framing::Length(0) => State::Done,
            Framing::Length(n) => State::Length(n),
            Framing::Chunked => State::Size {
                value: 0,
                digits: 0,
            },
        };
        Self {
            state,
            delivered: 0,
            max,
        }
    }
    fn done(&self) -> bool {
        self.state == State::Done
    }
    fn deliver<S: Sink>(&mut self, bytes: &[u8], sink: &mut S) -> Result<(), Error> {
        let total = self
            .delivered
            .checked_add(bytes.len() as u64)
            .filter(|total| *total <= self.max)
            .ok_or(Error::TooLarge)?;
        sink.write(bytes).map_err(Error::Sink)?;
        self.delivered = total;
        Ok(())
    }
    /// Bytes after the declared end are ignored; the caller then closes.
    fn feed<S: Sink>(&mut self, mut input: &[u8], sink: &mut S) -> Result<(), Error> {
        while !input.is_empty() {
            match self.state {
                State::Done => return Ok(()),
                State::Length(remaining) | State::Data(remaining) => {
                    let take = remaining.min(input.len() as u64) as usize;
                    self.deliver(&input[..take], sink)?;
                    input = &input[take..];
                    let remaining = remaining - take as u64;
                    self.state = match (self.state, remaining) {
                        (State::Length(_), 0) => State::Done,
                        (State::Length(_), r) => State::Length(r),
                        (_, 0) => State::DataCr,
                        (_, r) => State::Data(r),
                    };
                }
                state => {
                    self.state = self.step(state, input[0])?;
                    input = &input[1..];
                }
            }
        }
        Ok(())
    }
    fn step(&self, state: State, byte: u8) -> Result<State, Error> {
        let malformed = Err(Error::Malformed);
        Ok(match (state, byte) {
            (State::Size { value, digits }, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F') => {
                if digits == 16 {
                    return malformed;
                }
                let digit = (byte as char).to_digit(16).unwrap_or(0);
                State::Size {
                    value: (value << 4) | u64::from(digit),
                    digits: digits + 1,
                }
            }
            (State::Size { value, digits: 1.. }, b';') => State::Extension {
                size: value,
                len: 0,
            },
            (State::Size { value, digits: 1.. }, b'\r') => State::SizeLf(value),
            (State::Extension { size, .. }, b'\r') => State::SizeLf(size),
            (State::Extension { size, len }, b'\t' | 0x20..=0x7e) if len < MAX_CHUNK_EXTENSION => {
                State::Extension { size, len: len + 1 }
            }
            (State::SizeLf(0), b'\n') => State::TrailerStart(0),
            (State::SizeLf(size), b'\n') => {
                if self
                    .delivered
                    .checked_add(size)
                    .is_none_or(|total| total > self.max)
                {
                    return Err(Error::TooLarge);
                }
                State::Data(size)
            }
            (State::DataCr, b'\r') => State::DataLf,
            (State::DataLf, b'\n') => State::Size {
                value: 0,
                digits: 0,
            },
            (State::TrailerStart(_), b'\r') => State::FinalLf,
            (State::TrailerLine(n), b'\r') => State::TrailerLf(n + 1),
            (State::TrailerStart(n) | State::TrailerLine(n), c) if c != b'\n' && n < MAX_HEADER => {
                State::TrailerLine(n + 1)
            }
            (State::TrailerLf(n), b'\n') => State::TrailerStart(n + 1),
            (State::FinalLf, b'\n') => State::Done,
            _ => return malformed,
        })
    }
}

#[cfg(test)]
mod tests;
