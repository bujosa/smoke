//! A port for a server that a test starts in another process.
//!
//! Asking the system for port 0 and closing it again gives a number that any outgoing
//! connection of the machine may take before the server does. These numbers are below the
//! ones that the systems hand out, and no two tests of a program get the same one.

use std::net::TcpListener;
use std::sync::atomic::{AtomicU16, Ordering};

pub fn free_port() -> u16 {
    const FIRST: u16 = 20_000;
    const COUNT: u16 = 12_000;
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = (std::process::id() % u32::from(COUNT)) as u16;
    loop {
        let step = NEXT.fetch_add(1, Ordering::Relaxed);
        assert!(step < COUNT, "no free port");
        let port = FIRST + (start + step) % COUNT;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}
