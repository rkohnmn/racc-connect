//! App-side Windows client for the host-agent's local named pipe.
//!
//! Keep the pipe name aligned with the listener in
//! crates/host-agent/src/windows/local_ipc.rs.

use racc_core::ipc::IpcClient;
use std::fs::{File, OpenOptions};
use std::io;

/// Local helper pipe shared with the Windows host-agent.
pub const LOCAL_IPC_PIPE: &str = r"\\.\pipe\racc-connect-host";

/// Opens the local pipe from the UI process; callers must do this off the UI thread.
pub fn connect_local_host_agent() -> io::Result<IpcClient<File>> {
    // Error 231 (ERROR_PIPE_BUSY) is transient while the listener is
    // replacing its accepted instance. Retry only before writing a request.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
    loop {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .open(LOCAL_IPC_PIPE)
        {
            Err(error)
                if error.raw_os_error() == Some(231) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            result => return result.map(IpcClient::new),
        }
    }
}
