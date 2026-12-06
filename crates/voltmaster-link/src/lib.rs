//! Shared control and host integration for the software routing bench.
mod calibrator;
mod editor;
mod ipc;
pub mod location;
mod measurement;
pub mod musical;
mod summary;
mod views;
use clack_plugin::prelude::*;
pub use editor::{BenchMain, Model};
use location::Position;
use std::{
    io,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{
            AtomicBool, AtomicU8, AtomicU32, AtomicU64,
            Ordering::{AcqRel, Acquire, Relaxed, Release},
        },
    },
    thread::JoinHandle,
};
pub use voltmaster_clap_ui::return_peak;
pub use voltmaster_core::capture::CHUNK;
use voltmaster_core::capture::CaptureQueue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Main,
    Listener,
}
impl Role {
    pub fn name(self) -> &'static str {
        if self == Self::Main {
            "main"
        } else {
            "listener"
        }
    }
}
#[derive(Clone, Debug)]
pub struct ListenerCandidate {
    pub id: String,
    pub version: u64,
    pub code: u32,
    pub location: String,
}
#[derive(Clone, Default)]
pub struct View {
    pub peer: Option<String>,
    pub manual: bool,
    pub received_hz: Option<f64>,
    pub(crate) target_revision: u64,
    pub peak: f32,
    pub local_hz: Option<f64>,
    pub location: String,
    pub code: u32,
    pub senders: Vec<u32>,
    pub listeners: Vec<ListenerCandidate>,
}
#[derive(Clone, Default)]
struct Place {
    version: u64,
    code: u32,
    position: Position,
    description: String,
    manual: String,
}
struct Confirmation {
    code: u32,
    local_version: u64,
    selected: Option<(String, u64)>,
}
struct Data {
    id: String,
    role: Role,
    location: Mutex<Place>,
    view: Mutex<View>,
    confirm: Mutex<Option<Confirmation>>,
    mode: AtomicU8,
    quit: AtomicBool,
    queues: Vec<CaptureQueue>,
    notes: AtomicU64,
    tunings: AtomicU64,
    sent: AtomicU64,
    frames: AtomicU64,
    epoch: AtomicU64,
    channels: AtomicU32,
    peak: AtomicU32,
    pub(crate) music: musical::Musician,
    host: Mutex<Option<HostSharedHandle<'static>>>,
    dirty: AtomicBool,
}
impl Data {
    fn notify_state(&self) {
        self.dirty.store(true, Release);
        if let Some(host) = self.host.lock().unwrap().as_ref() {
            host.request_callback();
        }
    }
}
pub struct Endpoint {
    data: Arc<Data>,
    directory: PathBuf,
    worker: Option<JoinHandle<()>>,
}
pub struct Shared {
    pub endpoint: Arc<Endpoint>,
}
impl PluginShared<'_> for Shared {}
impl Shared {
    pub fn for_host(role: Role, host: HostSharedHandle<'_>) -> io::Result<Self> {
        let endpoint = Arc::new(Endpoint::new(role)?);
        // Shared::drop revokes this handle under the same mutex before the host may disappear.
        *endpoint.data.host.lock().unwrap() = Some(unsafe { host.with_arbitrary_lifetime() });
        endpoint.set_mode(3);
        Ok(Self { endpoint })
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        *self.endpoint.data.host.lock().unwrap() = None;
    }
}
impl Endpoint {
    pub fn new(role: Role) -> io::Result<Self> {
        Self::in_directory(role, ipc::directory())
    }
    pub fn in_directory(role: Role, directory: PathBuf) -> io::Result<Self> {
        let id = ipc::random_id()?;
        let code = u32::from_str_radix(&id[..8], 16).unwrap() % 1_000_000;
        ipc::prepare(&directory)?;
        let socket = UnixDatagram::bind(directory.join(format!("{id}.sock")))?;
        socket.set_nonblocking(true)?;
        let data = Arc::new(Data {
            id,
            role,
            location: Mutex::new(Place {
                code,
                ..Place::default()
            }),
            view: Mutex::default(),
            confirm: Mutex::default(),
            mode: 0.into(),
            quit: false.into(),
            notes: 0.into(),
            tunings: 0.into(),
            sent: 0.into(),
            frames: 0.into(),
            channels: 2.into(),
            peak: 0.into(),
            music: musical::Musician::default(),
            host: Mutex::default(),
            dirty: false.into(),
            epoch: 1.into(),
            queues: if role == Role::Listener {
                vec![CaptureQueue::new(), CaptureQueue::new()]
            } else {
                Vec::new()
            },
        });
        let worker = std::thread::Builder::new()
            .name(format!("VoltMaster {}", role.name()))
            .spawn({
                let data = data.clone();
                let dir = directory.clone();
                move || ipc::run(data, dir, socket)
            })?;
        Ok(Self {
            data,
            directory,
            worker: Some(worker),
        })
    }
    pub fn directory(&self) -> &Path {
        &self.directory
    }
    pub fn role(&self) -> Role {
        self.data.role
    }
    pub fn view(&self) -> View {
        let mut v = self.data.view.lock().unwrap().clone();
        if self.mode() == 3
            && self.role() == Role::Main
            && v.target_revision != self.music().audio.target_version.load(Acquire)
        {
            v.received_hz = None;
        }
        v
    }
    pub fn mode(&self) -> u8 {
        self.data.mode.load(Acquire)
    }
    pub fn music(&self) -> &musical::Musician {
        &self.data.music
    }
    pub fn run(&self, operation: musical::Operation) {
        if self.role() != Role::Main {
            return;
        }
        *self.data.music.request.lock().unwrap() = Some(operation);
        if let Some(host) = self.data.host.lock().unwrap().as_ref() {
            host.request_process();
        }
        self.data.notify_state();
        self.wake();
    }
    pub fn change_settings(&self, value: musical::Settings) {
        self.music().set_settings(value);
        self.data.notify_state();
    }
    pub fn load_profile(&self, p: musical::Profile) {
        self.music().restore(Some(p));
        self.data.notify_state();
        self.wake();
    }
    pub fn set_mode(&self, mode: u8) {
        let mut pos = self.data.location.lock().unwrap();
        pos.version += 1;
        pos.manual.clear();
        self.activate();
        *self.data.view.lock().unwrap() = View::default();
        self.data.mode.store(mode, Release);
        self.wake();
    }
    pub fn set_location(&self, position: Position, description: String) {
        let mut p = self.data.location.lock().unwrap();
        if p.position == position && p.description == description {
            return;
        }
        let same_chain = !p.position.project.is_empty()
            && !p.position.branch.is_empty()
            && p.position.project == position.project
            && p.position.live_project == position.live_project
            && p.position.branch == position.branch;
        if !same_chain {
            p.version += 1;
            p.manual.clear();
            self.activate();
            *self.data.view.lock().unwrap() = View::default();
        }
        p.position = position;
        p.description = description;
        self.wake();
    }
    pub fn connect_candidate(&self, candidate: &ListenerCandidate) {
        if self.role() != Role::Main {
            return;
        }
        let local_version = self.data.location.lock().unwrap().version;
        *self.data.confirm.lock().unwrap() = Some(Confirmation {
            code: candidate.code,
            local_version,
            selected: Some((candidate.id.clone(), candidate.version)),
        });
        self.wake();
    }
    pub fn connect_listener(&self, code: u32) {
        if self.role() == Role::Main {
            self.confirm_listener(code);
        }
    }
    pub fn confirm_listener(&self, code: u32) {
        let version = self.data.location.lock().unwrap().version;
        *self.data.confirm.lock().unwrap() = Some(Confirmation {
            code,
            local_version: version,
            selected: None,
        });
        self.wake();
    }
    fn wake(&self) {
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
    pub fn activate(&self) -> u64 {
        self.data.epoch.fetch_add(1, AcqRel) + 1
    }
    pub fn capture_epoch(&self) -> u64 {
        self.data.epoch.load(Acquire)
    }
    pub fn frames(&self, frames: u32) {
        self.data.frames.fetch_add(frames as u64, Relaxed);
    }
    pub fn set_peak(&self, peak: f32) {
        self.data.peak.store(peak.to_bits(), Relaxed);
    }
    pub fn note(&self) {
        self.data.notes.fetch_add(1, Relaxed);
    }
    pub fn tuning(&self) {
        self.data.tunings.fetch_add(1, Relaxed);
    }
    pub fn bent(&self) {
        self.data.sent.fetch_add(1, Relaxed);
    }
    pub fn capture(
        &self,
        channel: usize,
        epoch: u64,
        rate: u32,
        first: u64,
        samples: &[f32],
        constant: bool,
    ) {
        let Some(queue) = self.data.queues.get(channel) else {
            return;
        };
        for (i, chunk) in samples.chunks(CHUNK).enumerate() {
            queue.push(
                epoch,
                u64::from(rate),
                0,
                first + (i * CHUNK) as u64,
                chunk.len(),
                |j| if constant { samples[0] } else { chunk[j] },
            );
        }
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        self.data.quit.store(true, Release);
        self.wake();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
