use super::*;
use std::collections::VecDeque;

const REQUEST_LINE: &[u8] = b"GET /files/a.bin?v=1 HTTP/1.1\r\nHost: site.test\r\nConnection: close\r\nAccept-Encoding: identity\r\n\r\n";

struct Fake {
    resolve: Result<usize, TransportError>,
    resolve_again: usize,
    resolved: usize,
    open: Result<u32, TransportError>,
    opened: Option<([u8; 4], u16, u32)>,
    send_limit: usize,
    send_again: usize,
    sent: Vec<u8>,
    chunks: VecDeque<Vec<u8>>,
    /// Returned after the scripted chunks; `None` = orderly end.
    tail: Option<Result<Recv, TransportError>>,
    receives: usize,
    closes: usize,
}

impl Fake {
    fn new(response: &[u8], fragment: usize) -> Self {
        Self {
            resolve: Ok(2),
            resolve_again: 0,
            resolved: 0,
            open: Ok(7),
            opened: None,
            send_limit: usize::MAX,
            send_again: 0,
            sent: Vec::new(),
            chunks: response.chunks(fragment).map(<[u8]>::to_vec).collect(),
            tail: None,
            receives: 0,
            closes: 0,
        }
    }
    fn parts(parts: &[&[u8]]) -> Self {
        let mut fake = Self::new(b"", 1);
        fake.chunks = parts.iter().map(|p| p.to_vec()).collect();
        fake
    }
}

impl Transport for Fake {
    type Connection = u32;
    fn resolve(
        &mut self,
        _host: &str,
        out: &mut [[u8; 4]; MAX_ADDRESSES],
    ) -> Result<usize, TransportError> {
        self.resolved += 1;
        if self.resolve_again > 0 {
            self.resolve_again -= 1;
            return Err(TransportError::Again);
        }
        out[0] = [10, 0, 2, 2];
        out[1] = [10, 0, 2, 3];
        self.resolve
    }
    fn open(&mut self, address: [u8; 4], port: u16, ticks: u32) -> Result<u32, TransportError> {
        assert!(
            self.opened.is_none(),
            "one open per fetch, never another address"
        );
        // Only a successful open yields a connection that must be closed.
        self.opened = self.open.is_ok().then_some((address, port, ticks));
        self.open
    }
    fn send(&mut self, connection: u32, data: &[u8]) -> Result<usize, TransportError> {
        assert_eq!(connection, 7);
        assert!(!data.is_empty());
        if self.send_again > 0 {
            self.send_again -= 1;
            return Err(TransportError::Again);
        }
        let n = data.len().min(self.send_limit);
        self.sent.extend_from_slice(&data[..n]);
        Ok(n)
    }
    fn receive(&mut self, connection: u32, out: &mut [u8]) -> Result<Recv, TransportError> {
        assert_eq!(connection, 7);
        assert!(out.len() >= 208);
        self.receives += 1;
        match self.chunks.pop_front() {
            Some(chunk) => {
                out[..chunk.len()].copy_from_slice(&chunk);
                Ok(Recv::Data(chunk.len()))
            }
            None => self.tail.unwrap_or(Ok(Recv::End)),
        }
    }
    fn close(&mut self, connection: u32) -> Result<(), TransportError> {
        assert_eq!(connection, 7);
        self.closes += 1;
        Ok(())
    }
}

struct Tick(u64);
impl Clock for Tick {
    fn now(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }
}

#[derive(Default)]
struct Collect {
    begins: Vec<Option<u64>>,
    data: Vec<u8>,
    aborts: usize,
    refuse: Option<SinkError>,
    fail_write: bool,
}

impl Sink for Collect {
    fn begin(&mut self, declared_len: Option<u64>) -> Result<(), SinkError> {
        assert!(self.begins.is_empty(), "begin once");
        self.begins.push(declared_len);
        self.refuse.map_or(Ok(()), Err)
    }
    fn write(&mut self, bytes: &[u8]) -> Result<(), SinkError> {
        assert_eq!(self.begins.len(), 1, "write only after begin");
        assert_eq!(self.aborts, 0);
        if self.fail_write {
            return Err(SinkError::Failed);
        }
        self.data.extend_from_slice(bytes);
        Ok(())
    }
    fn abort(&mut self) {
        assert_eq!(self.begins.len(), 1, "abort only after begin");
        self.aborts += 1;
    }
}

const LIMITS: Limits = Limits {
    max_body: 1 << 20,
    ticks: 10_000,
    open_timeout_ticks: 500,
};
const URL: &str = "http://site.test/files/a.bin?v=1#part";

fn run(fake: &mut Fake, sink: &mut Collect) -> Result<Response, Error> {
    run_with(fake, sink, URL, &LIMITS)
}

fn run_with(
    fake: &mut Fake,
    sink: &mut Collect,
    url: &str,
    limits: &Limits,
) -> Result<Response, Error> {
    let result = fetch(fake, &mut Tick(0), url, sink, limits);
    // Invariants on every path.
    assert_eq!(fake.closes, usize::from(fake.opened.is_some()));
    assert!(sink.aborts <= 1);
    if result.is_ok() {
        assert_eq!(sink.aborts, 0);
    } else if !sink.begins.is_empty() && sink.refuse.is_none() {
        assert_eq!(sink.aborts, 1, "abort exactly once after begin");
    }
    result
}

/// Failure after `begin`: exactly one abort.
fn fails_after_begin(fake: &mut Fake, limits: &Limits) -> Error {
    let mut sink = Collect::default();
    let error = run_with(fake, &mut sink, URL, limits).unwrap_err();
    assert_eq!(sink.begins.len(), 1);
    assert_eq!(sink.aborts, 1);
    error
}

/// Failure before `begin`: no begin, no abort, no body.
fn fails_before_begin(fake: &mut Fake) -> Error {
    let mut sink = Collect::default();
    let error = run(fake, &mut sink).unwrap_err();
    assert!(sink.begins.is_empty());
    assert_eq!(sink.aborts, 0);
    assert!(sink.data.is_empty());
    error
}

const LENGTH: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nX-Other: a b\r\n\r\nhello world";
const CHUNKED: &[u8] = b"HTTP/1.1 200 OK\r\ntransfer-encoding: Chunked\r\n\r\n5;name=\"v\"\r\nhello\r\n6\r\n world\r\n0;last\r\nX-Trailer: a\r\nX-Two: b\r\n\r\nEXTRA BYTES";

#[test]
fn content_length_body_and_exact_request() {
    for fragment in [1, 7, 208, 4096] {
        let mut fake = Fake::new(LENGTH, fragment);
        let mut sink = Collect::default();
        let response = run(&mut fake, &mut sink).unwrap();
        assert_eq!(
            response,
            Response {
                status: 200,
                content_length: Some(11),
                delivered: 11
            }
        );
        assert_eq!(sink.data, b"hello world");
        assert_eq!(sink.begins, [Some(11)]);
        assert_eq!(fake.sent, REQUEST_LINE);
        assert_eq!(fake.opened, Some(([10, 0, 2, 2], 80, 500)));
    }
}

#[test]
fn chunked_body_ignores_extensions_trailers_and_extra_bytes() {
    for fragment in [1, 2, 3, 208] {
        let mut fake = Fake::new(CHUNKED, fragment);
        // Extra bytes after the last chunk are never read past.
        fake.tail = Some(Err(TransportError::Failed));
        let mut sink = Collect::default();
        let response = run(&mut fake, &mut sink).unwrap();
        assert_eq!(response.delivered, 11);
        assert_eq!(response.content_length, None);
        assert_eq!(sink.data, b"hello world");
        assert_eq!(sink.begins, [None]);
    }
}

#[test]
fn bytes_after_content_length_are_ignored() {
    let mut fake = Fake::new(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nokEXTRA", 208);
    fake.tail = Some(Err(TransportError::Failed));
    let mut sink = Collect::default();
    assert_eq!(run(&mut fake, &mut sink).unwrap().delivered, 2);
    assert_eq!(sink.data, b"ok");
}

#[test]
fn partial_and_again_sends_and_receives() {
    let mut fake = Fake::new(LENGTH, 208);
    fake.send_limit = 3;
    fake.send_again = 4;
    fake.resolve_again = 2;
    fake.chunks.push_front(Vec::new()); // Data(0) is no progress, not end.
    let mut sink = Collect::default();
    run(&mut fake, &mut sink).unwrap();
    assert_eq!(fake.sent, REQUEST_LINE);
    assert_eq!(fake.resolved, 3);
    assert_eq!(sink.data, b"hello world");
}

#[test]
fn ipv4_literal_and_port_skip_resolution() {
    let mut fake = Fake::new(LENGTH, 208);
    let mut sink = Collect::default();
    run_with(&mut fake, &mut sink, "http://10.0.2.9:8080", &LIMITS).unwrap();
    assert_eq!(fake.resolved, 0);
    assert_eq!(fake.opened, Some(([10, 0, 2, 9], 8080, 500)));
    assert_eq!(
        fake.sent,
        b"GET / HTTP/1.1\r\nHost: 10.0.2.9:8080\r\nConnection: close\r\nAccept-Encoding: identity\r\n\r\n"
    );
}

#[test]
fn nxdomain_and_empty_resolution_are_not_found() {
    for resolve in [Err(TransportError::NotFound), Ok(0)] {
        let mut fake = Fake::new(LENGTH, 208);
        fake.resolve = resolve;
        assert_eq!(fails_before_begin(&mut fake), Error::NotFound);
        assert!(fake.opened.is_none());
    }
}

#[test]
fn denied_open_is_denied_and_not_retried() {
    let mut fake = Fake::new(LENGTH, 208);
    fake.open = Err(TransportError::Denied);
    assert_eq!(fails_before_begin(&mut fake), Error::Denied);
    assert_eq!(fake.closes, 0);
    let mut fake = Fake::new(LENGTH, 208);
    fake.open = Err(TransportError::Busy);
    assert_eq!(
        fails_before_begin(&mut fake),
        Error::Transport(TransportError::Busy)
    );
}

#[test]
fn https_is_unsupported_without_any_transport_call() {
    for url in ["https://site.test/", "HTTPS://site.test/a"] {
        let mut fake = Fake::new(LENGTH, 208);
        let mut sink = Collect::default();
        assert_eq!(
            run_with(&mut fake, &mut sink, url, &LIMITS),
            Err(Error::Unsupported)
        );
        assert_eq!(fake.resolved, 0);
        assert!(fake.opened.is_none());
    }
}

#[test]
fn url_rejections() {
    let long_label = format!("http://{}.test/", "a".repeat(64));
    let long_host = format!("http://{}/", ["abc"; 64].join("."));
    let long_path = format!("http://site.test/{}", "p".repeat(MAX_PATH));
    for url in [
        "http://site.test/a\r\nX-Injected: 1",
        "http://site.test/a\nb",
        "http://site.test/a b",
        "http://site.test/#frag\r",
        "http://user:pw@site.test/",
        "http://[::1]/",
        "http://site.test:0/",
        "http://site.test:65536/",
        "http://site.test:/",
        "http://site.test:8x/",
        "http://198.051.100.1/",
        "http://256.1.1.1/",
        "http://1.2.3/",
        "http://-bad.test/",
        "http://bad-.test/",
        "http://a..test/",
        "http:///path",
        "http://site.test?x",
        "ftp://site.test/",
        "http:/site.test/",
        "http://sité.test/",
        long_label.as_str(),
        long_host.as_str(),
        long_path.as_str(),
    ] {
        assert_eq!(Url::parse(url), Err(Error::Url), "{url}");
    }
    let url = Url::parse("HTTP://Site-1.test:65535/a/b?c=d#frag").unwrap();
    assert_eq!(
        (url.host(), url.port(), url.path()),
        ("Site-1.test", 65535, "/a/b?c=d")
    );
    assert_eq!(Url::parse("http://0.0.0.0").unwrap().path(), "/");
}

#[test]
fn oversized_headers_are_malformed() {
    let mut response = b"HTTP/1.1 200 OK\r\nX-Big: ".to_vec();
    response.extend(std::iter::repeat_n(b'a', MAX_HEADER));
    response.extend_from_slice(b"\r\nContent-Length: 0\r\n\r\n");
    let mut fake = Fake::new(&response, 208);
    assert_eq!(fails_before_begin(&mut fake), Error::Malformed);
}

#[test]
fn header_block_exactly_at_limit_is_accepted() {
    let mut response = b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nX-Pad: ".to_vec();
    let pad = MAX_HEADER - response.len() - 4;
    response.extend(std::iter::repeat_n(b'a', pad));
    response.extend_from_slice(b"\r\n\r\nZ");
    let mut fake = Fake::new(&response, 208);
    let mut sink = Collect::default();
    run(&mut fake, &mut sink).unwrap();
    assert_eq!(sink.data, b"Z");
}

#[test]
fn body_over_max() {
    let small = Limits {
        max_body: 10,
        ..LIMITS
    };
    // Declared length: refused before begin.
    let mut fake = Fake::new(LENGTH, 208);
    let mut sink = Collect::default();
    assert_eq!(
        run_with(&mut fake, &mut sink, URL, &small),
        Err(Error::TooLarge)
    );
    assert!(sink.begins.is_empty() && sink.aborts == 0);
    // Chunked: stops at the chunk that would cross the limit.
    let mut fake = Fake::new(CHUNKED, 208);
    assert_eq!(fails_after_begin(&mut fake, &small), Error::TooLarge);
}

#[test]
fn truncated_bodies() {
    let mut fake = Fake::new(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc", 208);
    assert_eq!(fails_after_begin(&mut fake, &LIMITS), Error::Truncated);
    let mut fake = Fake::new(&CHUNKED[..CHUNKED.len() - 30], 5);
    assert_eq!(fails_after_begin(&mut fake, &LIMITS), Error::Truncated);
    let mut fake = Fake::new(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n", 208);
    assert_eq!(fails_before_begin(&mut fake), Error::Truncated);
}

#[test]
fn framing_conflicts_are_malformed() {
    for head in [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\nhello"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 5, 5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: +5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999\r\n\r\n",
        b"HTTP/1.1 200 OK\r\n\r\nread until close",
        b"HTTP/1.1 200 OK\r\nContent-Length : 5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\n Content-Length: 5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\nContent-Length: 5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\rX: y\r\n\r\nhello",
        b"HTTP/2 200 OK\r\nContent-Length: 5\r\n\r\nhello",
        b"HTTP/1.1 20 OK\r\nContent-Length: 5\r\n\r\nhello",
        b"HTTP/1.1 700 OK\r\nContent-Length: 5\r\n\r\nhello",
        b"HTTP/1.1 200OK\r\nContent-Length: 5\r\n\r\nhello",
    ] {
        let mut fake = Fake::new(head, 208);
        assert_eq!(
            fails_before_begin(&mut fake),
            Error::Malformed,
            "{}",
            String::from_utf8_lossy(head)
        );
    }
    // Identical duplicates are one value.
    let mut fake = Fake::new(
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\ncontent-length: 5\r\n\r\nhello",
        208,
    );
    run(&mut fake, &mut Collect::default()).unwrap();
}

#[test]
fn invalid_chunk_framing_aborts() {
    for body in [
        &b"x\r\n"[..],
        b"11111111111111111\r\n",
        b"\r\n",
        b";ext\r\n",
        b"5\nhello\r\n0\r\n\r\n",
        b"5 \r\nhello\r\n0\r\n\r\n",
        b"5\r\nhelloXX0\r\n\r\n",
        b"5;\x01\r\nhello\r\n0\r\n\r\n",
        b"0\r\nX: y\n\r\n",
    ] {
        let mut response = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        response.extend_from_slice(body);
        let mut fake = Fake::new(&response, 208);
        assert_eq!(
            fails_after_begin(&mut fake, &LIMITS),
            Error::Malformed,
            "{}",
            String::from_utf8_lossy(body)
        );
    }
}

#[test]
fn statuses_without_begin() {
    for (head, error) in [
        (
            &b"HTTP/1.1 301 Moved\r\nLocation: http://elsewhere.test/\r\n\r\n"[..],
            Error::Redirect(301),
        ),
        (
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 3\r\n\r\nno!",
            Error::Status(404),
        ),
        (b"HTTP/1.0 500 \r\n\r\n", Error::Status(500)),
        (b"HTTP/1.1 100\r\n\r\n", Error::Status(100)),
    ] {
        let mut fake = Fake::new(head, 208);
        assert_eq!(fails_before_begin(&mut fake), error);
        assert!(fake.opened.is_some());
    }
}

#[test]
fn no_content_is_empty_success() {
    let mut fake = Fake::new(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n", 208);
    let mut sink = Collect::default();
    assert_eq!(run(&mut fake, &mut sink).unwrap().delivered, 0);
    assert_eq!(sink.begins, [Some(0)]);
}

#[test]
fn headerless_no_content_is_empty_success() {
    let mut fake = Fake::new(b"HTTP/1.1 204 No Content\r\n\r\n", 208);
    let mut sink = Collect::default();
    assert_eq!(run(&mut fake, &mut sink).unwrap().delivered, 0);
    assert_eq!(sink.begins, [Some(0)]);
    // Both framing headers stay refused, also on a 204.
    let mut fake = Fake::new(
        b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nTransfer-Encoding: chunked\r\n\r\n",
        208,
    );
    assert_eq!(fails_before_begin(&mut fake), Error::Malformed);
}

#[test]
fn timeouts_from_the_tick_budget() {
    let short = Limits {
        ticks: 50,
        ..LIMITS
    };
    // Stalled before headers: no begin.
    let mut fake = Fake::new(b"", 1);
    fake.chunks.clear();
    fake.tail = Some(Ok(Recv::Again));
    let mut sink = Collect::default();
    assert_eq!(
        run_with(&mut fake, &mut sink, URL, &short),
        Err(Error::Timeout)
    );
    assert!(sink.begins.is_empty());
    // Stalled mid-body: abort once.
    let mut fake = Fake::new(&LENGTH[..LENGTH.len() - 3], 208);
    fake.tail = Some(Err(TransportError::Again));
    assert_eq!(fails_after_begin(&mut fake, &short), Error::Timeout);
    // Stalled resolution and send.
    let mut fake = Fake::new(LENGTH, 208);
    fake.resolve_again = usize::MAX;
    assert_eq!(fails_before_begin(&mut fake), Error::Timeout);
    let mut fake = Fake::new(LENGTH, 208);
    fake.send_again = usize::MAX;
    assert_eq!(fails_before_begin(&mut fake), Error::Timeout);
}

#[test]
fn transport_failure_mid_body_aborts() {
    let mut fake = Fake::new(&LENGTH[..LENGTH.len() - 3], 208);
    fake.tail = Some(Err(TransportError::Closed));
    assert_eq!(
        fails_after_begin(&mut fake, &LIMITS),
        Error::Transport(TransportError::Closed)
    );
    let mut fake = Fake::new(&LENGTH[..LENGTH.len() - 3], 208);
    fake.tail = Some(Err(TransportError::Timeout));
    assert_eq!(fails_after_begin(&mut fake, &LIMITS), Error::Timeout);
}

#[test]
fn begin_refused_reads_no_body() {
    for refusal in [SinkError::Full, SinkError::Quota] {
        let mut fake = Fake::parts(&[
            b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n",
            b"abc",
            b"def",
        ]);
        let mut sink = Collect {
            refuse: Some(refusal),
            ..Collect::default()
        };
        assert_eq!(run(&mut fake, &mut sink), Err(Error::Sink(refusal)));
        assert_eq!(sink.begins, [Some(6)]);
        assert_eq!(sink.aborts, 0);
        assert!(sink.data.is_empty());
        assert_eq!(fake.receives, 1);
        assert_eq!(fake.chunks.len(), 2);
    }
}

#[test]
fn sink_write_failure_aborts_once() {
    let mut fake = Fake::new(LENGTH, 3);
    let mut sink = Collect {
        fail_write: true,
        ..Collect::default()
    };
    assert_eq!(
        run(&mut fake, &mut sink),
        Err(Error::Sink(SinkError::Failed))
    );
    assert_eq!(sink.aborts, 1);
}

/// Deterministic LCG; no new dependencies.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

#[test]
fn random_streams_never_panic() {
    let alphabet =
        b"0123456789abcdefABCDEF;:\r\n \t-=HTTP/1.ContentLengthTransferEncodingchunked\x00\xff";
    let mut rng = Lcg(0x5eed);
    for round in 0..3000 {
        let prefix: &[u8] = match round % 3 {
            0 => b"",
            1 => b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\n",
            _ => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
        };
        let mut response = prefix.to_vec();
        let len = rng.next() as usize % 300;
        for _ in 0..len {
            let pick = rng.next() as usize;
            response.push(if pick.is_multiple_of(4) {
                pick as u8
            } else {
                alphabet[pick % alphabet.len()]
            });
        }
        let fragment = 1 + rng.next() as usize % 300;
        let mut fake = Fake::new(&response, fragment);
        let limits = Limits {
            max_body: rng.next() % 64,
            ticks: 2000,
            open_timeout_ticks: 1,
        };
        let mut sink = Collect::default();
        let result = run_with(&mut fake, &mut sink, URL, &limits);
        if let Ok(response) = result {
            assert_eq!(response.delivered as usize, sink.data.len());
            assert!(response.delivered <= limits.max_body);
        }
        let url: String = (0..rng.next() % 40)
            .map(|_| char::from(0x20 + (rng.next() % 0x5f) as u8))
            .collect();
        let _ = Url::parse(&format!("http://{url}"));
    }
}
