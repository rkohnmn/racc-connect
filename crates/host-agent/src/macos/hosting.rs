//! Owner-thread lifecycle for the Mac listener. The IPC socket never belongs to a generation.
use std::error::Error;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// A generation must release input and media even if joining the listener fails.
pub(crate) trait Generation {
    fn stop(&mut self) -> Result<()>;
}

/// The management worker submits a bounded request. Only the owner can acknowledge it.
pub(crate) struct Toggle {
    pub(crate) enabled: bool,
    expires: Instant,
    reply: SyncSender<bool>,
}

impl Toggle {
    pub(crate) fn request(tx: &SyncSender<Self>, enabled: bool) -> bool {
        let (reply, response) = mpsc::sync_channel(1);
        let request = Self {
            enabled,
            expires: Instant::now() + Duration::from_secs(5),
            reply,
        };
        tx.try_send(request).is_ok() && response.recv_timeout(Duration::from_secs(15)) == Ok(true)
    }

    pub(crate) fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }

    pub(crate) fn finish(self, applied: bool) {
        let _ = self.reply.try_send(applied);
    }
}

/// An explicitly launched agent historically starts enabled. A private, empty file
/// disables startup. Creating it is atomic and even an interrupted write fails closed.
pub(crate) struct Owner<G: Generation> {
    marker: PathBuf,
    active: Option<G>,
    retiring: Option<G>,
}

impl<G: Generation> Owner<G> {
    pub(crate) fn new(directory: PathBuf) -> Self {
        Self {
            marker: directory.join("hosting.disabled"),
            active: None,
            retiring: None,
        }
    }

    pub(crate) fn active(&mut self) -> Option<&mut G> {
        self.active.as_mut()
    }

    pub(crate) fn startup_enabled(&self) -> io::Result<bool> {
        match fs::symlink_metadata(&self.marker) {
            Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() && meta.len() == 0 => {
                Ok(false)
            }
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid hosting preference",
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(e),
        }
    }

    fn persist(&self, enabled: bool) -> io::Result<()> {
        if self.startup_enabled()? != enabled {
            if enabled {
                fs::remove_file(&self.marker)?;
            } else {
                let mut options = fs::OpenOptions::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                options
                    .write(true)
                    .create_new(true)
                    .open(&self.marker)?
                    .sync_all()?;
            }
            #[cfg(unix)]
            if let Some(parent) = self.marker.parent() {
                fs::File::open(parent)?.sync_all()?;
            }
        }
        Ok(())
    }

    /// Close the old generation completely before allowing a new bind.
    pub(crate) fn stop(&mut self) -> Result<()> {
        if let Some(active) = self.active.take() {
            self.retiring = Some(active);
        }
        if let Some(old) = self.retiring.as_mut() {
            old.stop()?;
            self.retiring = None;
        }
        Ok(())
    }

    pub(crate) fn set(&mut self, enabled: bool, start: impl FnOnce() -> Result<G>) -> Result<()> {
        if !enabled {
            // Fail closed even when the user's volume is full or read-only.
            let saved = self.persist(false);
            self.stop()?;
            saved?;
            return Ok(());
        }
        if self.active.is_none() {
            self.stop()?;
            // Malformed state must not open even a transient listener.
            self.startup_enabled()?;
            self.active = Some(start()?);
        }
        if let Err(error) = self.persist(true) {
            // Don't service any queued viewer events if the preference failed.
            let _ = self.persist(false);
            self.stop()?;
            return Err(error.into());
        }
        Ok(())
    }
}

impl<G: Generation> Drop for Owner<G> {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fake {
        stop_fails: bool,
    }
    impl Generation for Fake {
        fn stop(&mut self) -> Result<()> {
            if std::mem::take(&mut self.stop_fails) {
                return Err(io::Error::other("stop failed").into());
            }
            Ok(())
        }
    }
    fn start() -> Result<Fake> {
        Ok(Fake { stop_fails: false })
    }
    fn fixture() -> (PathBuf, Owner<Fake>) {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "racc-macos-owner-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("fixture");
        (dir.clone(), Owner::new(dir))
    }

    #[test]
    fn disable_survives_restart_and_failed_rebind() {
        let (dir, mut owner) = fixture();
        assert!(owner.startup_enabled().expect("load"));
        owner.set(true, start).expect("bind");
        owner
            .set(true, || panic!("duplicate bind"))
            .expect("already active");
        owner.set(false, start).expect("stop");
        assert!(owner.active().is_none());
        drop(owner);
        let mut owner = Owner::new(dir.clone());
        assert!(!owner.startup_enabled().expect("disabled"));
        assert!(owner
            .set(true, || Err(io::Error::other("bind").into()))
            .is_err());
        assert!(!owner.startup_enabled().expect("still disabled"));
        owner.set(true, start).expect("rebind");
        assert!(owner.startup_enabled().expect("enabled"));
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn failed_stop_requires_retirement_before_rebind() {
        let (dir, mut owner) = fixture();
        owner
            .set(true, || Ok(Fake { stop_fails: true }))
            .expect("bound");
        assert!(owner.set(false, start).is_err());
        assert!(owner.active().is_none());
        assert!(owner.retiring.is_some());
        owner.set(true, start).expect("retry");
        assert!(owner.retiring.is_none());
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn malformed_preference_stops_listener_and_blocks_reenable() {
        let (dir, mut owner) = fixture();
        owner.set(true, start).expect("bound");
        fs::write(&owner.marker, b"invalid").expect("bad marker");
        assert!(owner.set(false, start).is_err());
        assert!(owner.active().is_none());
        assert!(owner.startup_enabled().is_err());
        assert!(owner.set(true, || panic!("must not bind")).is_err());
        assert!(owner.active().is_none());
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn disabling_drops_the_peer_and_allows_the_same_port_to_rebind() {
        use std::io::Read;
        use std::net::{Ipv4Addr, TcpListener, TcpStream};
        struct Loopback {
            listener: TcpListener,
            client: Option<TcpStream>,
        }
        impl Generation for Loopback {
            fn stop(&mut self) -> Result<()> {
                self.client = None;
                Ok(())
            }
        }
        let (dir, _fixture) = fixture();
        let mut owner = Owner::new(dir.clone());
        let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("test-only listener");
        let addr = first.local_addr().expect("local addr");
        let mut remote = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).expect("client");
        remote
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("deadline");
        let (peer, _) = first.accept().expect("accepted");
        owner
            .set(true, || {
                Ok(Loopback {
                    listener: first,
                    client: Some(peer),
                })
            })
            .expect("start");
        owner
            .set(false, || panic!("unexpected start"))
            .expect("disable");
        assert_eq!(remote.read(&mut [0]).expect("EOF"), 0);
        drop(remote);
        owner
            .set(true, || {
                Ok(Loopback {
                    listener: TcpListener::bind(addr)?,
                    client: None,
                })
            })
            .expect("re-enable");
        assert_eq!(
            owner
                .active()
                .expect("new owner")
                .listener
                .local_addr()
                .expect("bound"),
            addr
        );
        fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn management_waits_for_owner_reply_and_rejects_closed_queue() {
        let (tx, rx) = mpsc::sync_channel::<Toggle>(1);
        let owner = std::thread::spawn(move || {
            for ok in [false, true] {
                let request = rx.recv().expect("request");
                assert!(request.enabled && !request.expired());
                request.finish(ok);
            }
        });
        assert!(!Toggle::request(&tx, true));
        assert!(Toggle::request(&tx, true));
        owner.join().expect("owner");
        assert!(!Toggle::request(&tx, false));
    }
}
