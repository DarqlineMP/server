//! Hands datagrams to the game socket. On Linux `sendmmsg` takes up to `BATCH` of them per call: under virtualization
//! the network card is notified once per call instead of once per datagram. Elsewhere each datagram is one `send_to`.
//! A send never blocks: on Linux the socket blocks its reader and each send asks not to wait; on Windows, which has no
//! such flag, the socket is nonblocking and its reader waits with `wait_readable`. A full send buffer drops a voice copy;
//! a game packet may wait for room a bounded time (`send_all_waiting`).

use std::net::{SocketAddr, UdpSocket};
use std::time::Duration;

/// Sends every `(bytes, to)` of `out` in order and calls `sent` with the index of each one the socket took. A datagram
/// the socket refuses is dropped, as UDP would drop it on the way; the rest still go.
#[cfg(target_os = "linux")]
pub fn send_all(socket: &UdpSocket, out: &[(&[u8], SocketAddr)], mut sent: impl FnMut(usize)) {
    use std::os::fd::AsRawFd;

    const BATCH: usize = 64;
    let fd = socket.as_raw_fd();
    let mut at = 0;
    while at < out.len() {
        let chunk = &out[at..out.len().min(at + BATCH)];
        let mut names: Vec<(libc::sockaddr_storage, libc::socklen_t)> =
            chunk.iter().map(|&(_, to)| sockaddr(to)).collect();
        let mut iovs: Vec<libc::iovec> = chunk
            .iter()
            .map(|&(bytes, _)| libc::iovec {
                iov_base: bytes.as_ptr() as *mut libc::c_void,
                iov_len: bytes.len(),
            })
            .collect();
        // Built after `names` and `iovs` stop moving: each header points into them.
        let mut msgs: Vec<libc::mmsghdr> = names
            .iter_mut()
            .zip(iovs.iter_mut())
            .map(|((name, len), iov)| {
                // SAFETY: an all-zero msghdr is valid (no name, no data, no control).
                let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
                hdr.msg_name = (name as *mut libc::sockaddr_storage).cast();
                hdr.msg_namelen = *len;
                hdr.msg_iov = iov;
                hdr.msg_iovlen = 1;
                libc::mmsghdr {
                    msg_hdr: hdr,
                    msg_len: 0,
                }
            })
            .collect();
        // SAFETY: `msgs` holds `msgs.len()` headers whose names and buffers (`names`, `iovs` and the borrowed `out`) live
        // until the call returns; the kernel writes only `msg_len`.
        let n = unsafe { libc::sendmmsg(fd, msgs.as_mut_ptr(), msgs.len() as libc::c_uint, libc::MSG_DONTWAIT) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            at += 1; // the first datagram of the batch failed: drop it and go on with the next
            continue;
        }
        let n = n as usize;
        for i in 0..n {
            sent(at + i);
        }
        // A short count means the datagram after the last one sent failed; it goes in the next call and fails alone.
        at += n.max(1);
    }
}

/// Whether the socket's send buffer is half full or more: the voice relay leaves the rest of it to the game packets.
#[cfg(target_os = "linux")]
pub fn send_buffer_half_full(socket: &UdpSocket) -> bool {
    use std::os::fd::AsRawFd;

    let fd = socket.as_raw_fd();
    let mut queued: libc::c_int = 0;
    // SAFETY: SIOCOUTQ (TIOCOUTQ on a socket) writes one int, the bytes the send queue holds, to `queued`.
    if unsafe { libc::ioctl(fd, libc::TIOCOUTQ, &mut queued) } != 0 {
        return false;
    }
    let mut size: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: SO_SNDBUF writes one int to `size`, whose length `len` gives; the kernel counts both in the same units.
    let got = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_SNDBUF,
            (&mut size as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    got == 0 && queued >= size / 2
}

/// Never: elsewhere the send queue cannot be measured, and the relay stops at the first copy the socket refuses.
#[cfg(not(target_os = "linux"))]
pub fn send_buffer_half_full(_socket: &UdpSocket) -> bool {
    false
}

/// Makes the socket's sends never wait where no send can ask for it: on Windows the socket becomes nonblocking, and
/// its reader then waits with `wait_readable`.
pub fn never_wait(socket: &UdpSocket) -> std::io::Result<()> {
    #[cfg(windows)]
    socket.set_nonblocking(true)?;
    #[cfg(not(windows))]
    let _ = socket;
    Ok(())
}

/// Waits at most `timeout` for a datagram to read on a socket `never_wait` made nonblocking; true when one may be
/// there. Elsewhere the socket's read timeout waits, so this returns at once.
pub fn wait_readable(socket: &UdpSocket, timeout: Duration) -> bool {
    #[cfg(windows)]
    {
        poll(socket, windows_sys::Win32::Networking::WinSock::POLLRDNORM, timeout)
    }
    #[cfg(not(windows))]
    {
        let _ = (socket, timeout);
        true
    }
}

// Waits at most `timeout` for room to send a datagram; false when none came. Elsewhere a send that cannot go is not
// waited for.
#[cfg(not(target_os = "linux"))]
fn wait_writable(socket: &UdpSocket, timeout: Duration) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Networking::WinSock::POLLWRNORM;

        let start = std::time::Instant::now();
        if poll(socket, POLLWRNORM, timeout) {
            return true;
        }
        // The part under a millisecond, which WSAPoll cannot wait for: the socket is asked again until it is spent.
        while start.elapsed() < timeout {
            if poll(socket, POLLWRNORM, Duration::ZERO) {
                return true;
            }
            std::thread::yield_now();
        }
        false
    }
    #[cfg(not(windows))]
    {
        let _ = (socket, timeout);
        false
    }
}

// WSAPoll for `events` on the socket, at most `timeout` cut to whole milliseconds: never longer than asked.
#[cfg(windows)]
fn poll(socket: &UdpSocket, events: i16, timeout: Duration) -> bool {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAPOLLFD, WSAPoll};

    let mut fd = WSAPOLLFD {
        fd: socket.as_raw_socket() as usize,
        events,
        revents: 0,
    };
    let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: one valid WSAPOLLFD, which the call writes `revents` of.
    unsafe { WSAPoll(&mut fd, 1, ms) > 0 }
}

#[cfg(target_os = "linux")]
fn sockaddr(to: SocketAddr) -> (libc::sockaddr_storage, libc::socklen_t) {
    // SAFETY: an all-zero sockaddr_storage is a valid value of every address family's layout.
    let mut storage: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let len = match to {
        SocketAddr::V4(v4) => {
            let sin = libc::sockaddr_in {
                sin_family: libc::AF_INET as libc::sa_family_t,
                sin_port: v4.port().to_be(),
                sin_addr: libc::in_addr {
                    s_addr: u32::from_ne_bytes(v4.ip().octets()),
                },
                sin_zero: [0; 8],
            };
            // SAFETY: sockaddr_storage is larger than and aligned for sockaddr_in.
            unsafe { std::ptr::write((&mut storage as *mut libc::sockaddr_storage).cast(), sin) };
            std::mem::size_of::<libc::sockaddr_in>()
        }
        SocketAddr::V6(v6) => {
            let sin6 = libc::sockaddr_in6 {
                sin6_family: libc::AF_INET6 as libc::sa_family_t,
                sin6_port: v6.port().to_be(),
                sin6_flowinfo: v6.flowinfo(),
                sin6_addr: libc::in6_addr {
                    s6_addr: v6.ip().octets(),
                },
                sin6_scope_id: v6.scope_id(),
            };
            // SAFETY: sockaddr_storage is larger than and aligned for sockaddr_in6.
            unsafe { std::ptr::write((&mut storage as *mut libc::sockaddr_storage).cast(), sin6) };
            std::mem::size_of::<libc::sockaddr_in6>()
        }
    };
    (storage, len as libc::socklen_t)
}

#[cfg(not(target_os = "linux"))]
pub fn send_all(socket: &UdpSocket, out: &[(&[u8], SocketAddr)], sent: impl FnMut(usize)) {
    send_all_waiting(socket, out, Duration::ZERO, || {}, sent);
}

/// Sends like `send_all`, for game packets. Where a full send buffer refuses them (Windows), a datagram without room
/// waits for it, `wait` at most for all of `out` together from the first refusal, and `refused` hears of each refusal
/// as it happens, so voice yields the socket meanwhile. On Linux nothing waits, since voice leaves half of the send
/// buffer to these, and `refused` is not called: `sent` tells the datagrams dropped.
pub fn send_all_waiting(
    socket: &UdpSocket,
    out: &[(&[u8], SocketAddr)],
    wait: Duration,
    refused: impl FnMut(),
    sent: impl FnMut(usize),
) {
    #[cfg(target_os = "linux")]
    {
        let _ = (wait, refused);
        send_all(socket, out, sent);
    }
    #[cfg(not(target_os = "linux"))]
    send_in_order(
        out,
        wait,
        |bytes, to| socket.send_to(bytes, to).map(|_| ()),
        |left| wait_writable(socket, left),
        refused,
        sent,
    );
}

// The order and the waiting of `send_all_waiting`, apart from the socket.
#[cfg(not(target_os = "linux"))]
fn send_in_order(
    out: &[(&[u8], SocketAddr)],
    wait: Duration,
    mut send: impl FnMut(&[u8], SocketAddr) -> std::io::Result<()>,
    mut writable: impl FnMut(Duration) -> bool,
    mut refused: impl FnMut(),
    mut sent: impl FnMut(usize),
) {
    // The wait begins with the first refusal: the time the sends that went took is no wait.
    let mut deadline = None;
    for (i, &(bytes, to)) in out.iter().enumerate() {
        loop {
            match send(bytes, to) {
                Ok(()) => {
                    sent(i);
                    break;
                }
                Err(e) => {
                    refused();
                    if e.kind() != std::io::ErrorKind::WouldBlock {
                        break;
                    }
                    let now = std::time::Instant::now();
                    let end = *deadline.get_or_insert(now + wait);
                    // Past the wait the datagram is dropped, as a full link would drop it; the rest still try.
                    let left = end.saturating_duration_since(now);
                    if left.is_zero() || !writable(left) || std::time::Instant::now() >= end {
                        break;
                    }
                }
            }
        }
    }
}

/// Sends one datagram; false when the socket did not take it.
#[cfg(target_os = "linux")]
pub fn send_one(socket: &UdpSocket, bytes: &[u8], to: SocketAddr) -> bool {
    use std::os::fd::AsRawFd;

    let (name, len) = sockaddr(to);
    // SAFETY: `bytes` and `name` live until the call returns; the kernel only reads them.
    let n = unsafe {
        libc::sendto(
            socket.as_raw_fd(),
            bytes.as_ptr().cast(),
            bytes.len(),
            libc::MSG_DONTWAIT,
            (&name as *const libc::sockaddr_storage).cast(),
            len,
        )
    };
    n >= 0
}

/// Sends one datagram; false when the socket did not take it.
#[cfg(not(target_os = "linux"))]
pub fn send_one(socket: &UdpSocket, bytes: &[u8], to: SocketAddr) -> bool {
    socket.send_to(bytes, to).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn every_datagram_arrives_in_order_past_one_batch() {
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").unwrap();
        b.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let to = b.local_addr().unwrap();
        let payloads: Vec<Vec<u8>> = (0..150u16)
            .map(|i| i.to_le_bytes().repeat(1 + usize::from(i % 7)))
            .collect();
        let out: Vec<(&[u8], SocketAddr)> = payloads.iter().map(|p| (p.as_slice(), to)).collect();
        let mut sent = Vec::new();
        send_all(&a, &out, |i| sent.push(i));
        assert_eq!(sent, (0..150).collect::<Vec<_>>());
        let mut buf = [0u8; 64];
        for want in &payloads {
            let (n, from) = b.recv_from(&mut buf).unwrap();
            assert_eq!((&buf[..n], from), (want.as_slice(), a.local_addr().unwrap()));
        }
    }

    #[test]
    fn a_refused_datagram_is_dropped_and_the_rest_go() {
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").unwrap();
        b.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let to = b.local_addr().unwrap();
        // An IPv4 socket cannot send to an IPv6 address.
        let v6: SocketAddr = "[::1]:9".parse().unwrap();
        let out: [(&[u8], SocketAddr); 3] = [(b"one", to), (b"two", v6), (b"three", to)];
        let mut sent = Vec::new();
        send_all(&a, &out, |i| sent.push(i));
        assert_eq!(sent, vec![0, 2]);
        let mut buf = [0u8; 16];
        for want in [&b"one"[..], b"three"] {
            let (n, _) = b.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], want);
        }
    }

    // A socket that refuses the datagrams `full` names as many times as it says, then takes them.
    #[cfg(not(target_os = "linux"))]
    fn refusing(full: &[(usize, usize)]) -> impl FnMut(&[u8], SocketAddr) -> std::io::Result<()> {
        let mut left: std::collections::HashMap<usize, usize> = full.iter().copied().collect();
        move |bytes, _| {
            let n = left.entry(usize::from(bytes[0])).or_default();
            if *n == 0 {
                return Ok(());
            }
            *n -= 1;
            Err(std::io::ErrorKind::WouldBlock.into())
        }
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn a_game_packet_without_room_waits_for_it_and_the_order_holds() {
        let to: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let out: Vec<(&[u8], SocketAddr)> = [&[0u8][..], &[1], &[2]].into_iter().map(|b| (b, to)).collect();
        let (mut refusals, mut waits, mut sent) = (0, 0, Vec::new());
        send_in_order(
            &out,
            Duration::from_millis(5),
            refusing(&[(1, 2)]),
            |_| {
                waits += 1;
                true
            },
            || refusals += 1,
            |i| sent.push(i),
        );
        assert_eq!((sent, refusals, waits), (vec![0, 1, 2], 2, 2));
    }

    // Faster than the network card takes them, so a nonblocking Windows socket refuses some: each waits for room
    // instead of being dropped. Needs a default route; floods it for about half a second, so it runs only by hand.
    #[cfg(windows)]
    #[test]
    #[ignore = "floods the default route"]
    fn a_game_packet_waits_for_the_link_instead_of_being_dropped() {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        never_wait(&socket).unwrap();
        // TEST-NET-1: routed to the gateway, which drops it.
        let to: SocketAddr = "192.0.2.1:9".parse().unwrap();
        let payload = [0u8; 1200];
        let out: Vec<(&[u8], SocketAddr)> = (0..30_000).map(|_| (&payload[..], to)).collect();
        let (mut refusals, mut sent) = (0, 0);
        send_all_waiting(&socket, &out, Duration::from_secs(5), || refusals += 1, |_| sent += 1);
        assert_eq!(sent, out.len(), "{refusals} refusals");
        assert!(
            refusals > 0,
            "the link took every datagram at once: nothing was waited for"
        );
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn past_its_wait_a_game_packet_is_dropped_and_the_rest_still_go() {
        let to: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let out: Vec<(&[u8], SocketAddr)> = [&[0u8][..], &[1], &[2]].into_iter().map(|b| (b, to)).collect();
        // No room comes in time for the second.
        let (mut refusals, mut sent) = (0, Vec::new());
        send_in_order(
            &out,
            Duration::from_millis(5),
            refusing(&[(1, 1)]),
            |_| false,
            || refusals += 1,
            |i| sent.push(i),
        );
        assert_eq!((sent, refusals), (vec![0, 2], 1));
        // The wait is for the whole send: once it is spent, a refused datagram is not waited for.
        let (mut waits, mut sent) = (0, Vec::new());
        send_in_order(
            &out,
            Duration::ZERO,
            refusing(&[(0, 1), (2, 1)]),
            |_| {
                waits += 1;
                true
            },
            || {},
            |i| sent.push(i),
        );
        assert_eq!((sent, waits), (vec![1], 0));
        // Room that comes only after the wait ended is not used: the wait never runs over.
        let mut sent = Vec::new();
        send_in_order(
            &out,
            Duration::from_millis(5),
            refusing(&[(1, 1)]),
            |_| {
                std::thread::sleep(Duration::from_millis(10));
                true
            },
            || {},
            |i| sent.push(i),
        );
        assert_eq!(sent, vec![0, 2]);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn the_wait_begins_with_the_first_refusal_and_any_failure_is_told() {
        let to: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let out: Vec<(&[u8], SocketAddr)> = [&[0u8][..], &[1], &[2]].into_iter().map(|b| (b, to)).collect();
        // The first send takes longer than the whole wait; the refused one after it still waits.
        let mut refuse = refusing(&[(1, 1)]);
        let (mut waits, mut sent) = (0, Vec::new());
        send_in_order(
            &out,
            Duration::from_millis(5),
            |bytes, to| {
                if bytes[0] == 0 {
                    std::thread::sleep(Duration::from_millis(10));
                }
                refuse(bytes, to)
            },
            |_| {
                waits += 1;
                true
            },
            || {},
            |i| sent.push(i),
        );
        assert_eq!((sent, waits), (vec![0, 1, 2], 1));
        // A failure that waiting cannot cure is not waited for, and voice still hears of it.
        let (mut refusals, mut sent) = (0, Vec::new());
        send_in_order(
            &out,
            Duration::from_millis(5),
            |bytes, _| match bytes[0] {
                1 => Err(std::io::Error::other("no buffers")),
                _ => Ok(()),
            },
            |_| panic!("waited for a failure"),
            || refusals += 1,
            |i| sent.push(i),
        );
        assert_eq!((sent, refusals), (vec![0, 2], 1));
    }
}
