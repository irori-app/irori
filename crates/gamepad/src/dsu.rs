//! Built-in Cemuhook DSU (`127.0.0.1:<port>`) UDP motion server.
//!
//! Binds strictly to IPv4 loopback (`127.0.0.1`), runs completely idle (0% CPU)
//! until a local emulator sends a DSU request, and opens Linux `evdev` IMU
//! descriptors (`INPUT_PROP_ACCELEROMETER`) only while at least one client
//! holds an unexpired 5-second subscription.

pub mod external;
pub mod imu_linux;
pub mod protocol;

pub use external::{ExternalImuHandle, has_active_subscribers, register_external_imu};

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use parking_lot::RwLock;

use self::imu_linux::probe_imu_devices;
use self::protocol::{
    ClientRequest, ImuSample, MAX_SLOTS, SlotInfo, SubscriptionTracker, decode_request,
    encode_pad_data_response, encode_port_info_response, encode_version_response,
};

/// Live status snapshot of the built-in DSU motion server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DsuStatus {
    pub running: bool,
    pub port: u16,
    pub imu_slots: usize,
    pub slot_names: Vec<String>,
    pub error: Option<String>,
}

/// Running loopback-only DSU UDP server. Dropping stops the thread cleanly and
/// closes the UDP socket and any open IMU event descriptors.
pub struct DsuServer {
    local_addr: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    #[cfg(target_os = "linux")]
    stop_pipe: Option<std::os::fd::OwnedFd>,
    status: Arc<RwLock<DsuStatus>>,
    thread: Option<JoinHandle<()>>,
}

impl DsuServer {
    /// Bind strictly to `127.0.0.1:<port>` (`port == 0` picks an ephemeral port
    /// for loopback tests) and start the event-driven DSU worker thread.
    pub fn start(port: u16) -> std::io::Result<Self> {
        let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
        let socket = UdpSocket::bind(bind_addr)?;
        let local_addr = socket.local_addr()?;
        let initial_devices = probe_imu_devices();
        let initial_external = external::snapshot_external_slots();
        let mut initial_names: Vec<String> = initial_devices
            .iter()
            .map(|d| d.info.name.clone())
            .collect();
        initial_names.extend(initial_external.iter().map(|s| s.name.clone()));
        initial_names.truncate(MAX_SLOTS);
        let status = Arc::new(RwLock::new(DsuStatus {
            running: true,
            port: local_addr.port(),
            imu_slots: initial_names.len(),
            slot_names: initial_names,
            error: None,
        }));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let status_c = Arc::clone(&status);
        let stop_c = Arc::clone(&stop_flag);

        #[cfg(target_os = "linux")]
        let (stop_read, stop_pipe, ext_read) = {
            let Some((r, w)) = imu_linux::pipe_nonblock() else {
                return Err(std::io::Error::other("failed to create DSU stop pipe"));
            };
            let Some((er, ew)) = imu_linux::pipe_nonblock() else {
                return Err(std::io::Error::other("failed to create DSU wake pipe"));
            };
            let ew = Arc::new(ew);
            external::set_waker(Some(Arc::new(move || {
                imu_linux::write_wake_byte(&ew);
            })));
            (r, Some(w), er)
        };

        #[cfg(not(target_os = "linux"))]
        {
            let wake_addr = local_addr;
            let wake_sock =
                UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)))?;
            external::set_waker(Some(Arc::new(move || {
                if let Err(err) = wake_sock.send_to(&[0u8], wake_addr) {
                    tracing::debug!(?err, "sending DSU external IMU wakeup");
                }
            })));
        }

        let handle = std::thread::Builder::new()
            .name("irori-dsu-server".into())
            .spawn(move || {
                #[cfg(target_os = "linux")]
                linux_loop::run(
                    socket,
                    stop_read,
                    ext_read,
                    stop_c,
                    status_c,
                    initial_devices,
                );
                #[cfg(not(target_os = "linux"))]
                non_linux_loop::run(socket, stop_c, status_c, initial_devices);
            })?;

        Ok(Self {
            local_addr,
            stop_flag,
            #[cfg(target_os = "linux")]
            stop_pipe,
            status,
            thread: Some(handle),
        })
    }

    /// Actual bound loopback address (`127.0.0.1:<port>`).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Latest server status snapshot (running flag, bound port, detected IMU slots).
    pub fn status(&self) -> DsuStatus {
        self.status.read().clone()
    }
}

impl Drop for DsuServer {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        external::set_waker(None);
        external::set_active_subscribers(false);
        #[cfg(target_os = "linux")]
        drop(self.stop_pipe.take());
        #[cfg(not(target_os = "linux"))]
        if let Ok(wake) = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)))
            && let Err(err) = wake.send_to(&[], self.local_addr)
        {
            tracing::debug!(?err, "sending DSU shutdown wakeup datagram");
        }
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            tracing::warn!("DSU motion server thread panicked during shutdown");
        }
        let mut st = self.status.write();
        st.running = false;
    }
}

fn update_status(
    status: &RwLock<DsuStatus>,
    devices: &[imu_linux::ImuDeviceDesc],
    external_slots: &[SlotInfo],
) {
    let mut names: Vec<String> = devices.iter().map(|d| d.info.name.clone()).collect();
    names.extend(external_slots.iter().map(|s| s.name.clone()));
    names.truncate(MAX_SLOTS);
    let mut st = status.write();
    st.imu_slots = names.len();
    st.slot_names = names;
}

fn build_combined_slots(
    devices: &[imu_linux::ImuDeviceDesc],
    external_slots: &[SlotInfo],
) -> [SlotInfo; MAX_SLOTS] {
    let evdev_infos: Vec<SlotInfo> = devices.iter().map(|d| d.info.clone()).collect();
    external::merge_slots(&evdev_infos, external_slots)
}

fn send_udp(socket: &UdpSocket, packet: &[u8], peer: SocketAddr) {
    if let Err(err) = socket.send_to(packet, peer) {
        tracing::debug!(%peer, %err, "sending DSU UDP response");
    }
}

fn handle_datagram(
    socket: &UdpSocket,
    server_id: u32,
    buf: &[u8],
    peer: SocketAddr,
    slots: &[SlotInfo; MAX_SLOTS],
    subs: &mut SubscriptionTracker,
    now: Instant,
) -> bool {
    let Some(req) = decode_request(buf) else {
        return false;
    };
    match req {
        ClientRequest::Version { .. } => {
            let pkt = encode_version_response(server_id);
            send_udp(socket, &pkt, peer);
            false
        }
        ClientRequest::PortInfo { slots: asked, .. } => {
            for slot_ix in asked {
                if let Some(info) = slots.get(usize::from(slot_ix)) {
                    let pkt = encode_port_info_response(server_id, info);
                    send_udp(socket, &pkt, peer);
                }
            }
            false
        }
        ClientRequest::PadData {
            flags, slot, mac, ..
        } => {
            let was_empty = subs.is_empty();
            subs.subscribe(peer, flags, slot, mac, now);
            // Send an immediate baseline sample so emulators confirm the slot right away.
            for info in slots {
                if info.state == protocol::SlotState::Connected
                    && (flags == 0
                        || ((flags & 0x01) != 0 && info.slot == slot)
                        || ((flags & 0x02) != 0 && info.mac == mac))
                {
                    let pkt = encode_pad_data_response(server_id, info, 0, &ImuSample::default());
                    send_udp(socket, &pkt, peer);
                }
            }
            was_empty
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_loop {
    use std::net::UdpSocket;
    use std::os::fd::{AsRawFd as _, OwnedFd};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use parking_lot::RwLock;

    use super::external;
    use super::imu_linux::{ImuDeviceDesc, OpenImuDevice, drain_pipe, probe_imu_devices};
    use super::protocol::{SubscriptionTracker, encode_pad_data_response};
    use super::{DsuStatus, build_combined_slots, handle_datagram, send_udp, update_status};

    /// Minimum interval between `evdev` re-probes triggered by incoming DSU
    /// client renewals so hot-plugged controllers are picked up without polling.
    const REPROBE_INTERVAL: Duration = Duration::from_secs(2);

    fn reconcile_open_imus(open_imus: &mut Vec<OpenImuDevice>, descs: &[ImuDeviceDesc]) {
        // Drop devices that are no longer present and keep existing open FDs alive.
        open_imus.retain(|open| descs.iter().any(|d| d.path == open.desc.path));
        for desc in descs {
            if let Some(existing) = open_imus.iter_mut().find(|o| o.desc.path == desc.path) {
                existing.desc = desc.clone();
            } else if let Some(opened) = OpenImuDevice::open(desc.clone()) {
                open_imus.push(opened);
            }
        }
    }

    pub(super) fn run(
        socket: UdpSocket,
        stop_read: OwnedFd,
        ext_read: OwnedFd,
        stop_flag: Arc<AtomicBool>,
        status: Arc<RwLock<DsuStatus>>,
        mut cached_descs: Vec<ImuDeviceDesc>,
    ) {
        if let Err(err) = socket.set_nonblocking(true) {
            tracing::warn!("setting DSU socket nonblocking: {err}");
            return;
        }
        let server_id: u32 = 0x4952_4F52; // "IROR"
        let started = Instant::now();
        let mut last_probe = started;
        let mut ext_slots = external::snapshot_external_slots();
        let mut slots = build_combined_slots(&cached_descs, &ext_slots);
        let mut subs = SubscriptionTracker::default();
        let mut open_imus: Vec<OpenImuDevice> = Vec::new();
        let mut udp_buf = [0u8; 512];

        while !stop_flag.load(Ordering::Acquire) {
            let mut fds: Vec<libc::pollfd> = Vec::with_capacity(3 + open_imus.len());
            fds.push(libc::pollfd {
                fd: stop_read.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            fds.push(libc::pollfd {
                fd: socket.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            fds.push(libc::pollfd {
                fd: ext_read.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            for imu in &open_imus {
                fds.push(libc::pollfd {
                    fd: imu.fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                });
            }
            let timeout = subs.next_expiry().map_or(-1, |exp| {
                let ms = exp.saturating_duration_since(Instant::now()).as_millis();
                libc::c_int::try_from(ms.max(1)).unwrap_or(libc::c_int::MAX)
            });
            let ready = super::poll_fds(&mut fds, timeout);
            if ready < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                tracing::warn!("DSU motion server poll error: {err}");
                break;
            }
            if fds[0].revents != 0 {
                break;
            }
            let now = Instant::now();
            let mut imus_reconciled = false;
            if fds[2].revents != 0 {
                drain_pipe(&ext_read);
                ext_slots = external::snapshot_external_slots();
                slots = build_combined_slots(&cached_descs, &ext_slots);
                update_status(&status, &cached_descs, &ext_slots);
            }
            if fds[1].revents != 0 {
                loop {
                    match socket.recv_from(&mut udp_buf) {
                        Ok((n, peer)) => {
                            let should_reprobe = subs.is_empty()
                                || now.saturating_duration_since(last_probe) >= REPROBE_INTERVAL;
                            if should_reprobe {
                                last_probe = now;
                                cached_descs = probe_imu_devices();
                                ext_slots = external::snapshot_external_slots();
                                slots = build_combined_slots(&cached_descs, &ext_slots);
                                update_status(&status, &cached_descs, &ext_slots);
                            }
                            let newly_active = handle_datagram(
                                &socket,
                                server_id,
                                &udp_buf[..n],
                                peer,
                                &slots,
                                &mut subs,
                                now,
                            );
                            external::set_active_subscribers(!subs.is_empty());
                            if !subs.is_empty() && (newly_active || should_reprobe) {
                                reconcile_open_imus(&mut open_imus, &cached_descs);
                                imus_reconciled = true;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(err) => {
                            tracing::debug!("DSU UDP recv error: {err}");
                            break;
                        }
                    }
                }
            }
            if !subs.prune_expired(now) {
                // Zero active subscribers: close all IMU descriptors so idle CPU stays 0%.
                external::set_active_subscribers(false);
                open_imus.clear();
                continue;
            }
            external::set_active_subscribers(true);
            for (info, pkt_num, sample) in
                external::take_pending_external_samples(cached_descs.len())
            {
                let pkt = encode_pad_data_response(server_id, &info, pkt_num, &sample);
                for peer in subs.matching_clients(info.slot, info.mac, now) {
                    send_udp(&socket, &pkt, peer);
                }
            }
            if imus_reconciled {
                // `open_imus` was mutated after `fds` was constructed for this `poll()` call;
                // skip stale pre-reconcile indices and rebuild `fds` on the next iteration.
                continue;
            }
            let elapsed_us = started.elapsed().as_micros() as u64;
            let mut gone = Vec::new();
            for (ix, entry) in fds.iter().enumerate().skip(3) {
                if entry.revents == 0 {
                    continue;
                }
                let imu_ix = ix - 3;
                if entry.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                    gone.push(imu_ix);
                    continue;
                }
                if let Some(imu) = open_imus.get_mut(imu_ix)
                    && let Some(sample) = imu.read_sample(elapsed_us)
                {
                    imu.packet_num = imu.packet_num.wrapping_add(1);
                    let pkt = encode_pad_data_response(
                        server_id,
                        &imu.desc.info,
                        imu.packet_num,
                        &sample,
                    );
                    for peer in subs.matching_clients(imu.desc.info.slot, imu.desc.info.mac, now) {
                        send_udp(&socket, &pkt, peer);
                    }
                }
            }
            if !gone.is_empty() {
                for ix in gone.into_iter().rev() {
                    let removed = open_imus.remove(ix);
                    cached_descs.retain(|d| d.path != removed.desc.path);
                }
                slots = build_combined_slots(&cached_descs, &ext_slots);
                update_status(&status, &cached_descs, &ext_slots);
                last_probe = now;
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn poll_fds(fds: &mut [libc::pollfd], timeout: libc::c_int) -> libc::c_int {
    imu_linux::poll_slice(fds, timeout)
}

#[cfg(not(target_os = "linux"))]
mod non_linux_loop {
    use std::net::UdpSocket;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use parking_lot::RwLock;

    use super::external;
    use super::imu_linux::ImuDeviceDesc;
    use super::protocol::{SubscriptionTracker, encode_pad_data_response};
    use super::{DsuStatus, build_combined_slots, handle_datagram, send_udp, update_status};

    pub(super) fn run(
        socket: UdpSocket,
        stop_flag: Arc<AtomicBool>,
        status: Arc<RwLock<DsuStatus>>,
        descs: Vec<ImuDeviceDesc>,
    ) {
        let server_id: u32 = 0x4952_4F52;
        let mut ext_slots = external::snapshot_external_slots();
        let mut slots = build_combined_slots(&descs, &ext_slots);
        let mut subs = SubscriptionTracker::default();
        let mut buf = [0u8; 512];
        while !stop_flag.load(Ordering::Acquire) {
            match socket.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    if stop_flag.load(Ordering::Acquire) || n == 0 {
                        break;
                    }
                    let now = Instant::now();
                    ext_slots = external::snapshot_external_slots();
                    slots = build_combined_slots(&descs, &ext_slots);
                    update_status(&status, &descs, &ext_slots);
                    if n == 1 && buf[0] == 0 {
                        // Internal wakeup from external IMU slot registration or sample publish.
                        if subs.prune_expired(now) {
                            external::set_active_subscribers(true);
                            for (info, pkt_num, sample) in
                                external::take_pending_external_samples(descs.len())
                            {
                                let pkt =
                                    encode_pad_data_response(server_id, &info, pkt_num, &sample);
                                for sub_peer in subs.matching_clients(info.slot, info.mac, now) {
                                    send_udp(&socket, &pkt, sub_peer);
                                }
                            }
                        } else {
                            external::set_active_subscribers(false);
                        }
                        continue;
                    }
                    subs.prune_expired(now);
                    handle_datagram(&socket, server_id, &buf[..n], peer, &slots, &mut subs, now);
                    external::set_active_subscribers(!subs.is_empty());
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests;
