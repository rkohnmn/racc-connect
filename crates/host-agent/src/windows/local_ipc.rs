//! Windows named-pipe transport for bounded host-agent local IPC.
//!
//! The pipe accepts only its local owner, administrators, and SYSTEM;
//! remote pipe clients are rejected by the kernel. Message parsing and bounds
//! are enforced by the platform-neutral core IPC module.

use super::hosting::{HostingControl, HostingState};
use crate::control_server::TailscaleAllowlistAuthorizer;
use crate::local_ipc::{serve_local_ipc_connection, LocalIpcHandler};
use racc_core::ipc::{
    write_server_message, AllowlistEntry, HelperState, HostStatus, IpcEvent, IpcFailureCode,
    IpcRequest, IpcRequestHandler, IpcResponse, IpcServerMessage, PeerAction, PendingPeer,
    MAX_IPC_FRAME_BYTES, MAX_IPC_TEXT_BYTES, MAX_PEER_LIST_ENTRIES,
};
#[cfg(test)]
use racc_core::HostRuntime;
use racc_core::IpcClient;
#[cfg(test)]
use racc_identity::SystemProcessRunner;
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
    HLOCAL, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_CREATION_DISPOSITION, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_MODE, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, NAMED_PIPE_MODE, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// Live request handler shared by the Windows foreground host helper.
pub struct WindowsHostIpcHandler {
    hosting: HostingControl,
    authorizer: Arc<Mutex<TailscaleAllowlistAuthorizer>>,

    last_pending: BTreeMap<String, PendingPeer>,
}

impl WindowsHostIpcHandler {
    /// Creates a client handler backed by shared host and allowlist state.
    pub(crate) fn new(
        hosting: HostingControl,
        authorizer: Arc<Mutex<TailscaleAllowlistAuthorizer>>,
    ) -> Self {
        Self {
            hosting,
            authorizer,

            last_pending: BTreeMap::new(),
        }
    }

    fn pending_snapshot(&self) -> Vec<PendingPeer> {
        lock(&self.authorizer).pending_peers()
    }

    fn update_pending_baseline(&mut self) -> Vec<PendingPeer> {
        let peers = self.pending_snapshot();
        self.last_pending = peers
            .iter()
            .cloned()
            .map(|peer| (peer.node_id.clone(), peer))
            .collect();
        peers
    }

    fn finish_runtime_pending(&self, node_id: &str) {
        if let HostingState::Running(runtime) = self.hosting.snapshot() {
            let _ = lock(&runtime).finish_pending_decision(node_id);
        }
    }

    fn valid_peer_texts(peers: &[PendingPeer]) -> bool {
        peers.iter().all(|peer| {
            peer.node_id.len() <= MAX_IPC_TEXT_BYTES
                && peer.display_name.len() <= MAX_IPC_TEXT_BYTES
                && peer.login_name.len() <= MAX_IPC_TEXT_BYTES
        })
    }

    fn approved_peers(&self) -> Result<Vec<AllowlistEntry>, IpcResponse> {
        let peers = lock(&self.authorizer).approved_peers();
        if peers.len() > MAX_PEER_LIST_ENTRIES
            || peers.iter().any(|peer| {
                peer.node_id.len() > MAX_IPC_TEXT_BYTES
                    || peer.display_name.len() > MAX_IPC_TEXT_BYTES
                    || peer.login_name.len() > MAX_IPC_TEXT_BYTES
            })
        {
            return Err(unavailable());
        }
        let response = IpcResponse::Allowlist {
            peers: peers.clone(),
        };
        if !response_fits_frame(&response) {
            return Err(unavailable());
        }
        Ok(peers)
    }
}

impl IpcRequestHandler for WindowsHostIpcHandler {
    fn handle(&mut self, request: IpcRequest) -> IpcResponse {
        match request {
            IpcRequest::GetStatus => {
                let (hosting_enabled, helper_state, connected_viewers) =
                    match self.hosting.snapshot() {
                        HostingState::Idle(state) => (false, state, 0),
                        HostingState::Running(runtime) => {
                            let runtime = lock(&runtime);
                            let status = runtime.status();
                            match status.phase {
                                racc_core::HostRuntimePhase::WaitingForTailscale => {
                                    (false, HelperState::NeedsAttention, 0)
                                }
                                racc_core::HostRuntimePhase::BindReady
                                | racc_core::HostRuntimePhase::ViewerConnected => (
                                    true,
                                    HelperState::Running,
                                    u32::from(status.viewer_connected),
                                ),
                                racc_core::HostRuntimePhase::Stopped => {
                                    (false, HelperState::Stopped, 0)
                                }
                            }
                        }
                    };
                IpcResponse::Status {
                    status: HostStatus {
                        hosting_enabled,
                        helper_state,
                        connected_viewers,
                        pending_approvals: u32::try_from(self.pending_snapshot().len())
                            .unwrap_or(u32::MAX),
                        screen_recording_granted: None,
                        accessibility_granted: None,
                    },
                }
            }
            IpcRequest::SetHostingEnabled { enabled } => {
                if self.hosting.request(enabled) {
                    IpcResponse::HostingEnabled { enabled }
                } else {
                    unavailable()
                }
            }
            IpcRequest::ListAllowlist => match self.approved_peers() {
                Ok(peers) => IpcResponse::Allowlist { peers },
                Err(response) => response,
            },
            IpcRequest::Approve { node_id } => {
                let is_pending = lock(&self.authorizer)
                    .pending_peers()
                    .iter()
                    .any(|peer| peer.node_id == node_id);
                if !is_pending {
                    return peer_not_found();
                }
                if lock(&self.authorizer)
                    .approve_pending(&node_id, unix_seconds())
                    .is_err()
                {
                    return unavailable();
                }
                self.finish_runtime_pending(&node_id);
                IpcResponse::ActionApplied {
                    action: PeerAction::Approve,
                    node_id,
                }
            }
            IpcRequest::Reject { node_id } => {
                let is_pending = lock(&self.authorizer)
                    .pending_peers()
                    .iter()
                    .any(|peer| peer.node_id == node_id);
                if !is_pending {
                    return peer_not_found();
                }
                if lock(&self.authorizer)
                    .reject_pending(&node_id, unix_seconds())
                    .is_err()
                {
                    return unavailable();
                }
                self.finish_runtime_pending(&node_id);
                IpcResponse::ActionApplied {
                    action: PeerAction::Reject,
                    node_id,
                }
            }
            IpcRequest::Remove { node_id } => {
                let is_approved = lock(&self.authorizer)
                    .approved_peers()
                    .iter()
                    .any(|peer| peer.node_id == node_id);
                if !is_approved {
                    return peer_not_found();
                }
                if lock(&self.authorizer).remove_approved(&node_id).is_err() {
                    return unavailable();
                }
                IpcResponse::ActionApplied {
                    action: PeerAction::Remove,
                    node_id,
                }
            }
            IpcRequest::SubscribePending => {
                let peers = self.update_pending_baseline();
                if !Self::valid_peer_texts(&peers) || peers.len() > MAX_PEER_LIST_ENTRIES {
                    unavailable()
                } else {
                    let response = IpcResponse::PendingSnapshot { peers };
                    if response_fits_frame(&response) {
                        response
                    } else {
                        unavailable()
                    }
                }
            }
        }
    }
}

impl LocalIpcHandler for WindowsHostIpcHandler {
    fn next_pending_event(&mut self, timeout: Duration) -> Option<IpcEvent> {
        thread::sleep(timeout);
        let current = self.pending_snapshot();
        if let Some(peer) = current.iter().find(|peer| {
            self.last_pending.get(&peer.node_id) != Some(*peer)
                && peer.node_id.len() <= MAX_IPC_TEXT_BYTES
                && peer.display_name.len() <= MAX_IPC_TEXT_BYTES
                && peer.login_name.len() <= MAX_IPC_TEXT_BYTES
        }) {
            self.last_pending.insert(peer.node_id.clone(), peer.clone());
            return Some(IpcEvent::PendingAdded { peer: peer.clone() });
        }
        if let Some(node_id) = self
            .last_pending
            .keys()
            .find(|node_id| !current.iter().any(|peer| &peer.node_id == *node_id))
            .cloned()
        {
            self.last_pending.remove(&node_id);
            return Some(IpcEvent::PendingRemoved { node_id });
        }
        None
    }
}

fn response_fits_frame(response: &IpcResponse) -> bool {
    let mut frame = Vec::new();
    write_server_message(&mut frame, &IpcServerMessage::Response(response.clone())).is_ok()
        && frame.len() <= MAX_IPC_FRAME_BYTES + 4
}

fn unavailable() -> IpcResponse {
    IpcResponse::Failure {
        code: IpcFailureCode::Unavailable,
    }
}

fn peer_not_found() -> IpcResponse {
    IpcResponse::Failure {
        code: IpcFailureCode::PeerNotFound,
    }
}

fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Local pipe name shared by the Windows helper and user-session app.
pub const LOCAL_IPC_PIPE: &str = r"\\.\pipe\racc-connect-host";
/// Read/write operation deadline for an individual pipe transfer.
const PIPE_TRANSFER_TIMEOUT: Duration = Duration::from_secs(5);
const PIPE_BUFFER_BYTES: u32 = 4096;
const PIPE_POLL_MS: u32 = 100;
const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)";

/// Maximum number of simultaneous app and pending-subscription pipe clients.
pub const MAX_LOCAL_IPC_CLIENTS: usize = 4;

/// Runs a bounded multi-client named-pipe server until the owner requests shutdown.
///
/// Each accepted client gets a handler backed by shared host state. A pending
/// subscription occupies one of the bounded workers for at most 60 seconds.
pub fn run_local_ipc_server<F, H>(make_handler: F, stopping: Arc<AtomicBool>) -> io::Result<()>
where
    F: Fn() -> H + Send + Sync + 'static,
    H: LocalIpcHandler + Send + 'static,
{
    LocalIpcListener::bind()?.run(make_handler, stopping)
}

/// Reserve the management endpoint before enabling remote hosting. A second
/// console/helper must not silently share another process's named pipe.
pub(crate) struct LocalIpcListener {
    first: OwnedHandle,
    name: String,
}

impl LocalIpcListener {
    pub(crate) fn bind() -> io::Result<Self> {
        Self::bind_named(LOCAL_IPC_PIPE)
    }

    fn bind_named(name: &str) -> io::Result<Self> {
        Ok(Self {
            first: create_server_pipe(name, true)?,
            name: name.to_owned(),
        })
    }

    pub(crate) fn run<F, H>(self, make_handler: F, stopping: Arc<AtomicBool>) -> io::Result<()>
    where
        F: Fn() -> H + Send + Sync + 'static,
        H: LocalIpcHandler + Send + 'static,
    {
        let mut first = Some(self.first);
        let make_handler = Arc::new(make_handler);
        let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();
        let mut server_error = None;

        while !stopping.load(Ordering::Acquire) {
            reap_finished_workers(&mut workers);
            if workers.len() >= MAX_LOCAL_IPC_CLIENTS {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            let pipe = match first
                .take()
                .map_or_else(|| create_server_pipe(&self.name, false), Ok)
            {
                Ok(pipe) => pipe,
                Err(error) => {
                    server_error = Some(error);
                    break;
                }
            };
            match connect_server_pipe(pipe.0, &stopping) {
                Ok(true) => {
                    let worker_stopping = Arc::clone(&stopping);
                    let handler_factory = Arc::clone(&make_handler);
                    match thread::Builder::new()
                        .name("racc-local-ipc-client".to_owned())
                        .spawn(move || {
                            let mut stream = PipeStream::server(pipe, Arc::clone(&worker_stopping));
                            let mut handler = handler_factory();
                            let _ = serve_local_ipc_connection(
                                &mut stream,
                                &mut handler,
                                &worker_stopping,
                            );
                        }) {
                        Ok(worker) => workers.push(worker),
                        Err(error) => {
                            server_error = Some(error);
                            break;
                        }
                    }
                }
                Ok(false) => break,
                Err(error) if stopping.load(Ordering::Acquire) => {
                    let _ = error;
                    break;
                }
                Err(error) => {
                    server_error = Some(error);
                    break;
                }
            }
        }

        // A failed listener must not sit through an entire existing subscription.
        stopping.store(true, Ordering::Release);
        for worker in workers {
            let _ = worker.join();
        }
        if let Some(error) = server_error {
            Err(error)
        } else {
            Ok(())
        }
    }
}

fn reap_finished_workers(workers: &mut Vec<thread::JoinHandle<()>>) {
    let mut index = 0;
    while index < workers.len() {
        if workers[index].is_finished() {
            let worker = workers.swap_remove(index);
            let _ = worker.join();
        } else {
            index += 1;
        }
    }
}

/// Connects the safe core IPC client to this process's host-agent pipe.
pub fn connect_local_ipc_client() -> io::Result<IpcClient<PipeStream>> {
    connect_local_ipc_transport().map(IpcClient::new)
}

/// Connects a raw bounded transport, useful when the caller needs custom protocol flow.
pub fn connect_local_ipc_transport() -> io::Result<PipeStream> {
    connect_transport_named(LOCAL_IPC_PIPE)
}

fn connect_transport_named(pipe_name: &str) -> io::Result<PipeStream> {
    let name = wide_null(pipe_name);
    let deadline = Instant::now() + PIPE_TRANSFER_TIMEOUT;
    loop {
        // SAFETY: The pipe path is a live NUL-terminated UTF-16 name. The handle is
        // immediately wrapped for unique ownership. Overlapped mode is paired with an
        // OVERLAPPED event for every read and write below.
        let opened = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_MODE(0),
                None,
                FILE_CREATION_DISPOSITION(OPEN_EXISTING.0),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_FLAG_OVERLAPPED.0),
                HANDLE::default(),
            )
        };
        match opened {
            Ok(pipe) => return Ok(PipeStream::client(OwnedHandle(pipe))),
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(to_io_error(error));
                }
                // SAFETY: The pipe name is valid and NUL-terminated. This bounded wait
                // is only used to retry while all bounded server instances are busy.
                let _ = unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), PIPE_POLL_MS) };
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Returns the explicit pipe DACL in SDDL form for documentation and tests.
pub fn local_pipe_security_descriptor_sddl() -> &'static str {
    PIPE_SDDL
}

fn create_server_pipe(pipe_name: &str, first: bool) -> io::Result<OwnedHandle> {
    let name = wide_null(pipe_name);
    let sddl = wide_null(PIPE_SDDL);
    let mut descriptor = PSECURITY_DESCRIPTOR(ptr::null_mut());
    // SAFETY: The SDDL string is valid and NUL-terminated; the API writes the
    // allocated descriptor pointer, which is freed by SecurityDescriptor.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            1,
            ptr::addr_of_mut!(descriptor),
            None,
        )
    }
    .map_err(to_io_error)?;
    let descriptor = SecurityDescriptor(descriptor.0);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let mode = NAMED_PIPE_MODE(
        PIPE_TYPE_BYTE.0 | PIPE_READMODE_BYTE.0 | PIPE_WAIT.0 | PIPE_REJECT_REMOTE_CLIENTS.0,
    );
    let mut access = FILE_FLAGS_AND_ATTRIBUTES(PIPE_ACCESS_DUPLEX.0 | FILE_FLAG_OVERLAPPED.0);
    if first {
        access |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: Name and security descriptor live through the call. Each pipe is a
    // byte-stream instance, asynchronous, bounded by protocol framing, and rejects
    // remote clients. The returned handle is immediately owned.
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            access,
            mode,
            MAX_LOCAL_IPC_CLIENTS as u32,
            PIPE_BUFFER_BYTES,
            PIPE_BUFFER_BYTES,
            0,
            Some(&attributes),
        )
    };
    if pipe == INVALID_HANDLE_VALUE || pipe.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Ok(OwnedHandle(pipe))
}

fn connect_server_pipe(pipe: HANDLE, stopping: &AtomicBool) -> io::Result<bool> {
    let event = create_event()?;
    let mut operation = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    // SAFETY: The pipe is owned by the caller. `operation` and its live event stay
    // valid until the pending operation is completed or explicitly canceled/reaped.
    let result = unsafe { ConnectNamedPipe(pipe, Some(&mut operation)) };
    if result.is_ok()
        || result
            .as_ref()
            .is_err_and(|error| win32_code(error) == ERROR_PIPE_CONNECTED.0)
    {
        return Ok(true);
    }
    let error = result
        .err()
        .map(to_io_error)
        .unwrap_or_else(|| io::Error::other("named pipe connection failed"));
    if error.raw_os_error() != Some(ERROR_IO_PENDING.0 as i32) {
        return Err(error);
    }

    loop {
        if stopping.load(Ordering::Acquire) {
            cancel_and_reap(pipe, &operation);
            return Ok(false);
        }
        // SAFETY: `event` is live and owned until after this wait.
        match unsafe { WaitForSingleObject(event.0, PIPE_POLL_MS) } {
            WAIT_OBJECT_0 => {
                let mut transferred = 0;
                // SAFETY: The overlapped connect has signaled; its storage remains live.
                unsafe { GetOverlappedResult(pipe, &operation, &mut transferred, false) }
                    .map_err(to_io_error)?;
                return Ok(true);
            }
            WAIT_TIMEOUT => {}
            _ => return Err(io::Error::last_os_error()),
        }
    }
}

pub struct PipeStream {
    // Each connection owns a fresh instance. CloseHandle preserves buffered
    // replies for the client; DisconnectNamedPipe would discard unread bytes.
    pipe: OwnedHandle,
    stopping: Option<Arc<AtomicBool>>,
}

impl PipeStream {
    fn server(pipe: OwnedHandle, stopping: Arc<AtomicBool>) -> Self {
        Self {
            pipe,
            stopping: Some(stopping),
        }
    }

    fn client(pipe: OwnedHandle) -> Self {
        Self {
            pipe,
            stopping: None,
        }
    }

    fn transfer(&mut self, buffer: &mut [u8], writing: bool) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let event = create_event()?;
        let mut operation = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        let mut transferred = 0_u32;
        let result = if writing {
            // SAFETY: The pipe and event are valid; `buffer` remains borrowed and
            // stable until overlapped completion is reaped below.
            unsafe {
                WriteFile(
                    self.pipe.0,
                    Some(buffer),
                    Some(&mut transferred),
                    Some(&mut operation),
                )
            }
        } else {
            // SAFETY: The pipe and event are valid; the writable buffer remains
            // borrowed and stable until overlapped completion is reaped below.
            unsafe {
                ReadFile(
                    self.pipe.0,
                    Some(buffer),
                    Some(&mut transferred),
                    Some(&mut operation),
                )
            }
        };
        if let Err(error) = result {
            if win32_code(&error) != ERROR_IO_PENDING.0 {
                return Err(to_io_error(error));
            }
            let deadline = Instant::now() + PIPE_TRANSFER_TIMEOUT;
            loop {
                if self
                    .stopping
                    .as_ref()
                    .is_some_and(|stop| stop.load(Ordering::Acquire))
                    || Instant::now() >= deadline
                {
                    cancel_and_reap(self.pipe.0, &operation);
                    return Err(io::Error::new(
                        if self
                            .stopping
                            .as_ref()
                            .is_some_and(|stop| stop.load(Ordering::Acquire))
                        {
                            // read_exact retries Interrupted and would loop during shutdown.
                            io::ErrorKind::BrokenPipe
                        } else {
                            io::ErrorKind::TimedOut
                        },
                        "named pipe transfer canceled or timed out",
                    ));
                }
                // SAFETY: Event is valid for this pending operation and remains live.
                match unsafe { WaitForSingleObject(event.0, PIPE_POLL_MS) } {
                    WAIT_OBJECT_0 => {
                        // SAFETY: The operation signaled and its storage remains live.
                        unsafe {
                            GetOverlappedResult(self.pipe.0, &operation, &mut transferred, false)
                        }
                        .map_err(to_io_error)?;
                        break;
                    }
                    WAIT_TIMEOUT => {}
                    _ => return Err(io::Error::last_os_error()),
                }
            }
        }
        usize::try_from(transferred).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "named pipe transfer size overflow",
            )
        })
    }
}

impl Read for PipeStream {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.transfer(output, false)
    }
}

impl Write for PipeStream {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        self.transfer(&mut input.to_vec(), true)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// Every exchange uses its own instance. Closing the handle allows the client
// to drain a buffered reply. DisconnectNamedPipe would discard unread bytes.
struct OwnedHandle(HANDLE);

// SAFETY: Windows kernel handles can be used from another thread. This wrapper
// transfers unique ownership when moved; it is not Sync, and only its owner may
// issue operations or close the handle.
unsafe impl Send for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: This wrapper uniquely owns the valid handle and closes it once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct SecurityDescriptor(*mut std::ffi::c_void);

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: This pointer came from ConvertStringSecurityDescriptor... and
            // uses the LocalFree allocator; it is released exactly once.
            let _ = unsafe { windows::Win32::Foundation::LocalFree(HLOCAL(self.0)) };
        }
    }
}

fn create_event() -> io::Result<OwnedHandle> {
    // SAFETY: No name or custom security attributes are needed. The event handle
    // is immediately wrapped and closed after the associated operation completes.
    unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
        .map(OwnedHandle)
        .map_err(to_io_error)
}

fn cancel_and_reap(pipe: HANDLE, operation: &OVERLAPPED) {
    // SAFETY: `operation` belongs to this handle and remains valid until the
    // cancellation is reaped. ERROR_NOT_FOUND means the operation already ended.
    let _ = unsafe { CancelIoEx(pipe, Some(operation)) };
    let mut transferred = 0;
    // SAFETY: The operation storage is live and cancellation has been requested.
    let _ = unsafe { GetOverlappedResult(pipe, operation, &mut transferred, true) };
}

fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win32_code(error: &windows::core::Error) -> u32 {
    error.code().0 as u32 & 0xffff
}

fn to_io_error(error: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(win32_code(&error) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use racc_core::ipc::IpcRequest;
    use racc_identity::{Allowlist, PeerIdentity};
    use racc_proto::{HelloAck, HelloStatus, OsType, PROTOCOL_VERSION};
    use racc_session::HostConfig;
    use racc_topology::Topology;
    use std::net::IpAddr;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEST_ROOT: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn native_reply_remains_readable_after_server_handler_returns() {
        let name = format!(
            r"\\.\pipe\racc-ipc-test-{}-{}",
            std::process::id(),
            NEXT_TEST_ROOT.fetch_add(1, Ordering::Relaxed)
        );
        let pipe = create_server_pipe(&name, true).expect("create isolated native pipe");
        let (finished_tx, finished_rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let stopping = Arc::new(AtomicBool::new(false));
            assert!(connect_server_pipe(pipe.0, &stopping).expect("accept native client"));
            let mut stream = PipeStream::server(pipe, stopping);
            assert_eq!(
                racc_core::ipc::read_request(&mut stream).expect("read status request"),
                IpcRequest::GetStatus
            );
            write_server_message(
                &mut stream,
                &IpcServerMessage::Response(IpcResponse::Status {
                    status: HostStatus {
                        hosting_enabled: true,
                        helper_state: HelperState::Running,
                        connected_viewers: 0,
                        pending_approvals: 0,
                        screen_recording_granted: None,
                        accessibility_granted: None,
                    },
                }),
            )
            .expect("write bounded status response");
            drop(stream);
            finished_tx.send(()).expect("signal handler completion");
        });
        let mut client = connect_transport_named(&name).expect("connect native client");
        racc_core::ipc::write_request(&mut client, &IpcRequest::GetStatus)
            .expect("send status request");
        // Force the reader to arrive after server teardown, without a timing race.
        finished_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("server handler completes before the client reads");
        server.join().expect("server thread completes");
        assert!(matches!(
            racc_core::ipc::read_server_message(&mut client),
            Ok(IpcServerMessage::Response(IpcResponse::Status {
                status: HostStatus {
                    hosting_enabled: true,
                    helper_state: HelperState::Running,
                    ..
                }
            }))
        ));
    }

    fn test_runtime() -> Arc<Mutex<HostRuntime>> {
        let runtime = HostRuntime::new(
            HelloAck {
                protocol_version: PROTOCOL_VERSION,
                status: HelloStatus::Ok,
                device_name: "Test host".to_owned(),
                os: OsType::Windows,
                app_version: "test".to_owned(),
                codecs: 1,
                max_height: 1080,
                features: 1,
                host_cpu_cores: 4,
            },
            Topology::new(1, Vec::new(), None)
                .unwrap_or_else(|error| panic!("create test topology: {error}")),
            racc_identity::DEFAULT_CONTROL_PORT,
            HostConfig::default(),
        )
        .unwrap_or_else(|error| panic!("create host runtime: {error}"));
        Arc::new(Mutex::new(runtime))
    }

    fn make_handler() -> (WindowsHostIpcHandler, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "racc-host-ipc-handler-{}-{}",
            std::process::id(),
            NEXT_TEST_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        let allowlist = Allowlist::open_in_config_root(&root)
            .unwrap_or_else(|error| panic!("open temporary allowlist: {error}"));
        let authorizer =
            TailscaleAllowlistAuthorizer::<SystemProcessRunner>::from_allowlist_for_test(allowlist);
        let runtime = test_runtime();
        lock(&runtime)
            .update_tailscale_address(Some(IpAddr::from([100, 64, 0, 1])))
            .unwrap_or_else(|error| panic!("set test bind address: {error}"));
        let authorizer = Arc::new(Mutex::new(authorizer));
        let (control, _requests) = HostingControl::channel();
        control.publish(HostingState::Running(runtime));
        let handler = WindowsHostIpcHandler::new(control, authorizer);
        (handler, root)
    }

    #[test]
    fn real_handler_rejects_toggle_if_owner_is_gone() {
        let (mut handler, root) = make_handler();
        assert!(matches!(
            handler.handle(IpcRequest::GetStatus),
            IpcResponse::Status {
                status: HostStatus {
                    hosting_enabled: true,
                    helper_state: HelperState::Running,
                    connected_viewers: 0,
                    pending_approvals: 0,
                    screen_recording_granted: None,
                    accessibility_granted: None,
                }
            }
        ));
        assert_eq!(
            handler.handle(IpcRequest::SetHostingEnabled { enabled: false }),
            unavailable()
        );
        assert!(matches!(
            handler.handle(IpcRequest::GetStatus),
            IpcResponse::Status {
                status: HostStatus {
                    hosting_enabled: true,
                    ..
                }
            }
        ));
        drop(handler);
        let _ = std::fs::remove_dir_all(root);
    }

    struct TestGeneration {
        server: crate::control_server::HostControlServer<HostRuntime, TailscaleAllowlistAuthorizer>,
        runtime: Arc<Mutex<HostRuntime>>,
    }

    impl crate::windows::hosting::Generation for TestGeneration {
        fn activate(&mut self) -> Result<Arc<Mutex<HostRuntime>>, Box<dyn std::error::Error>> {
            lock(&self.runtime).update_tailscale_address(Some(IpAddr::from([100, 64, 0, 1])))?;
            Ok(Arc::clone(&self.runtime))
        }
        fn stop(mut self) -> Result<(), Box<dyn std::error::Error>> {
            let _ = lock(&self.runtime).stop();
            self.server.stop()?;
            Ok(())
        }
    }

    #[test]
    fn named_pipe_owner_rebinds_loopback_and_rejects_a_busy_port(
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::windows::hosting::{HostingOwner, HostingPreference};
        use std::net::{TcpListener, TcpStream};
        let (handler, root) = make_handler();
        struct StopOnExit(Arc<AtomicBool>);
        impl Drop for StopOnExit {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let name = format!(r"\\.\pipe\racc-test-host-{}", std::process::id());
        let listener = LocalIpcListener::bind_named(&name)?;
        assert!(LocalIpcListener::bind_named(&name).is_err());
        let (control, requests) = HostingControl::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let _guard = StopOnExit(Arc::clone(&stopping));
        let worker_stop = Arc::clone(&stopping);
        let worker_control = control.clone();
        let authorizer = Arc::clone(&handler.authorizer);
        let worker = thread::spawn(move || {
            listener.run(
                move || WindowsHostIpcHandler::new(worker_control.clone(), Arc::clone(&authorizer)),
                worker_stop,
            )
        });
        let blocker = TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))?;
        let addr = blocker.local_addr()?;
        let pref = HostingPreference::new(&root);
        pref.set(false)?;
        let mut owner = HostingOwner {
            control,
            preference: HostingPreference::new(&root),
            active: None,
        };
        // This fixture never supplies Hello or starts identity, input or capture.
        let authorizer = handler.authorizer;
        let worker_done = Arc::clone(&stopping);
        let owner_thread = thread::spawn(move || {
            while !worker_done.load(Ordering::Acquire) {
                let Ok(request) = requests.recv_timeout(Duration::from_millis(50)) else {
                    continue;
                };
                let result = owner.set(request.enabled, Some(request.deadline), || {
                    let runtime = test_runtime();
                    let server = crate::control_server::HostControlServer::bind_loopback_for_test(
                        addr,
                        racc_net::ControlSettings::default(),
                        Arc::clone(&runtime),
                        Arc::clone(&authorizer),
                        |_| {},
                    )?;
                    Ok(TestGeneration { server, runtime })
                });
                let _ = request.reply.send(result.is_ok());
            }
            owner.shutdown().is_ok()
        });
        let call = |request| -> Result<IpcResponse, Box<dyn std::error::Error>> {
            // Use the same non-overlapped File transport as the desktop app.
            let transport = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&name)?;
            let mut client = IpcClient::new(transport);
            Ok(client.request(request)?)
        };
        let toggle = |enabled| call(IpcRequest::SetHostingEnabled { enabled });
        assert_eq!(toggle(true)?, unavailable());
        assert!(!pref.enabled()?);
        assert!(
            matches!(call(IpcRequest::GetStatus)?,IpcResponse::Status{status} if !status.hosting_enabled && status.helper_state==HelperState::NeedsAttention)
        );
        drop(blocker);
        for _ in 0..2 {
            assert_eq!(toggle(true)?, IpcResponse::HostingEnabled { enabled: true });
            assert_eq!(toggle(true)?, IpcResponse::HostingEnabled { enabled: true });
            assert!(pref.enabled()?);
            assert!(
                matches!(call(IpcRequest::GetStatus)?,IpcResponse::Status{status} if status.hosting_enabled)
            );
            // A connected socket stalled before Hello must not prevent shutdown.
            let mut pending = TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
            pending.set_read_timeout(Some(Duration::from_secs(1)))?;
            assert_eq!(
                toggle(false)?,
                IpcResponse::HostingEnabled { enabled: false }
            );
            assert!(!pref.enabled()?);
            let read = pending.read(&mut [0; 1]);
            assert!(
                matches!(read, Ok(0))
                    || read.is_err_and(|e| matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted
                    ))
            );
            assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
            assert!(
                matches!(call(IpcRequest::GetStatus)?,IpcResponse::Status{status} if !status.hosting_enabled && status.helper_state==HelperState::Stopped)
            );
            assert!(matches!(
                call(IpcRequest::ListAllowlist)?,
                IpcResponse::Allowlist { .. }
            ));
        }
        stopping.store(true, Ordering::Release);
        assert!(matches!(worker.join(), Ok(Ok(()))));
        assert!(matches!(owner_thread.join(), Ok(true)));
        let _ = std::fs::remove_dir_all(root);
        Ok(())
    }

    #[test]
    fn real_handler_snapshots_and_mutates_persistent_peer_states() {
        let (mut handler, root) = make_handler();
        let pending_identity = PeerIdentity {
            node_id: "pending-node".to_owned(),
            owner_login: Some("owner@example.test".to_owned()),
            tags: Vec::new(),
            node_name: Some("Pending PC".to_owned()),
            addresses: Vec::new(),
        };
        let approved_identity = PeerIdentity {
            node_id: "approved-node".to_owned(),
            owner_login: Some("owner@example.test".to_owned()),
            tags: Vec::new(),
            node_name: Some("Approved PC".to_owned()),
            addresses: Vec::new(),
        };
        {
            let mut authorizer = lock(&handler.authorizer);
            assert!(authorizer
                .seed_peer_for_test(&pending_identity, false, 10)
                .is_ok());
            assert!(authorizer
                .seed_peer_for_test(&approved_identity, true, 11)
                .is_ok());
        }
        assert!(matches!(
            handler.handle(IpcRequest::ListAllowlist),
            IpcResponse::Allowlist { peers } if peers.len() == 1 && peers[0].node_id == "approved-node"
        ));
        assert!(matches!(
            handler.handle(IpcRequest::SubscribePending),
            IpcResponse::PendingSnapshot { peers } if peers.len() == 1 && peers[0].node_id == "pending-node"
        ));
        assert_eq!(
            handler.handle(IpcRequest::Approve {
                node_id: "pending-node".to_owned()
            }),
            IpcResponse::ActionApplied {
                action: PeerAction::Approve,
                node_id: "pending-node".to_owned()
            }
        );
        assert!(matches!(
            handler.next_pending_event(Duration::ZERO),
            Some(IpcEvent::PendingRemoved { node_id }) if node_id == "pending-node"
        ));
        assert_eq!(
            handler.handle(IpcRequest::Remove {
                node_id: "approved-node".to_owned()
            }),
            IpcResponse::ActionApplied {
                action: PeerAction::Remove,
                node_id: "approved-node".to_owned()
            }
        );
        assert_eq!(
            handler.handle(IpcRequest::Reject {
                node_id: "missing-node".to_owned()
            }),
            peer_not_found()
        );
        drop(handler);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn pipe_acl_and_modes_are_local_and_restrictive() {
        assert_eq!(
            local_pipe_security_descriptor_sddl(),
            "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)"
        );
        assert!(!local_pipe_security_descriptor_sddl().contains(";;;IU)"));
        let mode =
            PIPE_TYPE_BYTE.0 | PIPE_READMODE_BYTE.0 | PIPE_WAIT.0 | PIPE_REJECT_REMOTE_CLIENTS.0;
        assert_ne!(mode & PIPE_REJECT_REMOTE_CLIENTS.0, 0);
        assert!(LOCAL_IPC_PIPE.starts_with(r"\\.\pipe\"));
    }
}
