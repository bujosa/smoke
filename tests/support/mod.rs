use std::net::TcpStream;
use std::process::Child;
use std::time::{Duration, Instant};

/// Wait for the server to bind after schema initialization, even under CI load.
pub fn wait_for_server(child: &mut Child, port: u16) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait().expect("check server status") {
            panic!("server exited before listening on port {port}: {status}");
        }
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("server did not listen on port {port} within 15 seconds");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}
