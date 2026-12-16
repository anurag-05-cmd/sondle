// Encrypted same-network listening rooms. The creator remains the clock relay
// even after handing the host controls to another listener.
use super::{
    Entry, Instant, Item, PlaybackCommand, PlaybackPhase, Playlist, State, Studio, catalog,
};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce, aead::Aead};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
};

const PORT: u16 = 43718;
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const HEARTBEAT: u64 = 2000;
const LIMIT: u64 = 4 * 3600 * 1000;
const MAX_PEERS: usize = 7;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
enum Request {
    Ping,
    Leave,
    Toggle,
    Next,
    Seek(u64),
    Add(String),
    Give(u64),
    Remove(u64),
    Allow,
    End,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
struct Music {
    id: Option<String>,
    playing: bool,
    position: u64,
    queue: Vec<String>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
struct Board {
    host: u64,
    shared: bool,
    people: Vec<(u64, String)>,
    music: Music,
}
#[derive(Serialize, Deserialize, PartialEq, Debug)]
enum Packet {
    Send {
        sender: u64,
        name: String,
        serial: u64,
        stamp: u64,
        request: Request,
    },
    Sync {
        recipient: u64,
        version: u64,
        ack: u64,
        stamp: u64,
        board: Board,
    },
    Closed(u64),
}
fn private(addr: SocketAddr) -> bool {
    matches!(addr,SocketAddr::V4(a) if a.ip().is_private() || a.ip().is_loopback() || a.ip().is_link_local())
}
fn secret(code: &str) -> Option<XChaCha20Poly1305> {
    if code.len() > 32 {
        return None;
    }
    let code = code.to_ascii_uppercase().replace([' ', '-'], "");
    if code.len() != 16 || !code.bytes().all(|b| ALPHABET.contains(&b)) {
        return None;
    }
    XChaCha20Poly1305::new_from_slice(&Sha256::digest(code.as_bytes())).ok()
}
fn create_code() -> Option<String> {
    let mut buf = [0; 16];
    getrandom::fill(&mut buf).ok()?;
    Some(
        buf.chunks(4)
            .map(|group| {
                group
                    .iter()
                    .map(|n| ALPHABET[(n & 31) as usize] as char)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("-"),
    )
}
fn seal(cipher: &XChaCha20Poly1305, msg: &Packet) -> Option<Vec<u8>> {
    let mut n = [0; 24];
    getrandom::fill(&mut n).ok()?;
    let json = serde_json::to_vec(msg).ok()?;
    let mut data = n.to_vec();
    data.extend(cipher.encrypt(&XNonce::from(n), json.as_slice()).ok()?);
    (data.len() <= 1400).then_some(data)
}
fn open(cipher: &XChaCha20Poly1305, data: &[u8]) -> Option<Packet> {
    if !(41..=1400).contains(&data.len()) {
        return None;
    }
    let n: [u8; 24] = data[..24].try_into().ok()?;
    let bytes = cipher.decrypt(&XNonce::from(n), &data[24..]).ok()?;
    serde_json::from_slice(&bytes).ok()
}
fn nickname(s: &str) -> String {
    let name: String = s
        .trim()
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
        .take(12)
        .collect();
    if name.is_empty() {
        "Listener".into()
    } else {
        name
    }
}
fn permitted(request: &Request, host: bool, shared: bool) -> bool {
    match request {
        Request::Add(id) => catalog::valid_id(id),
        Request::Toggle | Request::Next | Request::Seek(_) => host || shared,
        Request::Give(_) | Request::Remove(_) | Request::End | Request::Allow => host,
        Request::Ping | Request::Leave => true,
    }
}
fn track(item: &Item) -> Option<String> {
    if let Entry::External(id) = &item.entry
        && catalog::valid_id(id)
    {
        Some(id.clone())
    } else {
        None
    }
}
struct Peer {
    addr: SocketAddr,
    id: u64,
    name: String,
    ack: u64,
    stamp: u64,
    seen: u64,
    last_action: u64,
}
struct Room {
    socket: UdpSocket,
    cipher: XChaCha20Poly1305,
    start: Instant,
    name: String,
    id: u64,
    server: Option<SocketAddr>,
    peers: Vec<Peer>,
    board: Board,
    serial: u64,
    version: u64,
    ack: u64,
    last_seen: u64,
    send_at: u64,
    pending: VecDeque<Request>,
    latency: u64,
    stamp: u64,
    locked: bool,
    last_correction: u64,
    previous: Option<(Playlist, u64)>,
    failed: Option<String>,
}
impl Room {
    fn new(host: bool, code: &str, name: &str) -> Result<Self, &'static str> {
        let cipher = secret(code).ok_or("Enter the 16-character Session Code.")?;
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, if host { PORT } else { 0 }))
            .map_err(|_| "Cannot start room. Check whether another session is running.")?;
        socket
            .set_nonblocking(true)
            .and_then(|_| socket.set_broadcast(!host))
            .map_err(|_| "Local network unavailable.")?;
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| "Could not create session.")?;
        let id = if host {
            0
        } else {
            u64::from_le_bytes(random).max(1)
        };
        Ok(Self {
            socket,
            cipher,
            start: Instant::now(),
            id,
            name: nickname(name),
            server: None,
            peers: vec![],
            board: Board::default(),
            serial: 0,
            version: 0,
            ack: 0,
            last_seen: 0,
            send_at: 0,
            pending: VecDeque::new(),
            latency: 0,
            stamp: 0,
            locked: false,
            last_correction: 0,
            previous: None,
            failed: None,
        })
    }
    fn elapsed(&self) -> u64 {
        self.start.elapsed().as_millis() as u64 + 1
    }
    fn send(&self, dest: SocketAddr, msg: Packet) {
        if let Some(bytes) = seal(&self.cipher, &msg) {
            let _ = self.socket.send_to(&bytes, dest);
        }
    }
    fn close(&self) {
        if self.id == 0 {
            for peer in &self.peers {
                self.send(peer.addr, Packet::Closed(peer.id));
            }
        } else if let Some(dest) = self.server {
            self.send(
                dest,
                Packet::Send {
                    sender: self.id,
                    name: self.name.clone(),
                    serial: self.serial + 1,
                    stamp: self.elapsed(),
                    request: Request::Leave,
                },
            );
        }
    }
    fn post(&mut self, req: Request) {
        if self.pending.len() < 8 {
            self.pending.push_back(req);
            self.send_at = 0;
        }
    }
    fn update_host(&mut self, state: &mut State, req: Request) -> bool {
        match req {
            Request::Toggle if self.board.music.id.is_some() => state.toggle_play(),
            Request::Next if state.list.upcoming.front().and_then(track).is_some() => {
                state.command(PlaybackCommand::Next)
            }
            Request::Seek(t) if t <= 86_400_000 && self.board.music.id.is_some() => {
                state.seek_to(t)
            }
            Request::Allow => self.board.shared = !self.board.shared,
            Request::Add(id) if catalog::valid_id(&id) && state.list.upcoming.len() < 32 => {
                let item = state.session_item(&id);
                state.edit(false, |list| list.add(item));
            }
            Request::Give(id) if id == 0 || self.peers.iter().any(|p| p.id == id) => {
                self.board.host = id
            }
            Request::Remove(id) if id != self.board.host => {
                if let Some(i) = self.peers.iter().position(|p| p.id == id) {
                    let peer = self.peers.remove(i);
                    self.send(peer.addr, Packet::Closed(id));
                    self.locked = true;
                }
            }
            Request::End => return true,
            _ => {}
        }
        self.send_at = 0;
        state.deferred_render = true;
        false
    }
    fn host_packet(
        &mut self,
        state: &mut State,
        now: u64,
        source: SocketAddr,
        packet: Packet,
    ) -> bool {
        let Packet::Send {
            sender,
            name,
            serial,
            stamp,
            request,
        } = packet
        else {
            return false;
        };
        if sender == 0 || stamp > LIMIT {
            return false;
        }
        let index = match self.peers.iter().position(|p| p.id == sender) {
            Some(i) => i,
            None if self.peers.len() < MAX_PEERS && request == Request::Ping && !self.locked => {
                self.peers.push(Peer {
                    addr: source,
                    id: sender,
                    name: nickname(&name),
                    ack: 0,
                    stamp: 0,
                    seen: 0,
                    last_action: 0,
                });
                self.peers.len() - 1
            }
            _ => return false,
        };
        let peer = &mut self.peers[index];
        if peer.addr != source
            || stamp <= peer.stamp
            || (now.saturating_sub(peer.seen) < 100 && peer.seen != 0)
        {
            return false;
        }
        peer.seen = now;
        peer.stamp = stamp;
        if request == Request::Leave {
            self.peers.remove(index);
            self.send_at = 0;
            return false;
        }
        if request == Request::Ping {
            self.send_at = 0;
            return false;
        }
        if serial != peer.ack + 1 || now.saturating_sub(peer.last_action) < 300 {
            return false;
        }
        peer.ack = serial;
        peer.last_action = now;
        self.send_at = 0;
        permitted(&request, sender == self.board.host, self.board.shared)
            && self.update_host(state, request)
    }
    fn broadcast(&mut self, state: &State, now: u64) {
        let music = Music {
            id: state.list.current.as_ref().and_then(track),
            playing: state
                .snapshot
                .as_ref()
                .is_some_and(|s| s.phase == PlaybackPhase::Playing),
            position: state.position_ms(),
            queue: state
                .list
                .upcoming
                .iter()
                .take(12)
                .filter_map(track)
                .collect(),
        };
        self.peers.retain(|p| now.saturating_sub(p.seen) < 15_000);
        if !self.peers.iter().any(|p| p.id == self.board.host) {
            self.board.host = 0;
        }
        let prev = &self.board.music;
        if music.id != prev.id
            || music.playing != prev.playing
            || music.queue != prev.queue
            || music.position.abs_diff(prev.position) > 500
            || self.board.people.len() != self.peers.len() + 1
        {
            self.send_at = 0;
        }
        self.board.music = music;
        if now < self.send_at {
            return;
        }
        self.board.people = std::iter::once((0, self.name.clone()))
            .chain(self.peers.iter().map(|p| (p.id, p.name.clone())))
            .collect();
        self.version += 1;
        for peer in &self.peers {
            self.send(
                peer.addr,
                Packet::Sync {
                    recipient: peer.id,
                    version: self.version,
                    ack: peer.ack,
                    stamp: peer.stamp,
                    board: self.board.clone(),
                },
            );
        }
        self.send_at = now + HEARTBEAT;
    }
    fn heartbeat(&mut self, now: u64) {
        if now < self.send_at {
            return;
        }
        let req = self.pending.front().cloned().unwrap_or(Request::Ping);
        self.serial = self.ack + u64::from(req != Request::Ping);
        self.stamp = now;
        let packet = Packet::Send {
            sender: self.id,
            name: self.name.clone(),
            serial: self.serial,
            stamp: now,
            request: req,
        };
        self.send(
            self.server
                .unwrap_or_else(|| (Ipv4Addr::BROADCAST, PORT).into()),
            packet,
        );
        self.send_at = now
            + if self.pending.is_empty() {
                HEARTBEAT
            } else {
                500
            };
    }
    fn follow(&mut self, state: &mut State, now: u64, source: SocketAddr, packet: Packet) -> bool {
        if self.server.is_some_and(|addr| addr != source) || source.port() != PORT {
            return false;
        }
        if let Packet::Closed(id) = packet {
            return id == self.id;
        }
        let Packet::Sync {
            recipient,
            version,
            ack,
            stamp,
            board,
        } = packet
        else {
            return false;
        };
        if recipient != self.id
            || version <= self.version
            || board.people.len() > 8
            || board.music.queue.len() > 12
            || board.music.position > 86_400_000
            || board
                .music
                .id
                .iter()
                .chain(&board.music.queue)
                .any(|id| !catalog::valid_id(id))
        {
            return false;
        }
        if stamp == self.stamp && stamp > 0 {
            self.latency = (now.saturating_sub(stamp) / 2).min(250);
            self.stamp = 0;
        }
        if ack > self.ack && ack == self.serial {
            self.ack = ack;
            self.pending.pop_front();
            if !self.pending.is_empty() {
                self.send_at = 0;
            }
        }
        self.server = Some(source);
        self.version = version;
        self.last_seen = now;
        if self.previous.is_none() {
            self.previous = Some((state.list.clone(), state.position_ms()));
            state.edit(false, |l| {
                l.upcoming.clear();
                l.repeat = super::Repeat::Off;
                true
            });
        }
        if self.board.music.id != board.music.id {
            self.failed = None;
            self.last_correction = 0;
        } else if state.snapshot.as_ref().is_some_and(|s| {
            matches!(s.phase, PlaybackPhase::Failed(_))
                || s.skipped > 0 && s.phase == PlaybackPhase::Finished
        }) {
            self.failed = board.music.id.clone();
        }
        self.board = board;
        let m = &self.board.music;
        if !m.playing || m.id.is_none() {
            if state
                .snapshot
                .as_ref()
                .is_some_and(|s| s.phase == PlaybackPhase::Playing)
            {
                state.command(PlaybackCommand::Pause);
            }
            if m.id.is_some()
                && m.id == state.list.current.as_ref().and_then(track)
                && state.position_ms().abs_diff(m.position) > 300
            {
                state.seek_to(m.position);
            }
            return false;
        }
        let Some(id) = m.id.as_ref() else {
            return false;
        };
        if self.failed.as_ref() == Some(id) {
            return false;
        }
        let target = m.position + self.latency;
        if state.list.current.as_ref().and_then(track).as_ref() != Some(id)
            || state.playback.is_none()
        {
            let item = state.session_item(id);
            state.edit(true, |l| l.play_now(item));
            state.resume_ms = target;
            state.start();
            state.deferred_render = true;
        } else if let Some(snapshot) = &state.snapshot {
            let phase = snapshot.phase.clone();
            if phase == PlaybackPhase::Paused {
                state.command(PlaybackCommand::Resume);
            }
            if matches!(phase, PlaybackPhase::Playing | PlaybackPhase::Paused)
                && state.position_ms().abs_diff(target) > 350
                && (self.last_correction == 0 || now.saturating_sub(self.last_correction) > 4500)
                && state.seek_pending.is_none()
            {
                self.last_correction = now;
                state.seek_to(target);
            }
        }
        false
    }
    fn paint(&self, state: &State, ui: &Studio) {
        ui.set_session_active(true);
        ui.set_session_host(self.id == self.board.host);
        ui.set_session_relay(self.id == 0);
        ui.set_session_shared(self.board.shared);
        let status = if self.id != 0 && self.server.is_none() {
            "Looking for the session on your network…"
        } else if self.id != 0 && self.elapsed().saturating_sub(self.last_seen) > 6000 {
            "Reconnecting…"
        } else if self.failed.is_some() {
            "Track unavailable here. Waiting for the next song."
        } else if self.locked {
            "Room locked after removal. New listeners cannot join."
        } else if self.board.music.id.is_none() {
            "Waiting for the host to play a catalogue song."
        } else if self.id == 0 {
            "Keep this player open. It coordinates the session."
        } else {
            "Following the session • Leave to restore your queue."
        };
        if ui.get_session_status().as_str() != status {
            ui.set_session_status(status.into());
        }
        if !ui.get_sessions_open() {
            return;
        }
        let label = |id: &str| {
            let item = state.session_item(id);
            if item.title == "YouTube recording" {
                id.to_string()
            } else {
                item.title
            }
        };
        let now = self
            .board
            .music
            .id
            .as_deref()
            .map(label)
            .unwrap_or_else(|| "No shared track".into());
        let queue = self
            .board
            .music
            .queue
            .iter()
            .map(|id| label(id))
            .collect::<Vec<_>>()
            .join("   •   ");
        let people = self
            .board
            .people
            .iter()
            .map(|(id, n)| {
                format!(
                    "{}{}{}",
                    nickname(n),
                    if *id == self.id { " (you)" } else { "" },
                    if *id == self.board.host {
                        " • Host"
                    } else if *id == 0 {
                        " • Relay"
                    } else {
                        ""
                    }
                )
            })
            .collect::<Vec<_>>();
        ui.set_session_now(now.into());
        ui.set_session_queue(queue.into());
        ui.set_session_members(slint::ModelRc::new(slint::VecModel::from(
            people
                .into_iter()
                .map(slint::SharedString::from)
                .collect::<Vec<_>>(),
        )));
        ui.set_session_me(
            self.board
                .people
                .iter()
                .position(|(id, _)| *id == self.id)
                .map_or(-1, |n| n as i32),
        );
    }
}

#[derive(Default)]
pub(super) struct Sessions(Option<Room>);
impl Sessions {
    pub(super) fn following(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|r| r.id != 0 && r.server.is_some())
    }
    fn forward(&mut self, request: Request) -> bool {
        let Some(room) = self.0.as_mut().filter(|r| r.id != 0 && r.server.is_some()) else {
            return false;
        };
        if permitted(&request, room.id == room.board.host, room.board.shared) {
            room.post(request)
        }
        true
    }
    pub(super) fn toggle(&mut self) -> bool {
        self.forward(Request::Toggle)
    }
    pub(super) fn next(&mut self) -> bool {
        self.forward(Request::Next)
    }
    pub(super) fn seek(&mut self, ms: u64) -> bool {
        self.forward(Request::Seek(ms))
    }
    pub(super) fn queue(&mut self, item: &Item) -> bool {
        track(item).is_some_and(|id| self.forward(Request::Add(id)))
    }
}
impl State {
    fn session_item(&self, id: &str) -> Item {
        let entry = Entry::External(id.to_owned());
        self.list
            .current
            .iter()
            .chain(&self.list.upcoming)
            .chain(&self.likes)
            .chain(self.known.iter().map(|r| &r.item))
            .find(|i| i.entry == entry)
            .cloned()
            .unwrap_or_else(|| entry.into())
    }
    fn leave_room(&mut self, ui: &Studio, mut room: Room, status: &str) {
        room.close();
        if let Some((list, pos)) = room.previous.take() {
            self.playback.take();
            self.snapshot = None;
            self.list = list;
            self.resume_ms = pos;
            self.seek_pending = None;
            self.deferred_render = true;
        }
        ui.set_session_active(false);
        ui.set_session_code("".into());
        ui.set_session_status(status.into());
        ui.set_session_members(Default::default());
        ui.set_session_now("".into());
        ui.set_session_queue("".into());
    }
    pub(super) fn session_action(&mut self, ui: &Studio, action: i32) {
        if self.fixture {
            return;
        }
        if action == 0 || action == 1 {
            if self.downloads.offline {
                ui.set_session_status("Switch off Offline Mode to join a session.".into());
                return;
            }
            if self.sessions.0.is_some() {
                return;
            }
            let code = if action == 0 {
                create_code().unwrap_or_default()
            } else {
                ui.get_session_code().to_string()
            };
            match Room::new(action == 0, &code, ui.get_session_name().as_str()) {
                Ok(mut room) => {
                    ui.set_session_code(code.into());
                    if room.id == 0 {
                        room.broadcast(self, room.elapsed());
                    }
                    room.paint(self, ui);
                    self.sessions.0 = Some(room);
                }
                Err(e) => ui.set_session_status(e.into()),
            }
            return;
        }
        let Some(mut room) = self.sessions.0.take() else {
            return;
        };
        if action == 2 {
            self.leave_room(ui, room, "You left the session.");
            return;
        }
        let req = match action {
            3 => Some(Request::Allow),
            4 => Some(Request::End),
            10..=17 | 20..=27 => room
                .board
                .people
                .get((action % 10) as usize)
                .map(|(id, _)| {
                    if action >= 20 {
                        Request::Remove(*id)
                    } else {
                        Request::Give(*id)
                    }
                }),
            _ => None,
        };
        if let Some(req) = req
            && room.id == room.board.host
        {
            room.post(req)
        }
        self.sessions.0 = Some(room);
        self.poll_sessions(ui);
    }
    pub(super) fn poll_sessions(&mut self, ui: &Studio) {
        let Some(mut room) = self.sessions.0.take() else {
            return;
        };
        let now = room.elapsed();
        if self.downloads.offline
            || now > LIMIT
            || (room.id != 0 && now.saturating_sub(room.last_seen) > 20_000)
        {
            self.leave_room(
                ui,
                room,
                "Session expired or unavailable. Check the code and your Wi-Fi.",
            );
            return;
        }
        let mut changed = false;
        let mut bytes = [0; 1401];
        for _ in 0..16 {
            let Ok((size, source)) = room.socket.recv_from(&mut bytes) else {
                break;
            };
            if !private(source) {
                continue;
            }
            let Some(packet) = open(&room.cipher, &bytes[..size]) else {
                continue;
            };
            let ended = if room.id == 0 {
                room.host_packet(self, now, source, packet)
            } else {
                room.follow(self, now, source, packet)
            };
            if ended {
                self.leave_room(ui, room, "This session has ended.");
                return;
            }
            changed = true;
        }
        if room.id == 0 {
            if let Some(req) = room.pending.pop_front()
                && room.update_host(self, req)
            {
                self.leave_room(ui, room, "Session ended.");
                return;
            }
            let version = room.version;
            room.broadcast(self, now);
            changed |= version != room.version;
        } else {
            changed |= now >= room.send_at;
            room.heartbeat(now);
        }
        if changed {
            room.paint(self, ui);
        }
        self.sessions.0 = Some(room);
    }
}

// Loopback only. Never advertise fixture sessions on the user's network.
pub(super) fn probe() -> Option<()> {
    let code = create_code()?;
    let a = Room::new(false, &code, "Sender").ok()?;
    let b = Room::new(false, &code, "Receiver").ok()?;
    let dest = SocketAddr::from((Ipv4Addr::LOCALHOST, b.socket.local_addr().ok()?.port()));
    b.socket.set_nonblocking(false).ok()?;
    b.socket
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .ok()?;
    let mut buf = [0; 1401];
    for n in 1..=8 {
        let packet = Packet::Sync {
            recipient: b.id,
            version: n,
            ack: n,
            stamp: a.elapsed(),
            board: Board::default(),
        };
        a.socket.send_to(&seal(&a.cipher, &packet)?, dest).ok()?;
        let (size, src) = b.socket.recv_from(&mut buf).ok()?;
        if !src.ip().is_loopback() || open(&b.cipher, &buf[..size])? != packet {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(125));
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_packets_reject_damage_and_wrong_invitation() {
        let code = create_code().unwrap();
        let cipher = secret(&code).unwrap();
        let packet = Packet::Sync {
            recipient: 3,
            version: 1,
            ack: 0,
            stamp: 0,
            board: Board::default(),
        };
        let mut data = seal(&cipher, &packet).unwrap();
        assert_eq!(open(&cipher, &data), Some(packet));
        assert!(open(&secret(&create_code().unwrap()).unwrap(), &data).is_none());
        data[26] ^= 1;
        assert!(open(&cipher, &data).is_none());
        assert!(open(&cipher, &[0; 8]).is_none());
        assert!(secret("short").is_none());
    }
    #[test]
    fn encrypted_loopback_never_transfers_files_or_streams() {
        let code = create_code().unwrap();
        let a = Room::new(false, &code, "Host").unwrap();
        let b = Room::new(false, &code, "Guest").unwrap();
        let target = SocketAddr::from((Ipv4Addr::LOCALHOST, b.socket.local_addr().unwrap().port()));
        let source = Item::from(Entry::Http("https://example.com/track".into()));
        assert!(track(&source).is_none());
        let packet = || Packet::Send {
            sender: a.id,
            name: a.name.clone(),
            serial: 1,
            stamp: 2,
            request: Request::Add("AAAAAAAAAAA".into()),
        };
        b.socket.set_nonblocking(false).unwrap();
        b.socket
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        a.send(target, packet());
        let mut data = [0; 1401];
        let (size, addr) = b.socket.recv_from(&mut data).unwrap();
        assert!(private(addr));
        assert_eq!(open(&b.cipher, &data[..size]), Some(packet()));
    }
    #[test]
    fn guest_permissions_and_replay() {
        assert!(!permitted(&Request::End, false, true));
        assert!(!permitted(&Request::Next, false, false));
        assert!(permitted(&Request::Seek(42), false, true));
        assert!(!permitted(
            &Request::Add("file:///private".into()),
            true,
            true
        ));
        let mut state = State::new(vec![], true);
        let mut room = Room::new(false, &create_code().unwrap(), "Host").unwrap();
        let source = SocketAddr::from((Ipv4Addr::LOCALHOST, 40000));
        let send = |serial, stamp, request| Packet::Send {
            sender: 2,
            name: "Guest".into(),
            serial,
            stamp,
            request,
        };
        room.host_packet(&mut state, 1, source, send(0, 1, Request::Ping));
        room.host_packet(&mut state, 501, source, send(1, 501, Request::Allow));
        assert!(!room.board.shared);
        room.host_packet(
            &mut state,
            1001,
            source,
            send(2, 1001, Request::Add("AAAAAAAAAAA".into())),
        );
        assert_eq!(state.list.upcoming.len(), 1);
        state.list.upcoming.clear();
        room.host_packet(
            &mut state,
            1401,
            source,
            send(2, 1401, Request::Add("AAAAAAAAAAA".into())),
        );
        assert!(state.list.upcoming.is_empty());
    }
}
