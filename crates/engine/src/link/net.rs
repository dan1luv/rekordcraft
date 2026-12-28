//! The sockets of Ableton Link: for each network interface, one that hears the group and one of
//! its own to send from.

use super::node::GROUP;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

pub struct Face {
    pub ip: Ipv4Addr,
    pub own: UdpSocket,
    pub group: UdpSocket,
}

impl Face {
    pub fn open(ip: Ipv4Addr) -> io::Result<Face> {
        let own = UdpSocket::bind((ip, 0))?;
        // Other programs on this computer are heard on the loopback interface.
        own.set_multicast_loop_v4(ip.is_loopback())?;
        sys::multicast_from(&own, ip)?;
        let group = sys::bind_shared(GROUP.port())?;
        group.join_multicast_v4(GROUP.ip(), &ip)?;
        own.set_nonblocking(true)?;
        group.set_nonblocking(true)?;
        Ok(Face { ip, own, group })
    }

    pub fn address(&self) -> io::Result<SocketAddrV4> {
        Ok(SocketAddrV4::new(self.ip, self.own.local_addr()?.port()))
    }
}

pub use sys::{interfaces, wait};

#[cfg(unix)]
mod sys {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd};

    fn set<T>(s: &UdpSocket, level: libc::c_int, name: libc::c_int, v: &T) -> io::Result<()> {
        // SAFETY: `v` lives through the call and its size is given.
        let r = unsafe { libc::setsockopt(s.as_raw_fd(), level, name, std::ptr::from_ref(v).cast(), size_of::<T>() as libc::socklen_t) };
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn multicast_from(s: &UdpSocket, ip: Ipv4Addr) -> io::Result<()> {
        set(s, libc::IPPROTO_IP, libc::IP_MULTICAST_IF, &ip.octets())
    }

    /// A socket on `port` that lets other programs have it too.
    pub fn bind_shared(port: u16) -> io::Result<UdpSocket> {
        // SAFETY: a new socket, owned by the UdpSocket from here on.
        let s = unsafe {
            let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            UdpSocket::from_raw_fd(fd)
        };
        let on: libc::c_int = 1;
        set(&s, libc::SOL_SOCKET, libc::SO_REUSEADDR, &on)?;
        #[cfg(target_vendor = "apple")]
        set(&s, libc::SOL_SOCKET, libc::SO_REUSEPORT, &on)?;
        // SAFETY: a zeroed sockaddr_in is a valid one (any address).
        let mut a: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        a.sin_family = libc::AF_INET as libc::sa_family_t;
        a.sin_port = port.to_be();
        // SAFETY: `a` is a sockaddr_in of the size given.
        let r = unsafe { libc::bind(s.as_raw_fd(), std::ptr::from_ref(&a).cast(), size_of_val(&a) as libc::socklen_t) };
        if r == 0 { Ok(s) } else { Err(io::Error::last_os_error()) }
    }

    /// The addresses of the interfaces that are up.
    pub fn interfaces() -> Vec<Ipv4Addr> {
        let mut out = Vec::new();
        // SAFETY: the list is walked as getifaddrs(3) describes and freed once.
        unsafe {
            let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
            if libc::getifaddrs(&mut list) != 0 {
                return out;
            }
            let mut p = list;
            while !p.is_null() {
                let i = &*p;
                let up = i.ifa_flags as libc::c_int & libc::IFF_RUNNING != 0;
                if up && !i.ifa_addr.is_null() && libc::c_int::from((*i.ifa_addr).sa_family) == libc::AF_INET {
                    let a = std::ptr::read_unaligned(i.ifa_addr.cast::<libc::sockaddr_in>());
                    out.push(Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr)));
                }
                p = i.ifa_next;
            }
            libc::freeifaddrs(list);
        }
        out
    }

    /// Until something comes in, or `ms` have gone by.
    pub fn wait(faces: &[Face], ms: i32) {
        let mut fds: Vec<libc::pollfd> = faces.iter().flat_map(|f| [&f.own, &f.group]).map(|s| libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        // SAFETY: the array and its length.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use std::os::windows::io::{AsRawSocket, FromRawSocket};
    use windows_sys::Win32::NetworkManagement::IpHelper as ip;
    use windows_sys::Win32::Networking::WinSock as ws;

    fn set<T>(s: &UdpSocket, level: i32, name: i32, v: &T) -> io::Result<()> {
        // SAFETY: `v` lives through the call and its size is given.
        let r = unsafe { ws::setsockopt(s.as_raw_socket() as ws::SOCKET, level, name, std::ptr::from_ref(v).cast(), size_of::<T>() as i32) };
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn multicast_from(s: &UdpSocket, ip: Ipv4Addr) -> io::Result<()> {
        set(s, ws::IPPROTO_IP, ws::IP_MULTICAST_IF, &ip.octets())
    }

    /// A socket on `port` that lets other programs have it too. Winsock is running already: the
    /// interface's own socket was opened by the standard library.
    pub fn bind_shared(port: u16) -> io::Result<UdpSocket> {
        // SAFETY: a new socket, owned by the UdpSocket from here on.
        let s = unsafe {
            let s = ws::socket(i32::from(ws::AF_INET), ws::SOCK_DGRAM, 0);
            if s == ws::INVALID_SOCKET {
                return Err(io::Error::last_os_error());
            }
            UdpSocket::from_raw_socket(s as _)
        };
        set(&s, ws::SOL_SOCKET, ws::SO_REUSEADDR, &1i32)?;
        // SAFETY: a zeroed SOCKADDR_IN is a valid one (any address).
        let mut a: ws::SOCKADDR_IN = unsafe { std::mem::zeroed() };
        a.sin_family = ws::AF_INET;
        a.sin_port = port.to_be();
        // SAFETY: `a` is a SOCKADDR_IN of the size given.
        let r = unsafe { ws::bind(s.as_raw_socket() as ws::SOCKET, std::ptr::from_ref(&a).cast(), size_of_val(&a) as i32) };
        if r == 0 { Ok(s) } else { Err(io::Error::last_os_error()) }
    }

    /// The addresses of the interfaces that are up.
    pub fn interfaces() -> Vec<Ipv4Addr> {
        let mut out = Vec::new();
        let mut size = 16 * 1024u32;
        for _ in 0..3 {
            // 8-byte words, for the structures' alignment.
            let mut buf = vec![0u64; size as usize / 8 + 1];
            // SAFETY: the buffer is `size` bytes; the list is walked as the API describes.
            unsafe {
                let first = buf.as_mut_ptr().cast::<ip::IP_ADAPTER_ADDRESSES_LH>();
                let r = ip::GetAdaptersAddresses(u32::from(ws::AF_INET), 0, std::ptr::null(), first, &mut size);
                if r == windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW {
                    continue;
                }
                if r != 0 {
                    return out;
                }
                let mut a = first;
                while !a.is_null() {
                    let mut u = if (*a).OperStatus == 1 { (*a).FirstUnicastAddress } else { std::ptr::null_mut() };
                    while !u.is_null() {
                        let sa = (*u).Address.lpSockaddr;
                        if !sa.is_null() && (*sa).sa_family == ws::AF_INET {
                            let v4 = std::ptr::read_unaligned(sa.cast::<ws::SOCKADDR_IN>());
                            out.push(Ipv4Addr::from(u32::from_be(v4.sin_addr.S_un.S_addr)));
                        }
                        u = (*u).Next;
                    }
                    a = (*a).Next;
                }
            }
            return out;
        }
        out
    }

    /// Until something comes in, or `ms` have gone by.
    pub fn wait(faces: &[Face], ms: i32) {
        let mut fds: Vec<ws::WSAPOLLFD> = faces.iter().flat_map(|f| [&f.own, &f.group]).map(|s| ws::WSAPOLLFD { fd: s.as_raw_socket() as ws::SOCKET, events: ws::POLLRDNORM, revents: 0 }).collect();
        // WSAPoll refuses an empty array.
        if fds.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(ms.max(0) as u64));
            return;
        }
        // SAFETY: the array and its length.
        unsafe { ws::WSAPoll(fds.as_mut_ptr(), fds.len() as u32, ms) };
    }
}
