//! Local owner mailbox and persistent host opt-out. Only the foreground thread
//! owns a listener generation. Pipe workers never create or tear down capture.
use racc_core::ipc::HelperState;
use racc_core::HostRuntime;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);

type Runtime = Arc<Mutex<HostRuntime>>;

/// Published snapshot used by the local status and approval handlers.
#[derive(Clone)]
pub(crate) enum HostingState {
    Idle(HelperState),
    Running(Runtime),
}

/// A request is acknowledged only after the owner commits a transition.
pub(crate) struct HostingRequest {
    pub(crate) enabled: bool,
    pub(crate) deadline: Instant,
    pub(crate) reply: SyncSender<bool>,
}

/// Management endpoint retained across all listener generations.
#[derive(Clone)]
pub(crate) struct HostingControl {
    requests: SyncSender<HostingRequest>,
    state: Arc<Mutex<HostingState>>,
}

impl HostingControl {
    pub(crate) fn channel() -> (Self, Receiver<HostingRequest>) {
        let (requests, receiver) = mpsc::sync_channel(1);
        (
            Self {
                requests,
                state: Arc::new(Mutex::new(HostingState::Idle(HelperState::Starting))),
            },
            receiver,
        )
    }

    fn lock(&self) -> MutexGuard<'_, HostingState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn snapshot(&self) -> HostingState {
        self.lock().clone()
    }

    pub(crate) fn publish(&self, state: HostingState) {
        *self.lock() = state;
    }

    pub(crate) fn request(&self, enabled: bool) -> bool {
        let (reply, result) = mpsc::sync_channel(1);
        let request = HostingRequest {
            enabled,
            deadline: Instant::now() + REQUEST_TIMEOUT,
            reply,
        };
        self.requests.try_send(request).is_ok()
            && matches!(result.recv_timeout(REQUEST_TIMEOUT), Ok(true))
    }
}

/// A zero-length marker is the entire opt-out. Its creation is atomic, so
/// even an interrupted write leaves a disabled profile. Existing profiles
/// without a marker retain the console/service's explicit startup behavior.
pub(crate) struct HostingPreference(PathBuf);

impl HostingPreference {
    pub(crate) fn new(config_root: &Path) -> Self {
        Self(racc_identity::allowlist_path(config_root).with_file_name("hosting.disabled"))
    }

    pub(crate) fn enabled(&self) -> io::Result<bool> {
        match fs::symlink_metadata(&self.0) {
            Ok(metadata) if metadata.is_file() => Ok(false),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid hosting marker",
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn set(&self, enabled: bool) -> io::Result<()> {
        if self.enabled()? == enabled {
            return Ok(());
        }
        if enabled {
            fs::remove_file(&self.0)
        } else {
            let parent = self
                .0
                .parent()
                .ok_or_else(|| io::Error::other("no hosting preference directory"))?;
            fs::create_dir_all(parent)?;
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.0)?
                .sync_all()
        }
    }
}

/// A freshly bound generation must reject sessions until activated.
pub(crate) trait Generation {
    fn activate(&mut self) -> Result<Runtime, Box<dyn Error>>;
    fn stop(self) -> Result<(), Box<dyn Error>>;
}

/// Sole owner of the active listener. Startup and IPC both use this path.
pub(crate) struct HostingOwner<T> {
    pub(crate) control: HostingControl,
    pub(crate) preference: HostingPreference,
    pub(crate) active: Option<T>,
}

impl<T: Generation> HostingOwner<T> {
    pub(crate) fn set(
        &mut self,
        enabled: bool,
        deadline: Option<Instant>,
        prepare: impl FnOnce() -> Result<T, Box<dyn Error>>,
    ) -> Result<(), Box<dyn Error>> {
        let expired = || deadline.is_some_and(|until| Instant::now() >= until);
        if expired() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "expired hosting command").into());
        }
        if !enabled {
            // If disk access fails, still release this generation. Report the
            // failure to persist so the caller knows to check before restart.
            let persisted = self.preference.set(false);
            let stopped = self.shutdown();
            if persisted.is_err() || stopped.is_err() {
                self.control
                    .publish(HostingState::Idle(HelperState::NeedsAttention));
                persisted?;
                stopped?;
            }
            return Ok(());
        }
        if self.active.is_some() {
            self.preference.set(true)?;
            return Ok(());
        }
        self.control
            .publish(HostingState::Idle(HelperState::Starting));
        let result = (|| {
            let mut generation = prepare()?;
            // A timed-out request cannot make a late, slow bind live.
            if expired() {
                generation.stop()?;
                return Err(
                    io::Error::new(io::ErrorKind::TimedOut, "hosting startup timed out").into(),
                );
            }
            if let Err(error) = self.preference.set(true) {
                generation.stop()?;
                return Err(error.into());
            }
            let runtime = match generation.activate() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let persisted = self.preference.set(false);
                    generation.stop()?;
                    persisted?;
                    return Err(error);
                }
            };
            self.active = Some(generation);
            self.control.publish(HostingState::Running(runtime));
            Ok(())
        })();
        if result.is_err() {
            self.control
                .publish(HostingState::Idle(HelperState::NeedsAttention));
        }
        result
    }

    pub(crate) fn shutdown(&mut self) -> Result<(), Box<dyn Error>> {
        if let Some(generation) = self.active.take() {
            generation.stop()?;
        }
        self.control
            .publish(HostingState::Idle(HelperState::Stopped));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_marker_survives_restarts_and_invalid_state_fails_closed() {
        let root = std::env::temp_dir().join(format!(
            "racc-preference-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let pref = HostingPreference::new(&root);
        assert!(matches!(pref.enabled(), Ok(true)));
        assert!(pref.set(false).is_ok());
        assert!(pref.set(false).is_ok());
        let reboot = HostingPreference::new(&root);
        assert!(matches!(reboot.enabled(), Ok(false)));
        assert!(reboot.set(true).is_ok());
        assert!(matches!(pref.enabled(), Ok(true)));
        assert!(fs::create_dir(&pref.0).is_ok());
        assert!(pref.enabled().is_err());
        assert!(pref.set(true).is_err());
        assert!(fs::remove_dir_all(root).is_ok());
    }

    struct FailingHost<'a>(&'a std::sync::atomic::AtomicBool);

    impl Generation for FailingHost<'_> {
        fn activate(&mut self) -> Result<Runtime, Box<dyn Error>> {
            Err(io::Error::other("simulated activation failure").into())
        }
        fn stop(self) -> Result<(), Box<dyn Error>> {
            self.0.store(true, std::sync::atomic::Ordering::Release);
            Ok(())
        }
    }

    #[test]
    fn failed_activation_rolls_back_and_failed_persistence_still_tears_down() -> io::Result<()> {
        use std::sync::atomic::{AtomicBool, Ordering};
        let root = std::env::temp_dir().join(format!(
            "racc-host-rollback-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let preference = HostingPreference::new(&root);
        preference.set(false)?;
        let stopped = AtomicBool::new(false);
        let (control, _requests) = HostingControl::channel();
        let mut owner = HostingOwner {
            control,
            preference,
            active: None,
        };
        assert!(owner
            .set(true, Some(Instant::now()), || panic!(
                "expired command must not bind"
            ))
            .is_err());
        assert!(owner.set(true, None, || Ok(FailingHost(&stopped))).is_err());
        assert!(stopped.load(Ordering::Acquire));
        assert!(!owner.preference.enabled()?);
        assert!(owner.active.is_none());
        assert!(matches!(
            owner.control.snapshot(),
            HostingState::Idle(HelperState::NeedsAttention)
        ));
        owner.preference.set(true)?;
        fs::create_dir(&owner.preference.0)?;
        stopped.store(false, Ordering::Release);
        owner.active = Some(FailingHost(&stopped));
        assert!(owner
            .set(false, None, || panic!("disable must not bind"))
            .is_err());
        assert!(stopped.load(Ordering::Acquire));
        assert!(owner.active.is_none());
        assert!(matches!(
            owner.control.snapshot(),
            HostingState::Idle(HelperState::NeedsAttention)
        ));
        fs::remove_dir_all(root)
    }

    #[test]
    fn busy_or_closed_mailbox_cannot_acknowledge_a_toggle() {
        let (control, requests) = HostingControl::channel();
        let (reply, _rx) = mpsc::sync_channel(1);
        assert!(control
            .requests
            .try_send(HostingRequest {
                enabled: false,
                deadline: Instant::now(),
                reply
            })
            .is_ok());
        assert!(!control.request(true));
        drop(requests);
        assert!(!control.request(true));
    }
}
