//! Off-audio-thread rendezvous. Each endpoint owns a private-address Unix socket.
use super::{Data, Role, View};
use crate::location::{Position, Relation, relation};
use crate::{
    calibrator::{Controller, Live},
    measurement::{Arm, ListenerTrial, Reply},
};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        net::UnixDatagram,
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::Ordering::{AcqRel, Acquire, Relaxed},
    },
    time::{Duration, Instant},
};
use voltmaster_core::PitchDetector;

const HEARTBEAT: Duration = Duration::from_millis(300);
const EXPIRY: Duration = Duration::from_secs(2);

pub fn random_id() -> io::Result<String> {
    let mut id = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut id)?;
    Ok(id.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn directory() -> PathBuf {
    PathBuf::from(format!("/tmp/voltmaster-{}", unsafe { libc::geteuid() }))
}
pub fn prepare(path: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let info = fs::symlink_metadata(path)?;
    if !info.is_dir() || info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "VoltMaster link directory is not private to this user",
        ));
    }
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ad {
    id: String,
    role: Role,
    version: u64,
    code: u32,
    pos: Position,
    manual: String,
    label: String,
}
impl Ad {
    fn encode(&self) -> String {
        format!(
            "VM4\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.id,
            self.role.name(),
            self.version,
            self.code,
            self.pos.project,
            self.pos.live_project,
            self.pos.branch,
            self.pos.index.map(|v| v.to_string()).unwrap_or_default(),
            self.manual,
            self.label
        )
    }
    fn parse(msg: &str) -> Option<Self> {
        let parts: Vec<_> = msg.split('\t').collect();
        let [
            "VM4",
            id,
            role,
            version,
            code,
            project,
            live_project,
            branch,
            index,
            manual,
            label,
        ] = parts[..]
        else {
            return None;
        };
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let role = match role {
            "main" => Role::Main,
            "listener" => Role::Listener,
            _ => return None,
        };
        Some(Self {
            id: id.into(),
            role,
            version: version.parse().ok()?,
            code: code.parse().ok()?,
            pos: Position {
                project: project.into(),
                live_project: live_project.into(),
                branch: branch.into(),
                index: index.parse().ok(),
            },
            manual: manual.into(),
            label: label.into(),
        })
    }
    fn key(&self) -> String {
        format!("{}:{}", self.id, self.version)
    }
}
fn offers(dir: &Path) -> Vec<Ad> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            if e.path().extension()? != "ad" {
                return None;
            }
            let meta = e.metadata().ok()?;
            if meta.len() > 16384 || meta.modified().ok()?.elapsed().ok()? > EXPIRY {
                return None;
            }
            let ad = Ad::parse(&fs::read_to_string(e.path()).ok()?)?;
            (e.path().file_stem()?.to_str()? == ad.id).then_some(ad)
        })
        .collect()
}
// GUI discovery and confirmation share this test. A stale menu cannot take an
// established Listener away from another live main.
fn available_listener(main: &Ad, listener: &Ad, all: &[Ad]) -> bool {
    listener.role == Role::Listener
        && relation(&main.pos, &listener.pos) != Relation::Incompatible
        && !all.iter().any(|other| {
            other.role == Role::Main
                && other.id != main.id
                && (other.manual == listener.key() || listener.manual == other.key())
        })
}
fn pair<'a>(me: &Ad, all: &'a [Ad]) -> Option<&'a Ad> {
    let compatible = |a: &Ad, b: &Ad| relation(&a.pos, &b.pos) != Relation::Incompatible;
    let unique = |a: &Ad, b: &Ad| {
        !a.pos.live_project.is_empty()
            && a.pos.live_project == b.pos.live_project
            && relation(&a.pos, &b.pos) == Relation::Downstream
            && all
                .iter()
                .filter(|x| {
                    x.role == Role::Main && relation(&x.pos, &b.pos) == Relation::Downstream
                })
                .count()
                == 1
            && all
                .iter()
                .filter(|x| {
                    x.role == Role::Listener && relation(&a.pos, &x.pos) == Relation::Downstream
                })
                .count()
                == 1
    };
    let mut peers = all.iter().filter(|other| {
        if other.role == me.role {
            return false;
        }
        let (m, l) = if me.role == Role::Main {
            (me, *other)
        } else {
            (*other, me)
        };
        if !compatible(m, l) {
            return false;
        }
        // Every explicit claim must agree, and neither endpoint may be claimed
        // by another live instance. Use current local state, not our stale ad.
        let live_claim = |a: &Ad| {
            all.iter()
                .filter(|x| x.id != me.id)
                .chain(std::iter::once(me))
                .any(|x| a.manual == x.key())
        };
        let m_claim = live_claim(m);
        let l_claim = live_claim(l);
        let claims_agree = (!m_claim || m.manual == l.key()) && (!l_claim || l.manual == m.key());
        let contested = all
            .iter()
            .filter(|x| x.id != me.id)
            .chain(std::iter::once(me))
            .any(|x| {
                (x.id != m.id && x.id != l.id) && (x.manual == m.key() || x.manual == l.key())
            });
        claims_agree && !contested && (m_claim || l_claim || unique(m, l))
    });
    let peer = peers.next()?;
    peers.next().is_none().then_some(peer)
}
#[derive(PartialEq, Eq)]
struct Session {
    peer: String,
    remote_version: u64,
    local_version: u64,
    token: String,
    seq: u64,
    accepted: u64,
    linked: bool,
}
impl Session {
    fn new(a: &Ad, b: &Ad) -> io::Result<Self> {
        Ok(Self {
            peer: b.id.clone(),
            remote_version: b.version,
            local_version: a.version,
            token: if a.role == Role::Main {
                random_id()?
            } else {
                String::new()
            },
            seq: 0,
            accepted: 0,
            linked: false,
        })
    }
    fn send(&self, socket: &UnixDatagram, dir: &Path, me: &Ad, kind: &str, value: &str) {
        let frame = format!(
            "VM4 {} {} {} {} {} {} {} {}",
            kind, me.id, self.peer, me.version, self.remote_version, self.token, self.seq, value
        );
        let _ = socket.send_to(frame.as_bytes(), dir.join(format!("{}.sock", self.peer)));
    }
}
struct Analysis {
    window: [Vec<f32>; 2],
    next: [u64; 2],
    rate: u32,
    detector: Option<PitchDetector>,
    epoch: u64,
    length: [usize; 2],
}
impl Analysis {
    fn new() -> Self {
        Self {
            window: Default::default(),
            next: [0; 2],
            rate: 0,
            detector: None,
            epoch: 0,
            length: [0; 2],
        }
    }
    fn drain(
        &mut self,
        data: &Data,
        epoch: u64,
        trial: &mut Option<ListenerTrial>,
    ) -> Option<Option<Live>> {
        if epoch != self.epoch {
            self.window.iter_mut().for_each(Vec::clear);
            self.next = [0; 2];
            self.length = [0; 2];
            self.epoch = epoch;
        }
        let mut result = [None, None];
        for (ch, queue) in data.queues.iter().enumerate() {
            for _ in 0..512 {
                let Some(block) = queue.pop() else { break };
                if block.version != epoch {
                    continue;
                }
                let rate = block.command as u32;
                if let Some(t) = trial.as_mut().filter(|t| t.epoch == epoch) {
                    t.feed(
                        ch,
                        data.channels.load(Relaxed).clamp(1, 2) as usize,
                        rate,
                        block.first,
                        &block.samples[..block.len],
                    );
                }
                if rate != self.rate {
                    self.rate = rate;
                    self.detector = PitchDetector::new(rate).ok();
                    self.window.iter_mut().for_each(Vec::clear);
                    self.length = [0; 2];
                }
                let window = &mut self.window[ch];
                if block.first != self.next[ch] {
                    window.clear()
                }
                self.next[ch] = block.first + block.len as u64;
                window.extend_from_slice(&block.samples[..block.len]);
                let base = (rate / 8) as usize;
                let len = self.length[ch].max(base);
                if len >= 256 && window.len() >= len {
                    let obs = self.detector.as_mut().map(|d| d.observe(&window[..len]));
                    if matches!(obs, Some(Err(voltmaster_core::PitchIssue::TooShort)))
                        && len < (rate as usize)
                    {
                        self.length[ch] = len * 2;
                        continue;
                    }
                    result[ch] = Some(obs.and_then(Result::ok).map(|m| Live {
                        rate,
                        middle: self.next[ch] - window.len() as u64 + len as u64 / 2,
                        hz: m.frequency.get(),
                    }));
                    if let Some(Some(v)) = result[ch] {
                        self.length[ch] = if v.hz > 160. { base } else { len };
                    }
                    window.drain(..len);
                }
            }
        }
        match result {
            [None, None] => None,
            [Some(Some(v)), _] | [_, Some(Some(v))] => Some(Some(v)),
            _ => Some(None),
        }
    }
}
fn trace(file: &mut Option<fs::File>, line: &str) {
    if let Some(f) = file
        && f.metadata().is_ok_and(|m| m.len() < 512 * 1024)
    {
        let _ = writeln!(f, "{line}");
    }
}
pub fn run(data: Arc<Data>, dir: PathBuf, socket: UnixDatagram) {
    let path = dir.join(format!("{}.ad", data.id));
    let tmp = path.with_extension("new");
    let mut session: Option<Session> = None;
    let mut last_ad = None;
    let mut last_write = Instant::now() - EXPIRY;
    let mut last_heard = Instant::now();
    let mut last_capture = Instant::now() - EXPIRY;
    let mut previous_trace = String::new();
    let mut trace_file = None;
    let trace_product =
        std::env::var_os("VOLTMASTER_TRACE").is_some() || dir.join("enable-diagnostics").is_file();
    let mut analysis = Analysis::new();
    let mut audible = None;
    let mut received = None;
    let mut remote_peak = 0f32;
    let mut target_revision = 0;
    let mut input_sample: Option<Live> = None;
    let mut remote_sample: Option<Live> = None;
    let mut controller = Controller::default();
    let mut trial: Option<ListenerTrial> = None;
    let mut result: Option<Reply> = None;
    let mut previous_arm: Option<Arm> = None;
    let mut trial_order = crate::measurement::TrialOrder::default();
    let mut buf = [0u8; 512];
    let mut all = Vec::new();
    let mut last_scan = Instant::now() - EXPIRY;
    while !data.quit.load(Acquire) {
        let mode = data.mode.load(Acquire);
        if mode == 0 {
            if last_ad.take().is_some() {
                let _ = fs::remove_file(&path);
            }
            session = None;
            received = None;
            audible = None;
            std::thread::park();
            continue;
        }
        if trace_file.is_none() && (mode != 3 || trace_product) {
            trace_file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(dir.join(format!("{}.trace", data.id)))
                .ok();
        }
        let loc = data.location.lock().unwrap().clone();
        let mut me = Ad {
            id: data.id.clone(),
            role: data.role,
            version: loc.version,
            code: loc.code,
            pos: loc.position.clone(),
            manual: loc.manual,
            label: loc
                .description
                .chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect(),
        };
        let confirmation = data.confirm.lock().unwrap().take();
        if last_scan.elapsed() >= HEARTBEAT
            || last_ad.as_ref() != Some(&me)
            || confirmation.is_some()
        {
            all = offers(&dir);
            last_scan = Instant::now();
        }
        if all
            .iter()
            .any(|a| a.role == me.role && a.code == me.code && a.id < me.id)
        {
            let mut state = data.location.lock().unwrap();
            state.code = (state.code + 1) % 1_000_000;
            me.code = state.code;
        }
        if let Some(confirmation) = confirmation
            && confirmation.local_version == me.version
        {
            let matches: Vec<_> = all
                .iter()
                .filter(|a| {
                    a.role != me.role
                        && (confirmation.selected.is_none() || available_listener(&me, a, &all))
                        && confirmation
                            .selected
                            .as_ref()
                            .map_or(a.code == confirmation.code, |(id, version)| {
                                a.id == *id && a.version == *version
                            })
                        && if me.role == Role::Main {
                            relation(&me.pos, &a.pos)
                        } else {
                            relation(&a.pos, &me.pos)
                        } != Relation::Incompatible
                })
                .collect();
            if let [main] = matches.as_slice() {
                let mut state = data.location.lock().unwrap();
                if state.version == me.version {
                    state.manual = main.key();
                    me.manual = state.manual.clone();
                    me.version = state.version;
                }
            }
        }
        if last_ad.as_ref() != Some(&me) || last_write.elapsed() >= HEARTBEAT {
            if fs::write(&tmp, me.encode()).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
            if last_ad.as_ref() != Some(&me) {
                trace(
                    &mut trace_file,
                    &format!(
                        "{} pid={} location {} ad {}",
                        me.role.name(),
                        std::process::id(),
                        loc.description,
                        me.encode()
                    ),
                );
            }
            last_ad = Some(me.clone());
            last_write = Instant::now();
        }
        let current = pair(&me, &all);
        let mut changed = match (&session, current) {
            (Some(s), Some(p)) => {
                s.peer != p.id || s.remote_version != p.version || s.local_version != me.version
            }
            (None, None) => false,
            _ => true,
        };
        if session.as_ref().is_some_and(|s| s.linked) && last_heard.elapsed() > EXPIRY {
            changed = true;
        }
        if changed {
            session = current.and_then(|p| Session::new(&me, p).ok());
            received = None;
            trial = None;
            remote_peak = 0.;
            trial_order = crate::measurement::TrialOrder::default();
            target_revision = 0;
            result = None;
            input_sample = None;
            remote_sample = None;
            previous_arm = None;
            last_heard = Instant::now();
            if me.role == Role::Listener {
                data.epoch.fetch_add(1, AcqRel);
            }
        }
        let epoch = data.epoch.load(Acquire);
        if analysis.epoch != epoch {
            audible = None;
            input_sample = None;
        }
        if let Some(value) = analysis.drain(&data, epoch, &mut trial) {
            input_sample = value;
            audible = value.map(|v| v.hz);
            last_capture = Instant::now();
        }
        if data.epoch.load(Acquire) != epoch || last_capture.elapsed() > Duration::from_millis(550)
        {
            audible = None;
            input_sample = None;
        }
        let arm = if mode == 3 && me.role == Role::Main {
            let version = data.music.audio.version();
            let arm = controller.tick(
                &data,
                session
                    .as_ref()
                    .filter(|s| s.linked)
                    .map(|s| s.token.as_str()),
                remote_sample,
                result.take(),
            );
            if data.music.audio.version() != version {
                data.notify_state();
            }
            arm
        } else {
            None
        };
        if let Some(s) = session.as_mut() {
            if me.role == Role::Main {
                if s.linked {
                    // Keep one outstanding request. Resend that sequence until it is acknowledged.
                    if s.seq == s.accepted {
                        s.seq = s.seq.saturating_add(1);
                    }
                    let requested = data.music.audio.target_version.load(Acquire);
                    if requested != target_revision {
                        received = None;
                        remote_sample = None;
                    }
                    s.send(&socket, &dir, &me, "READ", &requested.to_string());
                    if let Some(arm) = arm {
                        s.send(&socket, &dir, &me, "ARM", &arm.encode());
                    } else if let Some(old) = previous_arm {
                        s.send(&socket, &dir, &me, "RELEASE", &old.encode());
                    }
                    previous_arm = arm;
                } else {
                    s.send(&socket, &dir, &me, "HELLO", "0");
                }
            }
            for _ in 0..32 {
                let Ok((n, source)) = socket.recv_from(&mut buf) else {
                    break;
                };
                if source.as_pathname() != Some(dir.join(format!("{}.sock", s.peer)).as_path()) {
                    continue;
                }
                let Ok(line) = std::str::from_utf8(&buf[..n]) else {
                    continue;
                };
                let words: Vec<_> = line.split_ascii_whitespace().collect();
                let ["VM4", kind, src, dst, src_rev, dst_rev, token, seq, value] = words[..] else {
                    continue;
                };
                if src != s.peer
                    || dst != me.id
                    || src_rev.parse() != Ok(s.remote_version)
                    || dst_rev.parse() != Ok(s.local_version)
                    || token.len() != 32
                {
                    continue;
                }
                let Ok(seq) = seq.parse::<u64>() else {
                    continue;
                };
                match (me.role, kind) {
                    (Role::Listener, "HELLO") if s.token.is_empty() || s.token == token => {
                        s.token = token.into();
                        s.linked = true;
                        s.send(&socket, &dir, &me, "ACK", "0");
                    }
                    (Role::Main, "ACK") if token == s.token && seq == 0 => {
                        s.linked = true;
                    }
                    (Role::Listener, "ARM") if s.linked && token == s.token && mode == 3 => {
                        let Some(arm) = Arm::decode(value) else {
                            continue;
                        };
                        if trial_order.accept(arm.key, seq) {
                            let generation = data.epoch.fetch_add(1, AcqRel) + 1;
                            trial = Some(ListenerTrial::new(arm, generation));
                        }
                        if let Some(reply) = trial
                            .as_ref()
                            .filter(|t| t.arm.key == arm.key)
                            .and_then(|t| t.reply)
                        {
                            s.send(&socket, &dir, &me, "RESULT", &reply.encode());
                        }
                    }
                    (Role::Listener, "RELEASE") if s.linked && token == s.token => {
                        if let Some(a) = Arm::decode(value)
                            && trial.as_ref().is_some_and(|t| t.arm.key == a.key)
                        {
                            trial = None;
                        }
                    }
                    (Role::Main, "RESULT") if s.linked && token == s.token => {
                        if let Some(v) = Reply::decode(value)
                            && arm.is_some_and(|a| a.key == v.key)
                        {
                            result = Some(v);
                        }
                    }
                    (Role::Listener, "READ")
                        if s.linked
                            && token == s.token
                            && seq > 0
                            && (seq == s.seq || seq == s.seq.saturating_add(1)) =>
                    {
                        s.seq = seq;
                        let Ok(requested) = value.parse::<u64>() else {
                            continue;
                        };
                        if requested != target_revision {
                            target_revision = requested;
                            input_sample = None;
                            audible = None;
                            data.epoch.fetch_add(1, AcqRel);
                        }
                        let peak = f32::from_bits(data.peak.load(Relaxed));
                        s.send(
                            &socket,
                            &dir,
                            &me,
                            "VALUE",
                            &input_sample.map_or_else(
                                || format!("{target_revision},0,0,0,{peak}"),
                                |s| {
                                    format!(
                                        "{target_revision},{},{},{},{peak}",
                                        s.rate, s.middle, s.hz
                                    )
                                },
                            ),
                        );
                    }
                    (Role::Main, "VALUE")
                        if s.linked && token == s.token && seq == s.seq && seq > s.accepted =>
                    {
                        let mut fields = value.split(',');
                        let Some(revision) = fields.next().and_then(|s| s.parse::<u64>().ok())
                        else {
                            continue;
                        };
                        let (Some(rate), Some(middle), Some(hz), Some(peak), None) = (
                            fields.next().and_then(|s| s.parse::<u32>().ok()),
                            fields.next().and_then(|s| s.parse::<u64>().ok()),
                            fields.next().and_then(|s| s.parse::<f64>().ok()),
                            fields.next().and_then(|s| s.parse::<f32>().ok()),
                            fields.next(),
                        ) else {
                            continue;
                        };
                        if !hz.is_finite() || hz < 0. || !peak.is_finite() || peak < 0. {
                            continue;
                        }
                        s.accepted = seq;
                        if revision != data.music.audio.target_version.load(Acquire) {
                            continue;
                        }
                        target_revision = revision;
                        remote_peak = peak;
                        received = (hz > 0.).then_some(hz);
                        remote_sample = received.map(|hz| Live { rate, middle, hz });
                    }
                    _ => continue,
                }
                last_heard = Instant::now();
            }
        } else {
            for _ in 0..32 {
                if socket.recv_from(&mut buf).is_err() {
                    break;
                }
            }
        }
        let peer = session
            .as_ref()
            .filter(|s| s.linked)
            .map(|s| s.peer.clone());
        if trace_file.is_some() {
            let drive = data.music.audio.command().unwrap_or_default();
            let peak = f32::from_bits(data.peak.load(Relaxed));
            let done = data.music.audio.finished.load(Relaxed);
            let state = if mode == 3 && data.role == Role::Main {
                data.music.status.lock().unwrap().message.clone()
            } else {
                String::new()
            };
            let summary = format!(
                "role={} peer={} mode={} notes={} tuning={} sent_bends={} frames={} local={} received={}",
                me.role.name(),
                peer.as_deref().unwrap_or("-"),
                mode,
                data.notes.load(Relaxed),
                data.tunings.load(Relaxed),
                data.sent.load(Relaxed),
                data.frames.load(Relaxed),
                audible.unwrap_or(0.),
                received.unwrap_or(0.)
            );
            let change = format!(
                "{peer:?} {:?} {:?} {} {} {} {} {} {} {state}",
                audible.map(|x| (x * 10.).round() as u64),
                received.map(|x| (x * 10.).round() as u64),
                data.notes.load(Relaxed),
                data.tunings.load(Relaxed),
                data.sent.load(Relaxed),
                drive.serial,
                done,
                (peak * 10.).round()
            );
            if change != previous_trace {
                trace(
                    &mut trace_file,
                    &format!(
                        "{summary} peak={peak} command_id={} gate={} pitch={} finished={done} status={state}",
                        drive.serial, drive.gate, drive.to
                    ),
                );
                previous_trace = change;
            }
        }
        {
            let place = data.location.lock().unwrap();
            if place.version == me.version && data.epoch.load(Acquire) == epoch {
                *data.view.lock().unwrap() = View {
                    peer,
                    manual: !me.manual.is_empty() || current.is_some_and(|a| !a.manual.is_empty()),
                    received_hz: received,
                    target_revision,
                    peak: if me.role == Role::Listener {
                        f32::from_bits(data.peak.load(Relaxed))
                    } else {
                        remote_peak
                    },
                    local_hz: audible,
                    location: loc.description,
                    code: me.code,
                    listeners: all
                        .iter()
                        .filter(|a| available_listener(&me, a, &all))
                        .map(|a| crate::ListenerCandidate {
                            id: a.id.clone(),
                            version: a.version,
                            code: a.code,
                            location: a.label.clone(),
                        })
                        .collect(),
                    senders: all
                        .iter()
                        .filter(|a| {
                            a.role == Role::Main
                                && relation(&a.pos, &me.pos) != Relation::Incompatible
                        })
                        .map(|a| a.code)
                        .collect(),
                };
            }
        }
        std::thread::park_timeout(Duration::from_millis(20));
    }
    for file in [path, tmp, dir.join(format!("{}.sock", data.id))] {
        let _ = fs::remove_file(file);
    }
}

#[cfg(test)]
mod ramp_diagnostics {
    use super::*;
    use voltmaster_core::{
        calibration::CalibrationGrid,
        correction::CommandRange,
        discovery::{SweepObservation, SweepTrace},
    };

    #[test]
    fn continuous_low_ramp_seeds_remain_accurate_across_the_window_size_change() {
        for shape in ["sine", "saw", "triangle"] {
            let mut fitted = false;
            for speed in [2., 1.] {
                let dir = PathBuf::from(format!("/tmp/vm-ramp-{}", random_id().unwrap()));
                let endpoint = crate::Endpoint::in_directory(Role::Listener, dir.clone()).unwrap();
                let rate = 48000u32;
                let start = 34.;
                let end = 86.;
                let opening = 1.25;
                let duration = (end - start) / speed;
                let mut trace =
                    SweepTrace::new(start - 12., end - 12., rate, duration * f64::from(rate))
                        .unwrap();
                let mut analysis = Analysis::new();
                let mut phase = 0f64;
                let mut first = 0u64;
                while first < ((opening + duration + 1.25) * f64::from(rate)) as u64 {
                    let mut samples = [0f32; 128];
                    for (i, sample) in samples.iter_mut().enumerate() {
                        let seconds = (first + i as u64) as f64 / f64::from(rate);
                        let pitch = start + ((seconds - opening) * speed).clamp(0., end - start);
                        let hz = 440. * 2f64.powf((pitch - 69.) / 12.);
                        phase = (phase + hz / f64::from(rate)).fract();
                        *sample = (0.3
                            * match shape {
                                "sine" => (std::f64::consts::TAU * phase).sin(),
                                "saw" => {
                                    (1..=16)
                                        .map(|k| {
                                            (std::f64::consts::TAU * phase * f64::from(k)).sin()
                                                / f64::from(k)
                                        })
                                        .sum::<f64>()
                                        * 0.5
                                }
                                _ => 1. - 4. * (phase - 0.5).abs(),
                            }) as f32;
                    }
                    endpoint.capture(0, 1, rate, first, &samples, false);
                    if let Some(Some(live)) = analysis.drain(&endpoint.data, 1, &mut None) {
                        let seconds = live.middle as f64 / f64::from(rate);
                        let expected = start + ((seconds - opening) * speed).clamp(0., end - start);
                        let error =
                            (voltmaster_core::discovery::musical_pitch(live.hz) - expected) * 100.;
                        if (expected - 51.).abs() < 1.5 {
                            assert!(error.abs() < 1., "{shape} at MIDI{expected}: {error} cents");
                        }
                        trace.push(SweepObservation {
                            middle: live.middle,
                            hz: live.hz,
                        });
                    }
                    first += samples.len() as u64;
                }
                let result =
                    trace.fit_seed(CalibrationGrid::new(36, 84, 3).unwrap(), CommandRange::MIDI);
                drop(endpoint);
                fs::remove_dir_all(dir).unwrap();
                let curve = match result {
                    Ok(curve) => curve,
                    Err(voltmaster_core::discovery::DiscoveryFailure::Timing) if speed == 2. => {
                        continue;
                    }
                    Err(issue) => panic!("{shape} at {speed} st/sec: {issue:?}"),
                };
                for (key, command) in curve.grid().keys().zip(curve.knots()) {
                    assert!(
                        (command.get() - (f64::from(key) - 12.)).abs() < 0.1,
                        "{shape} MIDI{key}: command {}",
                        command.get()
                    );
                }
                fitted = true;
                break;
            }
            assert!(fitted, "{shape} must yield a usable sweep seed");
        }
    }
}

#[cfg(test)]
mod pairing_tests {
    use super::*;
    fn ad(n: u8, role: Role, index: u32) -> Ad {
        Ad {
            id: format!("{n:032x}"),
            role,
            version: 1,
            code: u32::from(n),
            pos: Position {
                project: "copied".into(),
                live_project: String::new(),
                branch: "track".into(),
                index: Some(index),
            },
            manual: String::new(),
            label: "Projet é / Synthèse / 音".into(),
        }
    }
    #[test]
    fn explicit_pair_rejects_competing_and_conflicting_live_claims() {
        let mut m = ad(1, Role::Main, 0);
        let l = ad(2, Role::Listener, 2);
        let mut other = ad(3, Role::Main, 0);
        assert!(pair(&m, &[]).is_none());
        assert!(pair(&m, &[l.clone(), ad(4, Role::Listener, 3)]).is_none());
        m.manual = l.key();
        assert!(pair(&m, &[m.clone(), l.clone()]).is_some());
        assert!(pair(&l, &[m.clone(), l.clone()]).is_some());
        other.manual = l.key();
        let all = [m.clone(), l.clone(), other.clone()];
        assert!(pair(&m, &all).is_none());
        assert!(pair(&l, &all).is_none());
        let mut claimed = l.clone();
        claimed.manual = other.key();
        assert!(pair(&m, &[m.clone(), claimed.clone(), other]).is_none());
        let mut reversed = l.clone();
        reversed.pos.index = Some(0);
        m.manual = reversed.key();
        assert!(pair(&m, &[m.clone(), reversed]).is_none());
        let mut wrong_track = l;
        wrong_track.pos.branch = "another".into();
        assert!(pair(&m, &[m.clone(), wrong_track]).is_none());
    }
    #[test]
    fn advertisements_roundtrip_unicode_and_reject_older_wire_versions() {
        let a = ad(1, Role::Main, 0);
        assert_eq!(Ad::parse(&a.encode()), Some(a.clone()));
        assert!(Ad::parse(&a.encode().replacen("VM4", "VM3", 1)).is_none());
    }
}
