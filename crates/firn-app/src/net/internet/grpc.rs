//! One bidirectional gRPC call per player, over HTTP/2 and TLS.
//!
//! A single thread owns the connection. Bounded queues join it to the room
//! worker, which therefore never waits on DNS, TLS or flow control. Dropping
//! the `Socket` closes both queues, and that cancels the call.
//!
//! ```proto
//! package firn.v1;
//! service Pair {
//!   rpc Host(stream Frame) returns (stream Frame);
//!   rpc HostGroup(stream Frame) returns (stream Frame);
//!   rpc ResumeHostGroup(stream Frame) returns (stream Frame);
//!   rpc Join(stream Frame) returns (stream Frame);
//! }
//! service Mountain { rpc Ski(stream Frame) returns (stream Frame); }
//! message Frame { oneof body { bytes game = 1; string control = 2; } }
//! ```
#![forbid(unsafe_code)]

use super::{OUTBOX, POLL, PUBLIC_WINDOW, Packet, RELAY_WINDOW, group::HostTicket};
use bytes::Bytes;
use h2::{RecvStream, SendStream, client};
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, Version, header};
use std::{
    future::{pending, poll_fn},
    io::ErrorKind,
    net::SocketAddr,
    pin::pin,
    sync::Arc,
    task::Poll,
    thread,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpStream, lookup_host},
    runtime::{Builder, Runtime},
    sync::mpsc::{
        self, Receiver, Sender,
        error::{TryRecvError, TrySendError},
    },
    sync::oneshot,
    task::JoinHandle,
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    client::TlsStream,
    rustls::{ClientConfig, RootCertStore, pki_types::ServerName},
};

/// The largest application packet, as on the WebSocket transports.
const LIMIT: usize = 512;
/// Compression flag, then a big-endian message length.
const ENVELOPE: usize = 5;
/// Field tag, a length of at most two bytes, and the packet.
const MESSAGE: usize = 1 + 2 + LIMIT;
const GAME: u8 = (1 << 3) | 2;
const CONTROL: u8 = (2 << 3) | 2;

// If the writer is briefly descheduled, the room can acknowledge a whole
// delivery window, empty the game outbox and send a greeting and Away.
const SEND_QUEUE: usize = RELAY_WINDOW + OUTBOX + 2;
// The host can also receive INVITE and PAIRED before the room next runs.
const READ_QUEUE: usize = RELAY_WINDOW + 2;
/// Bytes the relay may send before we hand its earlier ones to the worker.
const READ_WINDOW: u32 = 16 * 1024;
/// Bytes h2 may hold for a slow connection.
const SEND_BUFFER: usize = 8 * 1024;

/// DNS, TCP, TLS, HTTP/2 and the response headers together.
const OPEN: Duration = Duration::from_secs(8);
/// One address. A dead IPv6 route must leave time to try IPv4.
const DIAL: Duration = Duration::from_millis(1500);
/// The longest one packet may wait for flow control.
const WRITE: Duration = Duration::from_secs(2);
/// Time to read a Join's final status if its writer stops first.
const FINAL_STATUS: Duration = Duration::from_millis(250);
/// Time to flush the cancellation after the call ends.
const FLUSH: Duration = Duration::from_millis(250);

/// The endpoint is chosen locally. Host resume requires a separate private ticket.
pub(super) enum Destination {
    Pair(Option<String>),
    HostGroup,
    ResumeHostGroup { code: String, ticket: HostTicket },
    Mountain,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    Host,
    HostGroup,
    Join,
    Mountain,
}

impl Call {
    fn can_recover(self) -> bool {
        matches!(self, Self::Join | Self::HostGroup)
    }
}

#[cfg_attr(test, derive(Debug))]
enum OpenError {
    Interrupted,
    Rejected,
}

impl From<()> for OpenError {
    fn from(_: ()) -> Self {
        Self::Rejected
    }
}

impl From<h2::Error> for OpenError {
    fn from(error: h2::Error) -> Self {
        if private_reset(&error) {
            Self::Interrupted
        } else {
            Self::Rejected
        }
    }
}

impl Destination {
    fn call(&self) -> Call {
        match self {
            Self::Pair(Some(_)) => Call::Join,
            Self::Pair(None) => Call::Host,
            Self::HostGroup | Self::ResumeHostGroup { .. } => Call::HostGroup,
            Self::Mountain => Call::Mountain,
        }
    }
}

pub(super) struct Socket {
    outgoing: Sender<Bytes>,
    incoming: Receiver<Delivery>,
    end: Option<oneshot::Sender<()>>,
    #[cfg(test)]
    before_send: Option<Box<dyn FnMut(&Packet) + Send>>,
}

type Delivery = Result<Packet, JoinReadError>;

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(super) enum JoinReadError {
    Closed,
    SeatRejected,
}

impl Socket {
    #[cfg(test)]
    pub(super) fn scripted(packets: Vec<Packet>) -> (Self, Receiver<Bytes>) {
        let (socket, _, writer) = Self::scripted_open(packets);
        (socket, writer)
    }

    #[cfg(test)]
    pub(super) fn scripted_open(packets: Vec<Packet>) -> (Self, Sender<Delivery>, Receiver<Bytes>) {
        let (received, incoming) = mpsc::channel(packets.len().max(1));
        for packet in packets {
            received.try_send(Ok(packet)).unwrap();
        }
        let (outgoing, writer) = mpsc::channel(SEND_QUEUE);
        (
            Self {
                outgoing,
                incoming,
                end: None,
                before_send: None,
            },
            received,
            writer,
        )
    }

    // Handshake completion and failure are observed through read().
    pub(super) fn connect(
        hostname: &str,
        destination: Destination,
        worker: Arc<super::Worker>,
    ) -> Result<Self, ()> {
        let code = match &destination {
            Destination::Pair(code) => code.as_deref(),
            Destination::ResumeHostGroup { code, .. } => Some(code.as_str()),
            Destination::Mountain | Destination::HostGroup => None,
        };
        if !valid(hostname, code) {
            return Err(());
        }
        let host = hostname.to_owned();
        Self::start(host.clone(), destination, worker, || async move {
            dial(&host).await
        })
    }

    fn start<T, F>(
        host: String,
        destination: Destination,
        worker: Arc<super::Worker>,
        dial: impl FnOnce() -> F + Send + 'static,
    ) -> Result<Self, ()>
    where
        T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
        F: Future<Output = Result<T, OpenError>>,
    {
        // KEEP and BEGIN can follow a full window of the departing guest's ACKs.
        let group = destination.call() == Call::HostGroup;
        let extra = if group { 2 } else { 0 };
        let (outgoing, to_send) = mpsc::channel(SEND_QUEUE + extra);
        let room = match &destination {
            Destination::Mountain => PUBLIC_WINDOW + 1,
            _ => READ_QUEUE,
        };
        let (received, incoming) = mpsc::channel(room);
        let (end, ending) = oneshot::channel();
        thread::Builder::new()
            .name("firn-room-grpc".into())
            .spawn(move || {
                // A blocking system lookup can outlive cancellation. Keep its
                // worker slot until the runtime has joined it. The queues close
                // as soon as the call ends, so neither the room nor the UI waits.
                let _guard = worker;
                let Ok(runtime) = runtime() else { return };
                runtime.block_on(run(&host, destination, to_send, received, ending, dial()));
            })
            .map_err(drop)?;
        Ok(Self {
            outgoing,
            incoming,
            end: group.then_some(end),
            #[cfg(test)]
            before_send: None,
        })
    }

    /// The room worker can give END and its final status time to travel.
    /// The game thread has already stopped waiting for this room.
    pub(super) fn finish(mut self) {
        if let Some(end) = self.end.take()
            && end.send(()).is_ok()
        {
            let until = Instant::now() + WRITE + FINAL_STATUS;
            while Instant::now() < until {
                match self.incoming.try_recv() {
                    Ok(_) => {}
                    Err(TryRecvError::Empty) => thread::sleep(POLL),
                    Err(TryRecvError::Disconnected) => break,
                }
            }
        }
    }

    /// Packets that arrived before a failure are still delivered first.
    pub(super) fn read(&mut self) -> Result<Option<Packet>, ()> {
        self.join_read().map_err(drop)
    }

    pub(super) fn join_read(&mut self) -> Result<Option<Packet>, JoinReadError> {
        match self.incoming.try_recv() {
            Ok(packet) => packet.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(JoinReadError::Closed),
        }
    }

    /// Bundle receipts with gameplay in one write. Each delivery still has
    /// its own ordered ACK on the wire, just like a private pair.
    pub(super) fn mountain_write(
        &mut self,
        receipts: usize,
        gameplay: Vec<Vec<u8>>,
    ) -> Result<bool, ()> {
        if receipts > RELAY_WINDOW || gameplay.len() > 3 {
            return Err(());
        }
        let mut body = if receipts == 0 {
            Vec::new()
        } else {
            encode(Packet::Text("ACK".into()))?.repeat(receipts)
        };
        for data in gameplay {
            body.extend_from_slice(&encode(Packet::Binary(data))?);
        }
        if body.is_empty() {
            return Err(());
        }
        match self.outgoing.try_send(body.into()) {
            Ok(()) => Ok(true),
            // An ACK for buffered data can race the trailers. Keep reading
            // through the ordered end marker, without counting a lost write.
            Err(TrySendError::Closed(_)) => Ok(false),
            Err(TrySendError::Full(_)) => Err(()),
        }
    }

    /// Queues one packet. A full queue means the connection has stalled.
    pub(super) fn send(&mut self, packet: Packet) -> Result<(), ()> {
        self.join_send(packet)?.then_some(()).ok_or(())
    }

    /// A closed writer can race the ordered status of a private call.
    pub(super) fn join_send(&mut self, packet: Packet) -> Result<bool, ()> {
        #[cfg(test)]
        if let Some(before_send) = &mut self.before_send {
            before_send(&packet);
        }
        match self.outgoing.try_send(encode(packet)?) {
            Ok(()) => Ok(true),
            Err(TrySendError::Closed(_)) => Ok(false),
            Err(TrySendError::Full(_)) => Err(()),
        }
    }
}

// The caller selects the fixed service. Accept DNS names only, never an
// authority, path, query, user info, port or address supplied by an invite.
fn valid(host: &str, code: Option<&str>) -> bool {
    host.len() <= 253
        && host
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.starts_with(|c: char| c.is_ascii_alphabetic()))
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && code.is_none_or(|s| {
            s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn runtime() -> Result<Runtime, ()> {
    Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(drop)
}

async fn run<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    host: &str,
    destination: Destination,
    to_send: Receiver<Bytes>,
    received: Sender<Delivery>,
    ending: oneshot::Receiver<()>,
    dial: impl Future<Output = Result<T, OpenError>>,
) {
    let mut driver = None;
    let kind = destination.call();
    let call = async {
        let opening = async {
            let io = dial.await?;
            open(io, host, destination, &mut driver).await
        };
        match timeout(OPEN, opening).await {
            Ok(Ok((send, body))) => {
                exchange(send, body, to_send, &received, kind, Some(ending)).await
            }
            Ok(Err(OpenError::Interrupted)) | Err(_) if kind.can_recover() => {
                let _ = received.send(Ok(Packet::Unavailable)).await;
                Err(())
            }
            _ => Err(()),
        }
    };
    let dropped = async {
        received.closed().await;
        Err(())
    };
    let _ = race(call, dropped).await;
    drop(received);
    // The stream handles are gone, so h2 resets an unfinished stream with
    // CANCEL, says goodbye and closes. Let it write that.
    if let Some(driver) = driver {
        let _ = timeout(FLUSH, driver).await;
    }
}

/// Finishes with whichever future is first, and drops the other.
async fn race<T>(a: impl Future<Output = T>, b: impl Future<Output = T>) -> T {
    let (mut a, mut b) = (pin!(a), pin!(b));
    poll_fn(|cx| match a.as_mut().poll(cx) {
        Poll::Pending => b.as_mut().poll(cx),
        ready => ready,
    })
    .await
}

/// Keep the resolver's first choice, but try the other address family
/// second. Several unreachable IPv6 addresses must not exhaust OPEN.
fn fallback(addresses: &mut [SocketAddr]) {
    if let [first, rest @ ..] = addresses
        && let Some(i) = rest
            .iter()
            .position(|next| next.is_ipv4() != first.is_ipv4())
    {
        rest[..=i].rotate_right(1);
    }
}

async fn dial(host: &str) -> Result<TlsStream<TcpStream>, OpenError> {
    let mut addresses: Vec<_> = lookup_host((host, 443))
        .await
        .map_err(|_| OpenError::Interrupted)?
        .collect();
    fallback(&mut addresses);
    let mut tcp = None;
    for address in addresses {
        if let Ok(Ok(stream)) = timeout(DIAL, TcpStream::connect(address)).await {
            tcp = Some(stream);
            break;
        }
    }
    let tcp = tcp.ok_or(OpenError::Interrupted)?;
    tcp.set_nodelay(true).map_err(|_| OpenError::Interrupted)?;

    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider();
    let mut config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(drop)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let name = ServerName::try_from(host.to_owned()).map_err(drop)?;
    let tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|error| {
            if interrupted_io(error.kind()) {
                OpenError::Interrupted
            } else {
                OpenError::Rejected
            }
        })?;
    // A server without ALPN completes the handshake without choosing h2.
    if tls.get_ref().1.alpn_protocol() != Some(b"h2".as_slice()) {
        return Err(OpenError::Rejected);
    }
    Ok(tls)
}

/// Starts the call on a connected transport. The spawned driver does all of
/// its reading and writing, and ends after the last stream handle drops.
async fn open<T>(
    io: T,
    host: &str,
    destination: Destination,
    driver: &mut Option<JoinHandle<()>>,
) -> Result<(SendStream<Bytes>, RecvStream), OpenError>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (client, connection) = client::Builder::new()
        .enable_push(false)
        .initial_window_size(READ_WINDOW)
        .max_send_buffer_size(SEND_BUFFER)
        .max_header_list_size(16 * 1024)
        .handshake::<_, Bytes>(io)
        .await?;
    *driver = Some(tokio::spawn(async move {
        // The streams report a failed connection.
        let _ = connection.await;
    }));
    let mut client = client.ready().await?;
    let headers = request(host, destination)?;
    let (response, mut send) = client.send_request(headers, false)?;
    // The relay may hold its headers until it has a first message.
    write(&mut send, encode(Packet::Text("READY".into()))?).await?;
    let response = response.await?;
    if !accepted(response.status(), response.headers()) {
        return Err(OpenError::Rejected);
    }
    Ok((send, response.into_body()))
}

fn request(host: &str, destination: Destination) -> Result<Request<()>, ()> {
    let offer_resume = matches!(destination, Destination::HostGroup);
    let (method, code) = match destination {
        Destination::Mountain => ("Mountain/Ski", None),
        Destination::Pair(None) => ("Pair/Host", None),
        Destination::HostGroup => ("Pair/HostGroup", None),
        Destination::ResumeHostGroup { code, ticket } => (
            "Pair/ResumeHostGroup",
            Some(format!("{code}.{}", ticket.as_str())),
        ),
        Destination::Pair(Some(code)) => ("Pair/Join", Some(code)),
    };
    let mut request = Request::builder()
        .version(Version::HTTP_2)
        .method(Method::POST)
        .uri(format!("https://{host}/firn.v1.{method}"))
        .header(header::CONTENT_TYPE, "application/grpc")
        .header(header::TE, "trailers")
        .body(())
        .map_err(drop)?;
    if offer_resume {
        request
            .headers_mut()
            .insert("x-firn-resume", HeaderValue::from_static("1"));
    }
    if let Some(code) = code {
        let mut bearer = HeaderValue::from_str(&format!("Bearer {code}")).map_err(drop)?;
        // Keeps it out of the HPACK tables and any debug output.
        bearer.set_sensitive(true);
        request.headers_mut().insert(header::AUTHORIZATION, bearer);
    }
    Ok(request)
}

/// A redirect is just another status that is not 200. A `grpc-status` among
/// the headers means the call ended before it began.
fn accepted(status: StatusCode, headers: &HeaderMap) -> bool {
    let mut types = headers.get_all(header::CONTENT_TYPE).iter();
    let grpc = types
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| matches!(v.trim(), "application/grpc" | "application/grpc+proto"));
    let mut encodings = headers.get_all("grpc-encoding").iter();
    let plain = encodings.next().is_none_or(|v| v == "identity");
    status == StatusCode::OK
        && grpc
        && types.next().is_none()
        && plain
        && encodings.next().is_none()
        && !headers.contains_key("grpc-status")
}

/// Runs both directions until either ends. Neither waits for the other, so
/// a full read queue never holds up a send.
async fn exchange(
    mut send: SendStream<Bytes>,
    mut body: RecvStream,
    mut to_send: Receiver<Bytes>,
    received: &Sender<Delivery>,
    kind: Call,
    ending: Option<oneshot::Receiver<()>>,
) -> Result<(), ()> {
    let mut ending = pin!(async {
        if let Some(ending) = ending
            && ending.await.is_ok()
        {
            return;
        }
        pending::<()>().await;
    });
    let sending = async {
        loop {
            let message = race(
                async {
                    ending.as_mut().await;
                    None
                },
                async { Some(to_send.recv().await) },
            )
            .await;
            let message = match message {
                Some(Some(message)) => message,
                Some(None) => return false,
                None => {
                    // Finish any frame in progress before END. A deliberate
                    // leave takes precedence over queued gameplay.
                    if let Ok(end) = encode(Packet::Text("END".into())) {
                        let _ = timeout(WRITE, async {
                            write(&mut send, end).await?;
                            send.send_data(Bytes::new(), true)
                        })
                        .await;
                    }
                    return false;
                }
            };
            match timeout(WRITE, write(&mut send, message)).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => return private_reset(&error),
                Err(_) => return true,
            }
        }
    };
    let mut reading = pin!(receive(&mut body, received, kind));
    let end = match race(async { Ok(reading.as_mut().await) }, async {
        Err(sending.await)
    })
    .await
    {
        Ok(end) => end,
        Err(interrupted) if kind.can_recover() => {
            // A write failure can be the first sign of the same reset or
            // trailer. Give the reader a bounded chance to classify it.
            to_send.close();
            match timeout(FINAL_STATUS, reading).await {
                Ok(end) => end,
                Err(_) if interrupted => Ok(ReadEnd::Reset),
                Err(_) => Err(()),
            }
        }
        Err(_) => Err(()),
    };
    if kind.can_recover() {
        to_send.close();
    }
    // For a private guest, status 14 can mean the host deliberately left.
    // Status 8 after admission can instead mean the relay cleared just its seat.
    let notice = match (kind, end) {
        (Call::Mountain, Ok(ReadEnd::Unavailable | ReadEnd::Reset))
        | (Call::Join | Call::HostGroup, Ok(ReadEnd::Exhausted | ReadEnd::Reset)) => {
            Ok(Packet::Unavailable)
        }
        // The relay detaches a resumable host on request cancellation or
        // an interrupted body read. A clean host departure uses status 0.
        (Call::HostGroup, Ok(ReadEnd::Cancelled | ReadEnd::Unavailable)) => Ok(Packet::Unavailable),
        (Call::Join, Ok(ReadEnd::NotFound)) => Err(JoinReadError::SeatRejected),
        _ => return Err(()),
    };
    // Keep this behind all DATA, even when the worker queue is full.
    let _ = received.send(notice).await;
    Err(())
}

/// Never gives h2 more than the relay has made room for. Without this wait,
/// h2 would queue everything in memory.
async fn write(stream: &mut SendStream<Bytes>, mut message: Bytes) -> Result<(), h2::Error> {
    while !message.is_empty() {
        stream.reserve_capacity(message.len());
        while stream.capacity() == 0 {
            poll_fn(|cx| stream.poll_capacity(cx))
                .await
                .ok_or_else(|| h2::Error::from(h2::Reason::STREAM_CLOSED))??;
        }
        let room = stream.capacity().min(message.len());
        stream.send_data(message.split_to(room), false)?;
    }
    Ok(())
}

enum ReadEnd {
    Reset,
    Cancelled,
    NotFound,
    Exhausted,
    Unavailable,
}

// A gateway can reset just the active stream. Keep GOAWAY, local h2
// errors, cancellation and policy resets terminal.
fn transient_reset(error: &h2::Error) -> bool {
    error
        .get_io()
        .is_some_and(|io| io.kind() == ErrorKind::ConnectionReset)
        || (error.is_remote()
            && error.is_reset()
            && error.reason() == Some(h2::Reason::INTERNAL_ERROR))
}

fn interrupted_io(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::TimedOut
    )
}

fn private_reset(error: &h2::Error) -> bool {
    transient_reset(error) || error.get_io().is_some_and(|io| interrupted_io(io.kind()))
}

/// Reopens the relay's window only once the worker's queue has every packet
/// from a chunk, so a slow worker slows the relay instead of using memory.
async fn receive(
    body: &mut RecvStream,
    received: &Sender<Delivery>,
    kind: Call,
) -> Result<ReadEnd, ()> {
    let mut decoder = Decoder::default();
    let mut delivered = false;
    while let Some(chunk) = body.data().await {
        let mut chunk = match chunk {
            Ok(data) => data,
            Err(e)
                if decoder.0.is_empty()
                    && (transient_reset(&e) || kind.can_recover() && private_reset(&e)) =>
            {
                return Ok(ReadEnd::Reset);
            }
            Err(_) => return Err(()),
        };
        let size = chunk.len();
        while let Some(packet) = decoder.take(&mut chunk)? {
            received.send(Ok(packet)).await.map_err(drop)?;
            delivered = true;
        }
        body.flow_control().release_capacity(size).map_err(drop)?;
    }
    if !decoder.0.is_empty() {
        return Err(());
    }
    let trailers = body.trailers().await.map_err(drop)?.ok_or(())?;
    let mut statuses = trailers.get_all("grpc-status").iter();
    match (statuses.next(), statuses.next()) {
        (Some(status), None) if status == "1" => Ok(ReadEnd::Cancelled),
        // Join uses the same rejection for a missing invitation and an
        // occupied seat. Only a guest reusing its own invite can retry it.
        (Some(status), None) if status == "5" && !delivered => Ok(ReadEnd::NotFound),
        (Some(status), None) if status == "8" => Ok(ReadEnd::Exhausted),
        (Some(status), None) if status == "14" => Ok(ReadEnd::Unavailable),
        _ => Err(()),
    }
}

/// One uncompressed gRPC envelope around one `Frame`.
fn encode(packet: Packet) -> Result<Bytes, ()> {
    let (tag, data) = match packet {
        Packet::Unavailable => return Err(()),
        Packet::Text(s) => (CONTROL, s.into_bytes()),
        Packet::Binary(b) => (GAME, b),
    };
    if !(1..=LIMIT).contains(&data.len()) {
        return Err(());
    }
    let mut frame = Vec::with_capacity(MESSAGE);
    frame.push(tag);
    if data.len() < 0x80 {
        frame.push(data.len() as u8);
    } else {
        frame.extend([data.len() as u8 | 0x80, (data.len() >> 7) as u8]);
    }
    frame.extend(data);

    let mut out = Vec::with_capacity(ENVELOPE + frame.len());
    out.push(0);
    out.extend((frame.len() as u32).to_be_bytes());
    out.extend(frame);
    Ok(out.into())
}

/// The relay sends exactly one field, so anything else is an error rather
/// than an unknown field to skip.
fn decode(frame: &[u8]) -> Result<Packet, ()> {
    let (tag, rest) = frame.split_first().ok_or(())?;
    let (len, data) = match rest {
        [a, data @ ..] if *a < 0x80 => (usize::from(*a), data),
        [a, b, data @ ..] if (1..0x80).contains(b) => {
            (usize::from(*a & 0x7f) | (usize::from(*b) << 7), data)
        }
        _ => return Err(()),
    };
    if len != data.len() || !(1..=LIMIT).contains(&len) {
        return Err(());
    }
    match *tag {
        GAME => Ok(Packet::Binary(data.to_vec())),
        CONTROL => String::from_utf8(data.to_vec())
            .map(Packet::Text)
            .map_err(drop),
        _ => Err(()),
    }
}

/// Joins messages that DATA frames split anywhere. Holds at most one.
#[derive(Default)]
struct Decoder(Vec<u8>);

impl Decoder {
    /// Takes the next whole message from `input`. `None` means all of
    /// `input` is used and the message needs more.
    fn take(&mut self, input: &mut Bytes) -> Result<Option<Packet>, ()> {
        loop {
            let need = match self.0.first_chunk::<ENVELOPE>() {
                None => ENVELOPE,
                Some(&[compressed, a, b, c, d]) => {
                    let len = u32::from_be_bytes([a, b, c, d]) as usize;
                    if compressed != 0 || !(1..=MESSAGE).contains(&len) {
                        return Err(());
                    }
                    ENVELOPE + len
                }
            };
            if self.0.len() == need {
                let packet = decode(&self.0[ENVELOPE..])?;
                self.0.clear();
                return Ok(Some(packet));
            }
            if input.is_empty() {
                return Ok(None);
            }
            let n = input.len().min(need - self.0.len());
            self.0.extend_from_slice(&input.split_to(n));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderName;

    const HOST: &str = "ski.example.test";

    fn envelope(frame: &[u8]) -> Vec<u8> {
        let mut out = vec![0];
        out.extend((frame.len() as u32).to_be_bytes());
        out.extend(frame);
        out
    }

    /// Feeds the pieces in order and collects every packet.
    fn feed<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> Result<Vec<Packet>, ()> {
        let mut decoder = Decoder::default();
        let mut packets = Vec::new();
        for piece in pieces {
            let mut piece = Bytes::copy_from_slice(piece);
            while let Some(packet) = decoder.take(&mut piece)? {
                packets.push(packet);
            }
        }
        Ok(packets)
    }

    #[test]
    fn the_encoding_matches_the_proto() {
        assert_eq!(
            encode(Packet::Text("READY".into())).unwrap(),
            &b"\0\0\0\0\x07\x12\x05READY"[..]
        );
        assert_eq!(
            encode(Packet::Binary(vec![7; 3])).unwrap(),
            &[0, 0, 0, 0, 5, 0x0a, 3, 7, 7, 7][..]
        );
        let full = encode(Packet::Binary(vec![7; LIMIT])).unwrap();
        assert_eq!(full[..8], [0, 0, 0, 2, 3, 0x0a, 0x80, 4]);
        assert_eq!(full.len(), ENVELOPE + MESSAGE);

        assert!(encode(Packet::Binary(Vec::new())).is_err());
        assert!(encode(Packet::Text(String::new())).is_err());
        assert!(encode(Packet::Binary(vec![7; LIMIT + 1])).is_err());
    }

    #[test]
    fn messages_survive_any_fragmentation() {
        let packets = || {
            vec![
                Packet::Text("°".into()),
                Packet::Binary(vec![1]),
                Packet::Binary(vec![2; 127]),
                Packet::Binary(vec![3; 128]),
                Packet::Text("x".repeat(LIMIT)),
            ]
        };
        let stream: Vec<u8> = packets()
            .into_iter()
            .flat_map(|p| encode(p).unwrap())
            .collect();
        for size in 1..=stream.len() {
            assert_eq!(feed(stream.chunks(size)), Ok(packets()), "size {size}");
        }
        for at in 0..=stream.len() {
            let (a, b) = stream.split_at(at);
            assert_eq!(feed([a, &[], b]), Ok(packets()), "split at {at}");
        }
    }

    #[test]
    fn an_unfinished_message_is_not_delivered() {
        let whole = encode(Packet::Binary(vec![9; 200])).unwrap();
        for end in 0..whole.len() {
            assert_eq!(feed([&whole[..end]]), Ok(Vec::new()));
        }
    }

    #[test]
    fn a_bad_envelope_fails_before_its_body_arrives() {
        for bad in [
            [1, 0, 0, 0, 3],    // compressed
            [2, 0, 0, 0, 3],    // reserved flag
            [0x80, 0, 0, 0, 3], // gRPC-Web trailers
            [0, 0, 0, 0, 0],    // no body set
            [0, 0, 0, 2, 4],    // one byte too long
            [0, 255, 255, 255, 255],
        ] {
            assert_eq!(feed([&bad[..]]), Err(()));
            assert_eq!(feed(bad.chunks(1)), Err(()));
        }
    }

    #[test]
    fn a_bad_frame_fails() {
        let mut long = vec![GAME, 0x81, 4];
        long.resize(MESSAGE, 0);
        for bad in [
            &[GAME][..],
            &[GAME, 0],                            // empty packet
            &[GAME, 2, 1],                         // short
            &[GAME, 1, 1, 1],                      // trailing byte
            &[GAME, 1, 1, CONTROL, 1, b'x'],       // two fields
            &[GAME, 0x80],                         // length cut off
            &[GAME, 0x81, 0x80, 0, 1],             // length too long
            &[GAME, 0xff, 0xff, 0xff, 0xff, 0x0f], // huge length
            &[1 << 3, 1],                          // wrong wire type
            &[(3 << 3) | 2, 1, 1],                 // unknown field
            &[CONTROL, 1, 0xff],                   // not UTF-8
            &long,
        ] {
            assert_eq!(feed([&envelope(bad)[..]]), Err(()), "{bad:?}");
        }
        // Good messages ahead of a bad one do not hide it.
        let mut stream = envelope(&[GAME, 1, 1]);
        stream.extend(envelope(&[GAME, 0]));
        assert_eq!(feed([&stream[..]]), Err(()));
    }

    #[test]
    fn only_join_and_host_resume_can_have_a_bearer_header() {
        let shared = request(HOST, Destination::Mountain).unwrap();
        assert_eq!(shared.uri().path(), "/firn.v1.Mountain/Ski");
        assert!(!shared.headers().contains_key(header::AUTHORIZATION));
        let host = request(HOST, Destination::Pair(None)).unwrap();
        assert_eq!(host.uri(), "https://ski.example.test/firn.v1.Pair/Host");
        assert_eq!(host.headers()[header::TE], "trailers");
        assert_eq!(host.headers().len(), 2);
        let group = request(HOST, Destination::HostGroup).unwrap();
        assert_eq!(group.uri().path(), "/firn.v1.Pair/HostGroup");
        assert_eq!(group.headers()["x-firn-resume"], "1");
        assert!(!group.headers().contains_key(header::AUTHORIZATION));

        let code = "0123456789abcdef".repeat(2);
        let join = request(HOST, Destination::Pair(Some(code.to_string()))).unwrap();
        assert_eq!(join.uri(), "https://ski.example.test/firn.v1.Pair/Join");
        let bearer = &join.headers()[header::AUTHORIZATION];
        let ticket = "fedcba9876543210".repeat(2);
        let resume = request(
            HOST,
            Destination::ResumeHostGroup {
                code: code.clone(),
                ticket: HostTicket::parse(&ticket).unwrap(),
            },
        )
        .unwrap();
        assert_eq!(resume.uri().path(), "/firn.v1.Pair/ResumeHostGroup");
        assert!(!resume.headers().contains_key("x-firn-resume"));
        let proof = &resume.headers()[header::AUTHORIZATION];
        assert!(proof.is_sensitive());
        assert!(*proof == format!("Bearer {code}.{ticket}"));
        assert_eq!(bearer, &format!("Bearer {code}"));
        assert!(bearer.is_sensitive());
        assert_eq!(join.headers().len(), 3);
    }

    #[test]
    fn the_invite_cannot_change_the_service_or_add_headers() {
        let code = "0123456789abcdef".repeat(2);
        assert!(valid(HOST, None));
        assert!(valid(HOST, Some(&code)));
        for bad in [
            "",
            "127.0.0.1",
            "[::1]",
            "a..b",
            "a.b/c",
            "a.b:443",
            "a@b.c",
            "a.b?q",
            "a.b#f",
            "a.b\0",
        ] {
            assert!(!valid(bad, None), "{bad:?}");
        }
        for bad in [
            "",
            &code[..31],
            &code.to_uppercase(),
            &format!("{}\r\n", &code[..30]),
        ] {
            assert!(!valid(HOST, Some(bad)), "{bad:?}");
        }
    }

    #[test]
    fn only_an_open_uncompressed_grpc_response_is_accepted() {
        let check = |status: u16, fields: &[(&'static str, &'static str)]| {
            let headers = fields
                .iter()
                .map(|&(k, v)| (HeaderName::from_static(k), HeaderValue::from_static(v)))
                .collect::<HeaderMap>();
            accepted(StatusCode::from_u16(status).unwrap(), &headers)
        };
        let grpc = ("content-type", "application/grpc");
        assert!(check(200, &[grpc]));
        assert!(check(200, &[("content-type", "application/grpc+proto")]));
        assert!(check(200, &[grpc, ("grpc-encoding", "identity")]));

        assert!(!check(302, &[grpc]));
        assert!(!check(503, &[grpc]));
        assert!(!check(200, &[]));
        assert!(!check(200, &[("content-type", "text/html")]));
        assert!(!check(200, &[("content-type", "application/grpc-web")]));
        assert!(!check(200, &[grpc, ("grpc-encoding", "gzip")]));
        assert!(!check(200, &[grpc, ("grpc-status", "7")]));
        assert!(!check(200, &[grpc, ("grpc-status", "14")]));
    }

    #[test]
    fn dial_tries_both_families_before_repeating_one() {
        let v6 = |last| SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, last], 443));
        let v4 = |last| SocketAddr::from(([192, 0, 2, last], 443));
        let mut both = [v6(1), v6(2), v6(3), v4(1), v4(2)];
        fallback(&mut both);
        assert_eq!(both, [v6(1), v4(1), v6(2), v6(3), v4(2)]);
        let mut only = [v4(1), v4(2)];
        fallback(&mut only);
        assert_eq!(only, [v4(1), v4(2)]);
        fallback(&mut []);
    }

    #[test]
    fn shared_writes_keep_individual_deliveries_and_game_order() {
        let (_received, incoming) = mpsc::channel(1);
        let (outgoing, mut writer) = mpsc::channel(1);
        let mut room = Socket {
            outgoing,
            incoming,
            end: None,
            before_send: None,
        };
        assert!(room.mountain_write(257, vec![]).is_err());
        assert!(room.mountain_write(0, vec![]).is_err());
        room.mountain_write(256, vec![vec![2; 278], vec![4; 510]])
            .unwrap();
        let mut bytes = writer.try_recv().unwrap();
        let mut decoder = Decoder::default();
        for _ in 0..256 {
            assert_eq!(
                decoder.take(&mut bytes),
                Ok(Some(Packet::Text("ACK".into())))
            );
        }
        assert_eq!(
            decoder.take(&mut bytes),
            Ok(Some(Packet::Binary(vec![2; 278])))
        );
        assert_eq!(
            decoder.take(&mut bytes),
            Ok(Some(Packet::Binary(vec![4; 510])))
        );
        assert!(bytes.is_empty());
        assert!(writer.try_recv().is_err());
    }

    #[test]
    fn a_delayed_writer_holds_one_ack_window_and_a_full_game_outbox() {
        let (received, incoming) = mpsc::channel(READ_QUEUE);
        let (outgoing, mut writer) = mpsc::channel(SEND_QUEUE);
        let mut room = Socket {
            outgoing,
            incoming,
            end: None,
            before_send: None,
        };
        // The relay can deliver all 256 outstanding messages while this
        // thread is paused. The connection may then take its own turn off.
        for i in 0..256 {
            received
                .try_send(Ok(Packet::Binary(vec![i as u8])))
                .unwrap();
        }
        for i in 0..256 {
            assert_eq!(room.read(), Ok(Some(Packet::Binary(vec![i as u8]))));
            assert!(
                room.send(Packet::Text("ACK".into())).is_ok(),
                "ACK {}",
                i + 1
            );
        }
        for i in 0..64 {
            room.send(Packet::Binary(vec![i])).unwrap();
        }
        // A covered window can also send its last greeting and Away.
        for _ in 0..2 {
            room.send(Packet::Binary(vec![1])).unwrap();
        }
        assert!(room.send(Packet::Binary(vec![2])).is_err());
        for _ in 0..256 {
            assert_eq!(
                writer.try_recv().unwrap(),
                encode(Packet::Text("ACK".into())).unwrap()
            );
        }
        for i in 0..64 {
            assert_eq!(
                writer.try_recv().unwrap(),
                encode(Packet::Binary(vec![i])).unwrap()
            );
        }
        assert_eq!(writer.len(), 2);
    }

    #[test]
    fn reject_noncanonical_lengths_and_ambiguous_headers() {
        assert!(decode(&[GAME, 0x81, 0, 1]).is_err());
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/grpc"),
        );
        assert!(accepted(StatusCode::OK, &headers));
        headers.append(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
        assert!(!accepted(StatusCode::OK, &headers));
        headers.remove(header::CONTENT_TYPE);
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/grpc"),
        );
        headers.insert("grpc-encoding", HeaderValue::from_static("identity"));
        headers.append("grpc-encoding", HeaderValue::from_static("gzip"));
        assert!(!accepted(StatusCode::OK, &headers));
    }

    // An in-memory relay with a window far smaller than one packet, talking
    // to a worker that does not read until all of its sends have arrived.
    #[test]
    fn both_directions_respect_flow_control() {
        let packets = 3 * (READ_QUEUE + READ_WINDOW as usize / LIMIT);
        check_backpressure(Destination::Pair(None), READ_QUEUE, packets);
    }

    #[test]
    fn public_bursts_wait_for_room_in_the_grpc_reader() {
        check_backpressure(Destination::Mountain, PUBLIC_WINDOW + 1, 15 * 256);
    }

    #[test]
    fn unavailable_survives_a_full_queue_after_admission() {
        assert_eq!(
            ending(Destination::Mountain, &["14"], &[]),
            Some(Packet::Unavailable)
        );
        assert!(encode(Packet::Unavailable).is_err());
    }

    #[test]
    fn private_resource_exhaustion_is_ordered_after_complete_gameplay() {
        let guest = || Destination::Pair(Some("a1".repeat(16)));
        assert_eq!(ending(guest(), &["8"], &[]), Some(Packet::Unavailable));
        assert_eq!(ending(guest(), &["8"], &[0, 0]), None);
        assert_eq!(ending(guest(), &["8", "8"], &[]), None);
        for status in ["0", "1", "3", "4", "5", "7", "9", "12", "14"] {
            assert_eq!(ending(guest(), &[status], &[]), None);
        }
        for destination in [Destination::Mountain, Destination::Pair(None)] {
            assert_eq!(ending(destination, &["8"], &[]), None);
        }
    }

    #[test]
    fn a_private_guest_can_observe_a_remote_internal_reset() {
        use h2::Reason;
        let reset = |reason| {
            ending_with_fault(
                Destination::Pair(Some("a1".repeat(16))),
                &[],
                &[],
                Some(Failure::Reset(reason)),
            )
        };
        assert_eq!(reset(Reason::INTERNAL_ERROR), Some(Packet::Unavailable));
        assert_eq!(reset(Reason::CANCEL), None);
    }

    #[test]
    fn private_write_timeout_respects_a_terminal_trailer() {
        for status in ["0", "14", "7", "3"] {
            assert_eq!(
                ending_with_fault(
                    Destination::Pair(Some("a1".repeat(16))),
                    &[],
                    &[],
                    Some(Failure::StalledWrite(status)),
                ),
                None
            );
        }
    }

    #[test]
    fn trailers_only_recover_a_complete_public_stream_with_one_status_14() {
        for statuses in [
            &[][..],
            &["0"],
            &["7"],
            &["13"],
            &["014"],
            &["14", "14"],
            &["14", "7"],
        ] {
            assert_eq!(ending(Destination::Mountain, statuses, &[]), None);
        }
        for tail in [
            &[0, 0][..],
            &[0, 0, 0, 0, 3, CONTROL, 1],
            &[1, 0, 0, 0, 1, 0],
        ] {
            assert_eq!(ending(Destination::Mountain, &["14"], tail), None);
        }
        for code in [None, Some("a1".repeat(16))] {
            assert_eq!(ending(Destination::Pair(code), &["14"], &[]), None);
        }
    }

    fn ending(
        destination: Destination,
        statuses: &[&'static str],
        tail: &'static [u8],
    ) -> Option<Packet> {
        ending_with_fault(destination, statuses, tail, None)
    }

    #[test]
    fn an_admitted_public_stream_can_recover_a_tcp_reset() {
        use std::io::ErrorKind::{ConnectionReset, UnexpectedEof};
        for (destination, error, expected) in [
            (
                Destination::Mountain,
                ConnectionReset,
                Some(Packet::Unavailable),
            ),
            (Destination::Mountain, UnexpectedEof, None),
            (Destination::Pair(None), ConnectionReset, None),
        ] {
            assert_eq!(
                ending_with_fault(destination, &[], &[], Some(Failure::Io(error))),
                expected
            );
        }
    }

    #[test]
    fn only_a_remote_internal_reset_between_messages_allows_recovery() {
        use h2::Reason;
        let reset = |destination, tail, reason| {
            ending_with_fault(destination, &[], tail, Some(Failure::Reset(reason)))
        };
        assert_eq!(
            reset(Destination::Mountain, &[], Reason::INTERNAL_ERROR),
            Some(Packet::Unavailable)
        );
        for reason in [
            Reason::NO_ERROR,
            Reason::CANCEL,
            Reason::PROTOCOL_ERROR,
            Reason::REFUSED_STREAM,
            Reason::ENHANCE_YOUR_CALM,
            Reason::INADEQUATE_SECURITY,
        ] {
            assert_eq!(reset(Destination::Mountain, &[], reason), None);
        }
        assert_eq!(
            reset(Destination::Pair(None), &[], Reason::INTERNAL_ERROR),
            None
        );
        assert_eq!(
            reset(Destination::HostGroup, &[], Reason::INTERNAL_ERROR),
            Some(Packet::Unavailable)
        );
        assert_eq!(
            reset(Destination::Mountain, &[0, 0], Reason::INTERNAL_ERROR),
            None
        );
    }

    enum Failure {
        Io(std::io::ErrorKind),
        Reset(h2::Reason),
        StalledWrite(&'static str),
    }

    /// Trigger one transport error after the worker has drained the last
    /// valid message. Keep the peer alive so this is not a clean EOF/RST_STREAM.
    struct Fault {
        read: tokio::io::ReadHalf<tokio::io::DuplexStream>,
        fault: Option<tokio::sync::oneshot::Receiver<std::io::ErrorKind>>,
    }
    impl AsyncRead for Fault {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            use std::pin::Pin;
            if let Some(rx) = self.fault.as_mut()
                && let Poll::Ready(r) = Pin::new(rx).poll(cx)
            {
                self.fault = None;
                if let Ok(kind) = r {
                    return Poll::Ready(Err(kind.into()));
                }
            }
            Pin::new(&mut self.read).poll_read(cx, buf)
        }
    }

    fn ending_with_fault(
        destination: Destination,
        statuses: &[&'static str],
        tail: &'static [u8],
        failure: Option<Failure>,
    ) -> Option<Packet> {
        let kind = destination.call();
        let game = move || match kind {
            Call::Mountain => [
                Packet::Text("MOUNTAIN 3".into()),
                Packet::Text("PING".into()),
            ],
            Call::Join => [Packet::Text("PAIRED".into()), Packet::Binary(vec![1; 32])],
            Call::Host | Call::HostGroup => [
                Packet::Text(format!("GROUP {}", "a1".repeat(16))),
                Packet::Text("MATCH 1".into()),
            ],
        };
        let mut trailers = HeaderMap::new();
        for &status in statuses {
            trailers.append("grpc-status", HeaderValue::from_static(status));
        }
        runtime().unwrap().block_on(async move {
            let (near, far) = tokio::io::duplex(1024);
            let (read, writer) = tokio::io::split(near);
            let (fail, fault) = tokio::sync::oneshot::channel();
            let near = tokio::io::join(
                Fault {
                    read,
                    fault: Some(fault),
                },
                writer,
            );
            let inject = failure.is_some();
            let relay = tokio::spawn(async move {
                let mut connection = h2::server::Builder::new()
                    .initial_window_size(1024)
                    .handshake::<_, Bytes>(far)
                    .await
                    .unwrap();
                let (request, mut respond) = connection.accept().await.unwrap().unwrap();
                tokio::spawn(async move { while let Some(Ok(_)) = connection.accept().await {} });
                let mut body = request.into_body();
                assert_eq!(
                    body.data().await.unwrap().unwrap(),
                    encode(Packet::Text("READY".into())).unwrap()
                );
                let response = http::Response::builder()
                    .header(header::CONTENT_TYPE, "application/grpc")
                    .body(())
                    .unwrap();
                let mut send = respond.send_response(response, false).unwrap();
                for packet in game() {
                    write(&mut send, encode(packet).unwrap()).await.unwrap();
                }
                write(&mut send, Bytes::from_static(tail)).await.unwrap();
                if inject {
                    return Some((send, body));
                }
                if trailers.is_empty() {
                    send.send_data(Bytes::new(), true).unwrap();
                } else {
                    send.send_trailers(trailers).unwrap();
                }
                None
            });
            let mut driver = None;
            let (send, body) = open(near, HOST, destination, &mut driver).await.unwrap();
            let (outgoing, to_send) = mpsc::channel(1);
            let (received, mut incoming) = mpsc::channel(1);
            let call =
                tokio::spawn(
                    async move { exchange(send, body, to_send, &received, kind, None).await },
                );
            let mut live = relay.await.unwrap();
            for packet in game() {
                assert_eq!(incoming.recv().await, Some(Ok(packet)));
            }
            match failure {
                Some(Failure::Io(error)) => fail.send(error).unwrap(),
                Some(Failure::Reset(reason)) => live.as_mut().unwrap().0.send_reset(reason),
                Some(Failure::StalledWrite(status)) => {
                    // The server never replenishes the upload window. Wait
                    // for the client to stop writing before ending the call.
                    outgoing.send(Bytes::from(vec![0; 2048])).await.unwrap();
                    timeout(WRITE + Duration::from_secs(1), outgoing.closed())
                        .await
                        .unwrap();
                    let mut trailers = HeaderMap::new();
                    trailers.insert("grpc-status", HeaderValue::from_static(status));
                    live.as_mut().unwrap().0.send_trailers(trailers).unwrap();
                }
                None => {}
            }
            let end = timeout(Duration::from_secs(3), incoming.recv())
                .await
                .unwrap();
            assert_eq!(incoming.recv().await, None);
            assert_eq!(call.await.unwrap(), Err(()));
            end.map(Result::unwrap)
        })
    }

    fn check_backpressure(destination: Destination, room: usize, packets: usize) {
        let kind = destination.call();
        const SENT: usize = 40;
        // The reader stays paused until the relay has received all uploads.
        // Exceed the queue and h2 window so the relay cannot finish early
        // and close a still-uploading stream.
        assert!(packets > room + READ_WINDOW as usize / LIMIT);
        let game = |i: usize| Packet::Binary(vec![i as u8; LIMIT]);

        runtime().unwrap().block_on(async move {
            let (near, far) = tokio::io::duplex(1024);
            let relay = tokio::spawn(async move {
                let mut connection = h2::server::Builder::new()
                    .initial_window_size(64)
                    .handshake::<_, Bytes>(far)
                    .await
                    .unwrap();
                let (request, mut respond) = connection.accept().await.unwrap().unwrap();
                tokio::spawn(async move { while let Some(Ok(_)) = connection.accept().await {} });

                let reader = tokio::spawn(async move {
                    let mut body = request.into_body();
                    let mut decoder = Decoder::default();
                    let mut uploads = Vec::new();
                    while uploads.len() < 1 + SENT {
                        let mut chunk = body.data().await.unwrap().unwrap();
                        body.flow_control().release_capacity(chunk.len()).unwrap();
                        while let Some(packet) = decoder.take(&mut chunk).unwrap() {
                            uploads.push(packet);
                        }
                    }
                    uploads
                });
                let writer = tokio::spawn(async move {
                    let response = http::Response::builder()
                        .header(header::CONTENT_TYPE, "application/grpc")
                        .body(())
                        .unwrap();
                    let mut send = respond.send_response(response, false).unwrap();
                    for i in 0..packets {
                        write(&mut send, encode(game(i)).unwrap()).await.unwrap();
                    }
                    let mut trailers = HeaderMap::new();
                    trailers.insert("grpc-status", HeaderValue::from_static("0"));
                    send.send_trailers(trailers).unwrap();
                });
                (reader, writer)
            });

            let mut driver = None;
            let (send, body) = open(near, HOST, destination, &mut driver).await.unwrap();
            let (outgoing, to_send) = mpsc::channel(SEND_QUEUE);
            let (received, mut incoming) = mpsc::channel(room);
            let call =
                tokio::spawn(
                    async move { exchange(send, body, to_send, &received, kind, None).await },
                );
            for i in 0..SENT {
                outgoing.send(encode(game(i)).unwrap()).await.unwrap();
            }

            let (reader, writer) = relay.await.unwrap();
            let mut expected = vec![Packet::Text("READY".into())];
            expected.extend((0..SENT).map(game));
            assert_eq!(reader.await.unwrap(), expected);
            // The queue and window hold less than half of what it has to say.
            assert!(!writer.is_finished());

            for i in 0..packets {
                assert_eq!(incoming.recv().await, Some(Ok(game(i))));
            }
            // An OK status is still the end of the room.
            assert_eq!(incoming.recv().await, None);
            assert_eq!(call.await.unwrap(), Err(()));
            writer.await.unwrap();
        });
    }
}

#[cfg(test)]
#[path = "grpc/loopback.rs"]
mod loopback;
